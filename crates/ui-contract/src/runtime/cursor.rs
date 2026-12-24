//! The cursor service (8.5): requests of a pass collect here, the end hook picks the winner and records it, and a
//! painted winner reaches the window as its cursor image where the window shows one.

use crate::runtime::Shift;
use crate::runtime::egui::areas::LayerKey;
use crate::runtime::egui::{output, pass, viewports};
use crate::runtime::frame::PerViewport;
use crate::runtime::windows;
use craft_behavior::cursor::pick_index;
use craft_behavior::{Cursor, CursorIcon, CursorPriority, PaintedCursor};
use craft_host::target::{Caps, Os, Runtime};
use egui::{Context, Rect, ViewportId};
use std::any::Any;
use std::sync::Arc;

/// The largest side of a cursor image in device pixels on Linux, where X servers and hardware cursor planes commonly
/// cap cursors at 256 and fall back to slow software cursors, or reject them, past that.
const MAX_SIDE_LINUX: u16 = 255;
/// The largest side elsewhere: winit's limit; AppKit sets none on an `NSCursor` image.
pub(crate) const MAX_SIDE: u16 = 2048;

/// How a native Windows window sizes painted tool cursor bitmaps. Set this in `RootEnv::values`.
/// Brush-tip geometry keeps the canvas scale.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, crate::runtime::env::EnvValue, crate::contract::MemoProps)]
#[non_exhaustive]
pub enum WindowsToolCursorScale {
    /// Rasterise at the window's exact scale.
    #[default]
    Continuous,
    /// At default interface zoom, snap display scales from 100% through 175% to 1x below 150%
    /// and 2x at or above 150%.
    OneOrTwo,
}

/// How large painted tool cursors are on every platform. Set this in `RootEnv::values`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, crate::runtime::env::EnvValue, crate::contract::MemoProps)]
#[non_exhaustive]
pub enum ToolCursorSize {
    /// The art at its own size, at the window's exact scale or the one [`WindowsToolCursorScale`] chooses.
    #[default]
    Standard,
    /// Five sixths of the art's size or less at every display scale, about as tall as the system's own arrow, with
    /// hairlines, halos and straight edges on whole pixels of the cursor image (points on macOS, which sizes the image in
    /// points). The size steps by whole pixels and rounds down, so no
    /// scale draws a cursor larger than `Standard` with [`WindowsToolCursorScale::Continuous`] does at that scale;
    /// [`WindowsToolCursorScale`] does not apply. The crosshair keeps its size and takes the whole pixels only. Brush tips,
    /// the badge beside the system's arrow, the precise painting pointers and strokes the app draws do not change.
    Compact,
}

/// Which pointers stand for a tool, a held view and a moved thing. An app sets it once at its root (`RootEnv::values`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, crate::runtime::env::EnvValue, crate::contract::MemoProps)]
#[env(style)]
#[non_exhaustive]
pub enum ToolPointers {
    /// The library's painted hand, move pointer and magnifier, and the system's own pointers where a component asks for
    /// one.
    #[default]
    Standard,
    /// The suite's drawn family: a video timeline gives its tools their own pointers, and the open and the closed hand,
    /// the magnifier with its plus or minus and the move pointer are drawn the same way, also where a component asks for
    /// the system's grab, grabbing, move or zoom pointer.
    Drawn,
}

/// The icons of the drawn family ([`ToolPointers::Drawn`]): white shapes on a 24-unit box whose units are points, so they
/// are that large under every look.
pub(crate) const DRAWN_TOOLS: [&str; 17] = [
    "pointer_slip",
    "pointer_slide",
    "pointer_ripple",
    "pointer_ripple_start",
    "pointer_rolling",
    "pointer_rate_stretch",
    "pointer_rate_stretch_start",
    "pointer_remix",
    "pointer_track_select",
    "pointer_track_select_back",
    "pointer_track_select_one",
    "pointer_track_select_one_back",
    "pointer_hand",
    "pointer_hand_closed",
    "pointer_move",
    "pointer_zoom",
    "pointer_zoom_out",
];

/// The system pointer that stands for the drawn family's `name` where the window cannot show the drawing: the two-way
/// arrow for the pointers that trim, slip or slide, the arrow for the others. `None` for any other icon.
fn system_stand_in(name: &str) -> Option<CursorIcon> {
    DRAWN_TOOLS.contains(&name).then_some(match name {
        "pointer_slip"
        | "pointer_slide"
        | "pointer_ripple"
        | "pointer_ripple_start"
        | "pointer_rolling"
        | "pointer_rate_stretch"
        | "pointer_rate_stretch_start"
        | "pointer_remix" => CursorIcon::ResizeHorizontal,
        _ => CursorIcon::Default,
    })
}

/// What a text field asks for under the pointer in a native Windows window. Set this in `RootEnv::values`. Windows'
/// own I-beam is a legacy inverting cursor, which a GPU-drawn window can show white over a light field; the painted
/// I-beam is drawn in the theme's colors. Other platforms and the web keep the system text cursor either way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, crate::runtime::env::EnvValue, crate::contract::MemoProps)]
#[non_exhaustive]
pub enum WindowsTextCursor {
    /// The system text cursor.
    #[default]
    System,
    /// The painted I-beam ([`PaintedCursor::IBeam`]).
    Painted,
}

/// The cursor a text field asks for under the pointer: the painted I-beam where `env` chooses it
/// ([`WindowsTextCursor::Painted`]) in a native Windows window, else the system text cursor.
pub(crate) fn text_field_cursor(env: &crate::runtime::env::Env) -> Cursor {
    if env.get::<WindowsTextCursor>() == WindowsTextCursor::Painted && env.os == Os::Windows && env.view().runtime() == Runtime::Native {
        Cursor::Painted(PaintedCursor::IBeam)
    } else {
        Cursor::System(CursorIcon::Text)
    }
}

/// A cursor image in straight (not premultiplied) RGBA, row by row, its hotspot on the centre pixel.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct CursorBitmap {
    /// Straight RGBA, row by row.
    pub rgba: Arc<[u8]>,
    /// Width and height in pixels; odd, so the hotspot lies on the centre pixel at every scale.
    pub size: [u16; 2],
    /// The hotspot in pixels from the top left.
    pub hotspot: [u16; 2],
}

/// How the running viewport's window takes a cursor image.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ImageTarget {
    /// Image pixels per point.
    pub scale: f32,
    /// The largest side in pixels; a pointer that needs more is painted.
    pub max_side: u16,
}

/// Where a cursor's footprint may show: a layer and a clip in screen space. A brush tip outline is a mark on its
/// canvas, not a pointer, so it shows only inside the canvas's view and under every layer above the canvas.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct CursorRegion {
    /// The layer the requester paints on.
    pub layer: LayerKey,
    /// The part of the screen the footprint may cover.
    pub clip: Rect,
}

impl Shift for CursorRegion {
    fn shifted(&self, by: &egui::RecordShift) -> Self {
        CursorRegion { layer: self.layer, clip: crate::runtime::Clip::new(self.clip).shifted(by).rect() }
    }

    fn snapped(&self, to: &Self, within: f32) -> Self {
        CursorRegion { layer: self.layer, clip: self.clip.snapped(&to.clip, within) }
    }
}

// A cursor is drawn at the pointer, wherever the record that asked for it replays.
crate::stays!(Cursor, CursorPriority);

impl CursorRegion {
    /// The region of `clip` on `layer`.
    pub fn new(layer: LayerKey, clip: Rect) -> Self {
        CursorRegion { layer, clip }
    }
}

#[derive(Default)]
pub(crate) struct State {
    requests: Vec<(Cursor, CursorPriority)>,
    /// The region of each request, in the order of `requests`.
    regions: Vec<Option<CursorRegion>>,
    record: Option<Cursor>,
    /// The system fallback of the final cursor, for lifted windows.
    lift_cursor: Option<CursorIcon>,
    /// The region of the recorded winner.
    region: Option<CursorRegion>,
    /// The last image handed to the window with the art and scale it was drawn from. egui-winit uploads an image to
    /// the OS whenever its `Arc` changes, so an unchanged pointer hands over the same one.
    image: Option<(Box<dyn Any + Send + Sync>, f32, CursorBitmap)>,
    /// The frame that last handed over an image, and the image of the frame before that. The window may tell images
    /// apart by address alone, so the one it was last given keeps its memory until it has taken another output: passes of
    /// one frame reach it as one, and an image dropped in the first could leave its address to a new one in the second.
    image_frame: u64,
    image_before: Option<CursorBitmap>,
}

/// Requests `cursor` for the running pass of this viewport.
pub fn request(ctx: &Context, cursor: Cursor, priority: CursorPriority) {
    push(ctx, cursor, priority, None);
}

/// Requests `cursor` for the running pass of this viewport, its footprint (a brush tip outline) shown only in
/// `region`: the overlay host paints a tip outline that leaves the region, or that a layer above the region's covers,
/// on the region's layer clipped to it, and gives the window only its marks.
#[doc(hidden)]
pub fn request_within(ctx: &Context, cursor: Cursor, priority: CursorPriority, region: CursorRegion) {
    push(ctx, cursor, priority, Some(region));
}

/// A request is a registration of the pass: a settled view's replay requests its cursor again.
fn push(ctx: &Context, cursor: Cursor, priority: CursorPriority, region: Option<CursorRegion>) {
    crate::runtime::replay::journal(
        ctx,
        || (cursor.clone(), priority, region),
        |ctx, (cursor, priority, region)| push(ctx, cursor.clone(), *priority, *region),
    );
    PerViewport::<State>::with(ctx, pass::current_viewport(ctx), |state| {
        state.requests.push((cursor, priority));
        state.regions.push(region);
    });
}

/// The end hook: records the pass's winner, which in a window an app-modal layer in another window blocks is the
/// blocked cursor (the crosshair while a window pick is armed, `sampler::arm_window_pick`). A system cursor goes out through the viewport's output; a painted cursor hides the system one and
/// is left for the overlay host, which paints it or hands it back as an image ([`show_image`]), except a badged
/// system cursor, which keeps its base and has only the badge painted. The window's image from the last pass is
/// cleared: egui keeps it until it is replaced. Over the resize areas of a window the OS resizes from its own frame
/// the cursor is the default whatever was requested: the OS shows its resize cursor there, and any other fights it.
/// Where the shell cannot set the system cursor ([`paints`]) a painted winner leaves the system pointer showing.
pub(crate) fn end_pass(ctx: &Context) {
    let blocked = windows::blocking_modal(ctx).is_some();
    let viewport = pass::current_viewport(ctx);
    let to_os = !blocked && over_os_resize_area(ctx, viewport);
    let hides = paints(ctx);
    let (won, region) = PerViewport::<State>::with(ctx, viewport, |state| {
        let picked = match pick_index(&state.requests) {
            _ if blocked && crate::runtime::sampler::window_pick_armed(ctx) => (Some(Cursor::System(CursorIcon::Crosshair)), None),
            _ if blocked => (Some(Cursor::System(CursorIcon::NotAllowed)), None),
            _ if to_os => (Some(Cursor::System(CursorIcon::Default)), None),
            Some(at) => (state.requests.get(at).map(|(cursor, _)| cursor.clone()), state.regions.get(at).copied().flatten()),
            None => (None, None),
        };
        state.requests.clear();
        state.regions.clear();
        picked
    });
    // A window lifted over another is shown the pointer that was asked for: it cannot show a painted one.
    let lift_cursor = system_fallback(won.as_ref(), hides);
    let won = won.map(|cursor| drawn_for_system(ctx, cursor));
    let frame = pass::frame_nr(ctx, viewport);
    let lift_changed = PerViewport::<State>::with(ctx, viewport, |state| {
        state.region = region;
        // The frame after the last image: the window learns of its end only from this frame's output.
        if !matches!(won, Some(Cursor::Painted(_))) && frame > state.image_frame + 1 {
            state.image = None;
            state.image_before = None;
        }
        let changed = state.lift_cursor.replace(lift_cursor) != Some(lift_cursor);
        state.record = won.clone();
        changed
    });
    if lift_changed {
        windows::lift::owner_cursor_changed(ctx, viewport);
    }
    output::set_cursor_image(ctx, None);
    match won {
        Some(Cursor::System(icon)) => output::set_cursor(ctx, icon),
        Some(Cursor::Painted(PaintedCursor::Badged { base, .. })) => output::set_cursor(ctx, base),
        Some(_) if !hides => output::set_cursor(ctx, CursorIcon::Default),
        Some(_) => output::set_cursor(ctx, CursorIcon::None),
        None => {}
    }
}

/// Whether a painted cursor shows in place of the system pointer: only where the shell sets the system cursor
/// ([`Caps::SYSTEM_CURSOR`]). A host without it (Wayland with no cursor theme, where a hidden pointer never comes
/// back) keeps the system pointer, and no painted cursor is drawn or handed to the window.
pub(crate) fn paints(ctx: &Context) -> bool {
    windows::base_shell(ctx).caps.contains(Caps::SYSTEM_CURSOR)
}

/// Whether the pointer lies in the resize areas of `viewport`'s window where the OS resizes it from its own frame
/// (`windows::os_resizes`).
fn over_os_resize_area(ctx: &Context, viewport: ViewportId) -> bool {
    if !windows::os_resizes(ctx, viewport) {
        return false;
    }
    let Some(hover) = crate::runtime::pointer::pass_pointer(ctx).hover else { return false };
    let content = pass::content_rect(ctx);
    let at = hover - content.min;
    craft_window::mac::in_resize_area([content.width(), content.height()], [at.x, at.y])
}

/// The cursor the last pass of the running viewport settled on; `None` is the default arrow.
pub fn current(ctx: &Context) -> Option<Cursor> {
    PerViewport::<State>::with(ctx, pass::current_viewport(ctx), |state| state.record.clone())
}

/// The owner's last resolved cursor in the form a lifted window with no painted cursor can show.
pub(crate) fn for_lift(ctx: &Context) -> CursorIcon {
    PerViewport::<State>::with(ctx, pass::current_viewport(ctx), |state| state.lift_cursor.unwrap_or(CursorIcon::Default))
}

/// The drawn pointer that stands in for the system's `cursor` where the app asks for the drawn family
/// ([`ToolPointers::Drawn`]): grab, grabbing, move and zoom; every other one stays. A window that only paints its pointer
/// inside itself cannot show one while the pointer is outside it, as in a drag to another window: there the system's
/// pointer is shown, for the library's hand (grabbing while a button holds it), move pointer and magnifier and for a
/// drawn tool pointer ([`system_stand_in`]) too.
fn drawn_for_system(ctx: &Context, cursor: Cursor) -> Cursor {
    if crate::runtime::env::Env::of_root(ctx).values.get::<ToolPointers>() != ToolPointers::Drawn || !paints(ctx) {
        return cursor;
    }
    let outside = || {
        let inside = |at| pass::content_rect(ctx).contains(at);
        image_target(ctx, WindowsToolCursorScale::Continuous).is_none() && !crate::runtime::pointer::pass_pointer(ctx).hover.is_some_and(inside)
    };
    let painted = match &cursor {
        Cursor::Painted(PaintedCursor::Tool { icon, .. }) => match system_stand_in(icon.name()) {
            Some(system) if outside() => return Cursor::System(system),
            _ => return cursor,
        },
        Cursor::Painted(painted @ (PaintedCursor::Hand | PaintedCursor::Grabbing | PaintedCursor::Move | PaintedCursor::Zoom { .. })) => {
            if !outside() {
                return cursor;
            }
            return Cursor::System(match painted {
                PaintedCursor::Hand => {
                    // the buttons that close the painted hand
                    let holds = craft_behavior::Buttons::PRIMARY | craft_behavior::Buttons::MIDDLE;
                    if crate::runtime::pointer::frame_raw(ctx).buttons.intersects(holds) { CursorIcon::Grabbing } else { CursorIcon::Grab }
                }
                PaintedCursor::Grabbing => CursorIcon::Grabbing,
                PaintedCursor::Move => CursorIcon::Move,
                PaintedCursor::Zoom { out: true, .. } => CursorIcon::ZoomOut,
                _ => CursorIcon::ZoomIn,
            });
        }
        Cursor::System(CursorIcon::Grab) => PaintedCursor::Hand,
        Cursor::System(CursorIcon::Grabbing) => PaintedCursor::Grabbing,
        Cursor::System(CursorIcon::Move) => PaintedCursor::Move,
        Cursor::System(CursorIcon::ZoomIn) => PaintedCursor::zoom(false),
        Cursor::System(CursorIcon::ZoomOut) => PaintedCursor::zoom(true),
        _ => return cursor,
    };
    if outside() { cursor } else { Cursor::Painted(painted) }
}

fn system_fallback(won: Option<&Cursor>, hides: bool) -> CursorIcon {
    match won {
        Some(Cursor::System(icon)) => *icon,
        Some(Cursor::Painted(PaintedCursor::IBeam)) => CursorIcon::Text,
        Some(Cursor::Painted(PaintedCursor::Badged { base, .. })) => *base,
        Some(Cursor::Painted(PaintedCursor::Hidden)) if hides => CursorIcon::None,
        _ => CursorIcon::Default,
    }
}

/// The region of the cursor the last pass settled on, when its requester gave one ([`request_within`]).
pub(crate) fn current_region(ctx: &Context) -> Option<CursorRegion> {
    PerViewport::<State>::with(ctx, pass::current_viewport(ctx), |state| state.region)
}

/// How the running viewport's window takes a cursor image, or `None` where it takes none: only the root viewport (the
/// framework's other windows are egui's immediate viewports, which hand no image to the OS), and only where the shell
/// shows images at the window's scale. The image is in points on macOS, where AppKit sizes an `NSCursor` in points,
/// so it scales with the interface zoom only; in device pixels elsewhere.
pub(crate) fn image_target(ctx: &Context, tool_scale: WindowsToolCursorScale) -> Option<ImageTarget> {
    if pass::current_viewport(ctx) != ViewportId::ROOT {
        return None;
    }
    let shell = windows::base_shell(ctx);
    let zoom = ctx.zoom_factor();
    let pixels_per_point = ctx.pixels_per_point();
    let native = viewports::current(ctx).native_scale.unwrap_or(pixels_per_point / zoom);
    if !shell.cursor_images(native) {
        return None;
    }
    let scale = match shell.os {
        Os::Mac => zoom,
        Os::Windows if tool_scale == WindowsToolCursorScale::OneOrTwo && zoom == 1.0 && (1.0..=1.75).contains(&native) => {
            if native < 1.5 {
                1.0
            } else {
                2.0
            }
        }
        _ => pixels_per_point,
    };
    Some(ImageTarget { scale, max_side: if shell.os == Os::Linux { MAX_SIDE_LINUX } else { MAX_SIDE } })
}

/// The factor a pointer's art is drawn at against its size in points: 1 where painted pointers follow the interface
/// zoom (`RootEnv::cursor_follows_zoom`), else one over the zoom, so the pointer keeps the size it has at zoom 1 on
/// the display.
pub(crate) fn art_scale(ctx: &Context) -> f32 {
    let zoom = ctx.zoom_factor();
    if crate::runtime::env::Env::of_root(ctx).cursor_follows_zoom || !zoom.is_finite() || zoom <= 0.0 { 1.0 } else { 1.0 / zoom }
}

/// A painted pointer the window can take as its cursor image: drawn at a scale, compared with the last one handed over.
pub(crate) trait CursorArt: Any + Clone + PartialEq + Send + Sync {
    /// The image at `scale` device pixels per point, `None` where the art has none at that size.
    fn rasterise(&self, scale: f32, max_side: u16) -> Option<CursorBitmap>;
}

/// Hands `art` to the window as its cursor image at `target`, drawing it only when the art or the scale changed since
/// the last image; the crosshair is the system cursor an integration that cannot take the image falls back to.
/// Returns false, and hands nothing over, when the art has no image at that size.
pub(crate) fn show_image<A: CursorArt>(ctx: &Context, art: &A, target: ImageTarget) -> bool {
    let viewport = pass::current_viewport(ctx);
    let frame = pass::frame_nr(ctx, viewport);
    let bitmap = PerViewport::<State>::with(ctx, viewport, |state| {
        if state.image_frame != frame {
            state.image_frame = frame;
            state.image_before = state.image.as_ref().map(|(_, _, bitmap)| bitmap.clone());
        }
        if let Some((last, scale, bitmap)) = &state.image
            && last.downcast_ref::<A>() == Some(art)
            && *scale == target.scale
        {
            return Some(bitmap.clone());
        }
        let bitmap = art.rasterise(target.scale, target.max_side)?;
        state.image = Some((Box::new(art.clone()), target.scale, bitmap.clone()));
        Some(bitmap)
    });
    let Some(bitmap) = bitmap else { return false };
    output::set_cursor_image(ctx, Some(&bitmap));
    output::set_cursor(ctx, CursorIcon::Crosshair);
    true
}
