//! `contract::tooltip`: the one step-16 function that shows every tooltip (3.4, 15.5).
//!
//! A tooltip shows after one delay while the pointer rests on the component, or on keyboard focus after the same
//! delay, and at once while a neighbour's tooltip was hiding a moment ago. A press, a menu that owns keys, a popup the
//! component opened and a running drag hide it. A press on the component, or on one of its parts for the component's
//! own tooltip, keeps its tooltip hidden until the pointer leaves it, so what the press opens (a popover under a
//! swatch, a select's list) is not covered.
//!
//! A component with no tooltip shows its own label as the tooltip when its type declares `Component::SHOWS_LABEL`
//! false (or an instance does, through `Component::shows_label`): no text paints that name, inside a field or not. A
//! component with no label of its own is named by its field label, which is on screen, and shows none.
//! A component that paints its label shows it whole as the tooltip when the paint cut it. A canvas control shows no
//! label as its tooltip: its rect is the canvas, and its parts carry their own tooltips. Text painted for a part
//! (`PaintUi::draw_part`) is the part's, so its cut is not the component's tooltip; and the keyboard on the root of a
//! component that declares parts shows none of the text it would only imply. A face (`PaintUi::face`) whose text the
//! paint cut shows that text whole as the tooltip of its part, on a rest or with the keyboard on the part, when neither
//! the part nor the component has a tooltip: a select narrower than its picked entry.
//!
//! An app's explanation of a control ([`explain`](super::explain)) joins the same box after its own, longer rest,
//! counted from the pointer's or the keyboard's arrival: the grace that shows a neighbour's name at once never brings
//! an explanation early. A press hides it until the pointer leaves what it explains. Where only the keyboard is on it,
//! each key starts the wait again: typing in a field is not a rest. The box takes the side the grown card fits on from
//! the start. Under or over its subject the name stands where it does without an explanation, and the box grows from its
//! start edge, or, with too little room to the window's edge, from its end edge the other way. A box that shows at the
//! pointer (`TooltipAt::Pointer`) is placed anew. The app is asked for the text once for each part the pointer comes to,
//! not in every pass, and not while a press or a drag keeps the box hidden.
//!
//! What is explained is the toggle cell, the member or the part under the pointer, else the one the keyboard is on, by
//! its own key and its own enabled state. One the app has no text for is explained as the component it belongs to, unless
//! it is a control of its own. While the pointer is on a part the app has a text for, the name of another part, shown
//! only because the keyboard is on it, makes way. The same holds between two components: while a box is up or due for
//! what the pointer is on, a component only the keyboard is on shows no explanation, and once the pointer's box has
//! grown, no name either. A row of a menu is not explained, its name says what it does; a control inside the menu is.
//!
//! A box that fades out stays what and where it was: the pointer has left what it would be built from.

use super::cx::{Decls, PartExtras};
use super::explain::{self, Explained, Explainer};
use super::overlay::{self, Anchor, Layer, Overlay, Place};
use super::{Common, Component, Cx, Props as _, Role, Show, TipFn, Tooltip, TooltipAt, TooltipSpec, TooltipWhen};
use crate::primitives::sensing::PartDecl;
use crate::primitives::{PartResult, TextEnv, TextRun, Wrap};
use crate::runtime::access::scope::LabelPatch;
use crate::runtime::access::{Access, Name};
use crate::runtime::egui::memory as store;
use crate::runtime::egui::{areas, pass, repaint};
use crate::runtime::env::Env;
use crate::runtime::frame::PerViewport;
use crate::runtime::inputs::Input;
use crate::runtime::memory::{self, sub};
use crate::runtime::motion;
use crate::runtime::pass_state;
use crate::runtime::{drag, frame, keys, pointer, replay};
use crate::style::{ComponentStyle, Flags, StyleColor, StyleCx, SurfaceKind, SurfaceLook};
use craft_behavior::PartRef;
use craft_behavior::overlay::{Align, Side};
use craft_behavior::{Metrics, OwnerClass};
use craft_theme::Stateful;
use egui::{Rect, Ui, Vec2};

/// Seconds the pointer rests on a component before its tooltip shows.
pub const DELAY: f64 = 0.6;
/// Seconds after a tooltip hides during which the next one shows at once.
pub const GRACE: f64 = 0.3;
/// A menu needs this much room on one side, in points, for a tooltip to appear beside it.
const MIN_BESIDE: f32 = 120.0;
/// How wide a card with an explanation wraps, in points: lines short enough to read.
const EXPLAIN_WRAP: f32 = 300.0;
/// The least room, in points, an explanation wraps into between the start of its box and the window's edge. With less, the
/// box grows the other way when there is more room there.
const EXPLAIN_LEAST: f32 = 200.0;

#[derive(Clone, Default)]
struct TipState {
    since: Option<f64>,
    shown: bool,
    /// The part the tooltip belongs to; `None` for the component's own.
    subject: Option<PartRef>,
    /// A press on the subject hid the tooltip; it stays hidden until neither the pointer nor the keyboard is on it.
    dismissed: bool,
    /// The rest on what the app may explain; `None` while the pointer and the keyboard are off it.
    rest: Option<Rest>,
    /// What the box showed last, for its fade.
    drawn: Option<Drawn>,
}

/// What tells one thing to explain from the next. While it stays the same the app is not asked again.
#[derive(Clone, PartialEq)]
struct Target {
    /// The part, `None` for the component itself.
    part: Option<PartRef>,
    /// The key the app knows it by, where it is known without the component's access data: a member's, a toggle cell's
    /// and the component's own.
    key: Option<std::sync::Arc<str>>,
    command: Option<std::sync::Arc<str>>,
    enabled: bool,
    /// The part takes a press: one that greys out may only stop to.
    takes_press: bool,
}

/// The app's text for a target.
#[derive(Clone)]
struct Found {
    text: std::sync::Arc<str>,
    /// The part it explains, `None` for the whole component.
    part: Option<PartRef>,
}

/// The pointer's or the keyboard's rest on a target.
#[derive(Clone)]
struct Rest {
    target: Target,
    explainer: Explainer,
    /// The app's answer; the outer `None` until it is asked.
    found: Option<Option<Found>>,
    since: f64,
    /// A press on it hid the explanation until the pointer leaves what it explains.
    dismissed: bool,
    /// While only the keyboard is on it: the count of the events sent to the focus so far ([`keys::sent`]).
    keys: Option<u64>,
}

impl Rest {
    /// The rest in this pass: `held` while it is on the same target. A target explained by the same text as the one
    /// before (two parts of one button) keeps its time and its press. `quiet` while a press or a drag keeps every box
    /// hidden: the app is asked, and the wait starts, once that is over.
    fn on(held: Option<Rest>, explain: &Explain<'_>, quiet: bool, now: f64) -> Rest {
        let (mut rest, before) = match held {
            Some(rest) if rest.target == explain.target && rest.explainer.same(&explain.explainer) => (rest, None),
            before => {
                let (target, explainer) = (explain.target.clone(), explain.explainer.clone());
                // A press stays with its control when the click greys it out: the pointer has not left. The old answer
                // never shows then; it only tells what the press was on.
                let pressed = before.as_ref().filter(|rest| rest.dismissed && rest.target.part == target.part && rest.target.key == target.key);
                let (found, dismissed) = (pressed.and_then(|rest| rest.found.clone()), pressed.is_some());
                (Rest { target, explainer, found, since: now, dismissed, keys: None }, before)
            }
        };
        // (a pressed target needs no text: it shows none until the pointer has left it)
        if rest.found.is_none() && !quiet && !rest.dismissed {
            let found = (explain.look)(&rest.explainer);
            rest.since = now;
            if let Some(before) = before
                && let (Some(held), Some(new)) = (before.found.as_ref().and_then(Option::as_ref), &found)
                && held.part == new.part
            {
                (rest.since, rest.dismissed) = (before.since, before.dismissed);
            }
            rest.found = Some(found);
        }
        rest.dismissed |= explain.pressed;
        rest
    }

    /// Starts the wait again when a key or text came since the last pass, for a rest only the keyboard holds (`keys` is
    /// `None` for the pointer's).
    fn keyed(&mut self, keys: Option<u64>, now: f64) {
        if let (Some(before), Some(keys)) = (self.keys, keys)
            && before != keys
        {
            self.since = now;
        }
        self.keys = keys;
    }

    /// Whether the app has a text for the target.
    fn has_text(&self) -> bool {
        matches!(self.found, Some(Some(_)))
    }

    /// The explanation the box shows or will show, with the moment it is due.
    fn due(&self) -> Option<(&Found, f64)> {
        let found = self.found.as_ref()?.as_ref().filter(|_| !self.dismissed)?;
        Some((found, self.since + self.explainer.wait()))
    }
}

/// Where an explanation hangs when the box holds nothing else, and the node it describes.
#[derive(Clone, Copy)]
struct Spot {
    part: Option<PartRef>,
    rect: Rect,
    node: egui::Id,
}

/// What the app may explain under the pointer or the keyboard.
struct Explain<'a> {
    explainer: Explainer,
    target: Target,
    /// Where the target is.
    spot: Spot,
    /// Where the component is, for a target explained as the component.
    whole: Spot,
    /// A press on the target or the component runs.
    pressed: bool,
    /// The box's name is of the part the keyboard is on, and the pointer is on another: a text of the pointer's part does
    /// not join that name.
    apart: bool,
    /// Asks the app. It may build the component's access data.
    look: &'a dyn Fn(&Explainer) -> Option<Found>,
}

impl Explain<'_> {
    fn spot_of(&self, found: &Found) -> Spot {
        if found.part.is_some() { self.spot } else { self.whole }
    }
}

/// A box as it was last shown.
#[derive(Clone)]
struct Drawn {
    place: Place,
    /// What it hung from, in screen space.
    anchor: Rect,
    subject: Option<PartRef>,
    describes: Option<egui::Id>,
    text: String,
    grown: bool,
    wrap: Option<f32>,
    size: Option<Vec2>,
}

/// When the last tooltip of the context hid.
#[derive(Default)]
pub(crate) struct Grace(Option<f64>);

/// A component whose box shows, or waits to, because the pointer is on it.
#[derive(Clone, Debug, PartialEq)]
struct HeldTip {
    /// The component, or the raw response.
    owner: egui::Id,
    /// The box: a component may show one of its own and one at the pointer ([`at_pointer`]).
    id: egui::Id,
    /// It shows an explanation.
    grown: bool,
}

/// The boxes the pointer holds in one viewport. An entry stays while its component is shown and until a run of it says
/// otherwise, so a view that replays keeps it. A window that closes runs no pass that would drop its entries: they go
/// with the viewport's record.
#[derive(Default)]
pub(crate) struct HeldTips(Vec<HeldTip>);

/// The boxes the pointer holds in the running viewport, by component, and whether each has grown.
pub(crate) fn held_by_pointer(ctx: &egui::Context) -> Vec<(egui::Id, bool)> {
    PerViewport::<HeldTips>::with_existing(ctx, pass::current_viewport(ctx), |held| held.0.iter().map(|tip| (tip.owner, tip.grown)).collect())
        .unwrap_or_default()
}

/// Records that the pointer holds the box `id` of `owner`, `grown` or not, or with `None` that it does not.
fn hold(ctx: &egui::Context, (owner, id): (egui::Id, egui::Id), grown: Option<bool>) {
    let viewport = pass::current_viewport(ctx);
    let changed = match grown {
        Some(grown) => PerViewport::<HeldTips>::with(ctx, viewport, |held| match held.0.iter_mut().find(|tip| tip.id == id) {
            Some(tip) => std::mem::replace(&mut tip.grown, grown) != grown,
            None => {
                held.0.push(HeldTip { owner, id, grown });
                true
            }
        }),
        None => PerViewport::<HeldTips>::with_existing(ctx, viewport, |held| {
            let at = held.0.iter().position(|tip| tip.id == id);
            at.map(|at| held.0.swap_remove(at)).is_some()
        })
        .unwrap_or(false),
    };
    if changed {
        tell_keyboards(ctx, viewport);
    }
}

/// The pointer holds no box of the component `id`, which is shown without its box this pass.
pub(crate) fn let_go(ctx: &egui::Context, id: egui::Id) {
    hold(ctx, (id, id), None);
}

/// Asks for one more pass, in which the component the keyboard is on sees that the boxes the pointer holds changed: it may
/// have run already in this one. Nothing to ask while no focus ring shows.
fn tell_keyboards(ctx: &egui::Context, viewport: egui::ViewportId) {
    if crate::runtime::focus::rings_show(ctx, viewport) {
        repaint::request_next_frame(ctx, viewport);
    }
}

/// The end hook: a box whose component this pass did not show is held no more.
pub(crate) fn end_pass(ctx: &egui::Context) {
    let held = held_by_pointer(ctx);
    if held.is_empty() {
        return;
    }
    let (viewport, pass) = (pass::current_viewport(ctx), frame::facts(ctx).pass_nr);
    let gone: Vec<egui::Id> = held.into_iter().map(|(owner, _)| owner).filter(|owner| memory::owner_pass(ctx, *owner) != Some(pass)).collect();
    if !gone.is_empty() {
        PerViewport::<HeldTips>::with_existing(ctx, viewport, |held| held.0.retain(|tip| !gone.contains(&tip.owner)));
        tell_keyboards(ctx, viewport);
    }
}

/// The box that describes a node the running pass has not written yet: a toggle cell's node follows its row, whose box
/// it is.
#[derive(Default)]
pub(crate) struct LateBox(Option<Late>);

struct Late {
    viewport: egui::ViewportId,
    pass: u64,
    node: egui::Id,
    label: egui::Id,
}

/// Joins the box `label` to the node `node` it describes: at once when the node is written, else when it is
/// ([`join_late`]). A node this pass does not write, of a control that is gone, stays away.
fn describe(ctx: &egui::Context, node: egui::Id, label: egui::Id) {
    crate::runtime::egui::access::write_label_patch(ctx, &LabelPatch::DescribedBy { node, label });
    if !crate::runtime::egui::access::has_node(ctx, node) {
        let late = Late { viewport: pass::current_viewport(ctx), pass: ctx.cumulative_pass_nr(), node, label };
        pass_state::with::<LateBox, _>(ctx, |held| held.0 = Some(late));
    }
}

/// Joins the box that waited for the node `node`, which the running pass has just written.
pub(crate) fn join_late(ctx: &egui::Context, node: egui::Id) {
    let label = pass_state::with::<LateBox, _>(ctx, |held| {
        let late = held.0.as_ref().filter(|late| late.node == node)?;
        let (viewport, pass, label) = (late.viewport, late.pass, late.label);
        held.0 = None;
        Some((viewport, pass, label))
    });
    if let Some((viewport, pass, label)) = label
        && viewport == pass::current_viewport(ctx)
        && pass == ctx.cumulative_pass_nr()
    {
        crate::runtime::egui::access::write_label_patch(ctx, &LabelPatch::DescribedBy { node, label });
    }
}

/// Whether a component whose type has the role `role` is a row of a menu.
pub(crate) fn is_menu_row(role: Role) -> bool {
    [Role::MENU_ITEM, Role::MENU_ITEM_CHECK_BOX, Role::MENU_ITEM_RADIO].contains(&role)
}

/// A toggle cell of the collection row under the pointer: a collection keys it and reports its node, while the row it
/// belongs to shows the tooltips, so the collection leaves the key for the row.
#[derive(Clone)]
pub(crate) struct CellKey {
    pub part: PartRef,
    pub rect: Rect,
    pub key: std::sync::Arc<str>,
    pub node: egui::Id,
    /// The cell takes a press.
    pub enabled: bool,
}

/// The toggle cells of one row, as its collection left them.
struct LeftCells {
    viewport: egui::ViewportId,
    pass: u64,
    row: egui::Id,
    cells: Vec<CellKey>,
    /// Where the press the collection holds began, in screen space.
    press: Option<egui::Pos2>,
}

/// The toggle cells left for the rows under the pointer in the running pass; the ones of older passes are dropped as
/// new ones come.
#[derive(Default)]
pub(crate) struct CellKeys(Vec<LeftCells>);

/// Leaves the toggle cells of the row `row` for its tooltip. `press` is where a press the collection holds began: the
/// collection takes the press on a cell, not the row.
pub(crate) fn leave_cells(ctx: &egui::Context, row: egui::Id, cells: Vec<CellKey>, press: Option<egui::Pos2>) {
    if cells.is_empty() {
        return;
    }
    let (viewport, pass) = (pass::current_viewport(ctx), ctx.cumulative_pass_nr());
    pass_state::with::<CellKeys, _>(ctx, |held| {
        held.0.retain(|left| left.viewport != viewport || left.pass == pass);
        held.0.push(LeftCells { viewport, pass, row, cells, press });
    });
}

/// The toggle cell left for the row `row` that holds the pointer, and whether the collection holds a press on it.
pub(crate) fn cell_under(ctx: &egui::Context, row: egui::Id, layer: areas::Layer) -> Option<(CellKey, bool)> {
    let (viewport, pass) = (pass::current_viewport(ctx), ctx.cumulative_pass_nr());
    let (cells, press) = pass_state::with::<CellKeys, _>(ctx, |held| {
        // Empty for every row unless the app has explanations and the pointer is on a row with toggle cells.
        let left = held.0.iter().find(|left| left.row == row && left.pass == pass && left.viewport == viewport)?;
        Some((left.cells.clone(), left.press))
    })?;
    let pos = ctx.input(|input| input.pointer.latest_pos())?;
    let to_screen = areas::layer_to_screen(ctx, layer);
    let cell = cells.into_iter().find(|cell| (to_screen * cell.rect).contains(pos))?;
    let pressed = press.is_some_and(|origin| (to_screen * cell.rect).contains(origin));
    Some((cell, pressed))
}

/// What step 16 hands the tooltip: the component's facts and the pass's `Ui`.
pub(crate) struct TipIn<'a> {
    pub ui: &'a Ui,
    pub env: &'a Env,
    /// The rich content closure of `show_with_tip`.
    pub rich: Option<TipFn<'a>>,
    /// The parts the component declared this pass, with their tooltips.
    pub parts: &'a Decls,
    /// The instance's `shows_label` fact.
    pub shows_label: bool,
    /// The type is a canvas control (`Meta::CANVAS_CONTROL`): its label is never its tooltip.
    pub canvas_control: bool,
    /// The validity message no enclosing container shows as its status line (step 16's report).
    pub message: Option<String>,
    /// What the node of one of the component's parts tells of it. It builds the component's access data.
    pub part_facts: &'a dyn Fn(PartRef) -> Option<super::steps::PartFacts>,
    /// The component is a row of a menu ([`is_menu_row`]): only its parts are explained.
    pub menu_row: bool,
}

/// The text a tooltip shows for `spec`: the disabled text while disabled.
fn spec_text(ctx: &egui::Context, env: &crate::runtime::env::EnvView<'_>, spec: &TooltipSpec, enabled: bool) -> String {
    count_text(ctx);
    resolve_spec(env, spec, enabled)
}

/// Counts a tooltip text built in this pass.
fn count_text(ctx: &egui::Context) {
    #[cfg(feature = "testing")]
    crate::runtime::measure::count_tip_text(ctx);
    #[cfg(not(feature = "testing"))]
    let _ = ctx;
}

/// [`spec_text`] without the count, for a builder that counted its text already, or one that is no tooltip (a
/// component's `tooltip_text`).
pub(crate) fn resolve_spec(env: &crate::runtime::env::EnvView<'_>, spec: &TooltipSpec, enabled: bool) -> String {
    let label = match (&spec.disabled_text, enabled) {
        (Some(disabled), false) => disabled,
        _ => &spec.text,
    };
    env.resolve(label).as_str().to_owned()
}

/// The text the component's own tooltip shows, or `None` when it has none: its validity message when no container
/// shows it (`message`); else a base text with the bound command's chord, and the bound command's hint on a line
/// after it; else, with no base text, the hint alone with the chord. The base is the tooltip's text, or its disabled
/// text while disabled; else the full label when the paint cut it, or its own label when the component declares it
/// paints no label (`shows_label`), its face dropped the label (`PaintRecord::label_dropped`) or its command has a
/// hint that is not shown alone (`CommandState::hint_alone`).
///
/// A canvas control (`canvas_control`) never shows its label: its rect is the canvas it is shown over, not a face of
/// its own, so the label would show wherever the pointer rests on the page ("Rulers margins" over a whole page). Its
/// parts name themselves with their own tooltips (a margin edge's "Left Margin").
///
/// The cut text is the component's own: a run painted for a part (`PaintUi::draw_part`, a clip's name in a track row)
/// is the part's, not the whole's. With `implies` false (only the keyboard on the root of a component with parts) the
/// component implies no text: only a tooltip of its own, a hint or a message shows. `cut` is the whole text a face cut
/// for the part the pointer or the keyboard is on ([`face_cut`]); with no tooltip it is the base.
fn text_of(
    core: &super::CxCore<'_>,
    shows_label: bool,
    canvas_control: bool,
    implies: bool,
    message: Option<&str>,
    cut: Option<&str>,
) -> Option<String> {
    count_text(&core.ctx);
    if let Some(message) = message {
        return Some(message.to_owned());
    }
    let hint = core.command.as_deref().and_then(|command| command.hint.as_deref()).filter(|hint| !hint.is_empty());
    let base = match core.resolved.tooltip.map(|tooltip| tooltip.spec()) {
        Some(spec) => Some(resolve_spec(&core.env, spec, core.resolved.enabled)),
        None if cut.is_some() => cut.map(str::to_owned),
        None if canvas_control => return None,
        None if !implies => None,
        None => {
            let paint = core.paint.borrow();
            // A hint shown alone (`CommandState::hint_alone`) does not bring the label that shows whole with it.
            let alone = hint.is_some() && core.command.as_deref().is_some_and(|command| command.hint_alone);
            let unpainted = !shows_label || paint.label_dropped || (hint.is_some() && !alone);
            paint.elided.clone().or_else(|| (unpainted && !core.resolved.label.is_empty()).then(|| core.resolved.label.to_owned()))
        }
    };
    let command = core.command.as_deref();
    let platform = crate::runtime::windows::os_of(&core.ctx);
    let chorded = |text: &str| match command.and_then(|command| command.chord.as_ref()) {
        Some(chord) => with_chord(text, chord, platform),
        None => text.to_owned(),
    };
    match (base, hint) {
        (Some(base), Some(hint)) => Some(format!("{}\n{hint}", chorded(&base))),
        (Some(base), None) => Some(chorded(&base)),
        (None, Some(hint)) => Some(chorded(hint)),
        (None, None) => None,
    }
}

/// A tooltip's text followed by the chord that does the same, as every tooltip shows a key: "Hide Layers (⌘,)".
pub fn with_chord(base: &str, chord: &craft_keymap::Chord, os: craft_keymap::Platform) -> String {
    format!("{base} ({})", chord.display(os))
}

/// The tooltip of a member of a collection's run (`Collection::MEMBERS`) the pointer rests on, or of the one the
/// keyboard is on: shown by the collection's step 16 as a part's, under the collection's timer, with the member's part
/// as its subject.
pub(crate) struct MemberTip {
    pub part: PartRef,
    /// The pointer is on it, not only the keyboard.
    pub hovered: bool,
    /// `None` for one that may only have an explanation.
    pub spec: Option<TooltipSpec>,
    pub rect: Rect,
    pub pressed: bool,
    /// What the app may explain of it, while the app has explanations.
    pub explained: Option<MemberTarget>,
}

/// The member, its part or its toggle cell the app may explain.
#[derive(Clone)]
pub(crate) struct MemberTarget {
    pub part: PartRef,
    pub rect: Rect,
    pub node: egui::Id,
    pub key: Option<std::sync::Arc<str>>,
    pub enabled: bool,
    /// With no text of its own it is explained as its component: not a part or a toggle cell, whose action is its own.
    pub falls_back: bool,
    pub pressed: bool,
}

/// A part's tooltip, for the part the pointer is over or the keyboard is on.
struct PartTip<'a> {
    part: PartRef,
    spec: &'a TooltipSpec,
    rect: Rect,
    hovered: bool,
}

/// The part whose tooltip shows: the hovered one with a tooltip, else the keyboard's active part.
fn part_tip<'a>(core: &super::CxCore<'_>, parts: &'a Decls) -> Option<PartTip<'a>> {
    let tip = |decl: &PartDecl, extras: &'a PartExtras, hovered: bool| {
        let part = PartRef { key: decl.key, index: decl.index };
        let rect = core.results.get(&(part.key, part.index))?.rect;
        Some(PartTip { part, spec: extras.tooltip.as_ref()?.spec(), rect, hovered })
    };
    let hovered = parts.iter().find_map(|(decl, extras)| {
        let result = core.results.get(&(decl.key, decl.index))?;
        if result.hovered { tip(decl, extras, true) } else { None }
    });
    hovered.or_else(|| {
        let active = core.active.filter(|_| core.state.flags.contains(Flags::FOCUS_VISIBLE))?;
        parts.iter().find(|(decl, _)| decl.key == active.key && decl.index == active.index).and_then(|(decl, extras)| tip(decl, extras, false))
    })
}

/// The whole text a face cut, for the part it was painted for.
struct FaceCut {
    part: PartRef,
    rect: Rect,
    hovered: bool,
    text: String,
}

/// The function returns the hovered face's full cut text. With visible focus (`keyboard`), it returns the active
/// part's cut text. If focus is visible and no part is active, `single` enables the sole part's cut text when that
/// part has no explicit tooltip. It returns no cut text when the component has its own tooltip.
fn face_cut(core: &super::CxCore<'_>, keyboard: bool, single: bool) -> Option<FaceCut> {
    if core.resolved.tooltip.is_some() {
        return None;
    }
    let paint = core.paint.borrow();
    let cut = |part: PartRef, text: &str, hovered: bool| {
        let rect = core.results.get(&(part.key, part.index))?.rect;
        Some(FaceCut { part, rect, hovered, text: text.to_owned() })
    };
    let hovered = paint.cut_faces.iter().find(|(part, _)| core.results.get(&(part.key, part.index)).is_some_and(|result| result.hovered));
    match hovered {
        Some((part, text)) => cut(*part, text, true),
        None if !keyboard => None,
        None => {
            let keyed = match core.active {
                Some(active) => paint.cut_faces.iter().find(|(part, _)| *part == active),
                None if single => paint.cut_faces.first(),
                None => None,
            };
            keyed.and_then(|(part, text)| cut(*part, text, false))
        }
    }
}

/// Step 16, after the component's report: advances the component's tooltip timer and shows its tooltip, or the
/// tooltip of the part the pointer or the keyboard is on.
pub(crate) fn run(core: &super::CxCore<'_>, mut input: TipIn<'_>) {
    // A hovered part's tooltip, else the hovered member's, else the keyboard's active part's.
    let part = match (part_tip(core, input.parts), &core.member_tip) {
        (Some(tip), _) if tip.hovered => Some(tip),
        (tip, member) => member
            .as_ref()
            .and_then(|member| Some(PartTip { part: member.part, spec: member.spec.as_ref()?, rect: member.rect, hovered: true }))
            .or(tip),
    };
    let keyboard = core.state.flags.contains(Flags::FOCUS_VISIBLE);
    // A hovered cut face precedes a different part's keyboard tooltip.
    let single = input.parts.parts().len() == 1 && input.parts.iter().all(|(_, extras)| extras.tooltip.is_none());
    let cut = if input.rich.is_none() { face_cut(core, keyboard, single) } else { None };
    let cut = cut.filter(|cut| part.as_ref().is_none_or(|tip| cut.hovered && !tip.hovered && cut.part != tip.part));
    let part = part.filter(|_| cut.is_none());
    let member_pressed =
        core.member_tip.as_ref().filter(|member| part.as_ref().is_some_and(|tip| tip.part == member.part)).map(|member| member.pressed);
    let (spec, rect, hovered, subject) = match (&part, &cut) {
        (Some(part), _) => (Some(part.spec), part.rect, part.hovered || keyboard, Some(part.part)),
        (None, Some(cut)) => (None, cut.rect, cut.hovered || keyboard, Some(cut.part)),
        // (a disabled root reports itself hovered by nothing, as egui's rule says, but it still explains itself: the
        // pointer over it counts for the tooltip, by the arena's hover of the root)
        (None, None) => (
            core.resolved.tooltip.map(Tooltip::spec),
            core.rect,
            core.response.hovered()
                || (!core.response.enabled() && crate::runtime::pointer::hovers(&core.ctx, core.id))
                || core.member_tip.as_ref().is_some_and(|member| member.explained.is_some())
                || keyboard,
            None,
        ),
    };
    let (shows_label, canvas_control, message) = (input.shows_label, input.canvas_control, input.message.as_deref());
    // With only the keyboard on the root of a component with parts, the root implies nothing: its rect is every part's,
    // so a label hung under it names nothing the user points at.
    let implies = input.parts.parts().is_empty() || core.response.hovered();
    let text = || match &part {
        Some(part) => Some(spec_text(&core.ctx, &core.env, part.spec, core.resolved.enabled)),
        None => text_of(core, shows_label, canvas_control, implies, message, cut.as_ref().map(|cut| cut.text.as_str())),
    };
    // A part's tooltip is dismissed by a press on that part. The component's own tooltip is dismissed by a press on the
    // component or on any of its parts: a select's face is a part, and the press on it opens the list.
    let pressed = match subject {
        Some(part) => member_pressed
            .or_else(|| core.results.get(&(part.key, part.index)).map(|result| result.press.phase.is_press()))
            .unwrap_or_else(|| core.press.phase.is_press()),
        None => core.press.phase.is_press() || core.results.values().any(|result| result.press.phase.is_press()),
    };
    // Only an item of a collection has toggle cells, and a member of a run took its own.
    let cell = core.env.facts_of(core.id).and_then(|_| cell_under(&core.ctx, core.id, core.response.layer_id));
    let hovered = hovered || cell.is_some();
    let plain = part.is_some() || input.rich.is_none();
    let explainer = if hovered && input.env.tooltips && plain { explain::explainer(&core.ctx) } else { None };
    // The pointer is on the component, one of its parts or its members, not only the keyboard.
    let pointed = hovered
        && (cell.is_some()
            || core.response.hovered()
            || core.member_tip.as_ref().is_some_and(|member| member.hovered)
            || core.results.values().any(|result| result.hovered)
            || pointer::hovers(&core.ctx, core.id));
    let explained = explainer
        .map(|explainer| (explainer, target_of(core, cell, input.parts, keyboard)))
        .filter(|(_, pointed)| !input.menu_row || pointed.from != From::Component);
    // The part a name is of only because the keyboard is on it.
    let keyboards = match (&part, &cut) {
        (Some(tip), _) if !tip.hovered => Some(tip.part),
        (None, Some(cut)) if !cut.hovered => Some(cut.part),
        _ => None,
    };
    let rich = input.rich.take();
    let look = |explainer: &Explainer| {
        let (_, pointed) = explained.as_ref()?;
        look_up(core, explainer, pointed, &input)
    };
    let explain = explained.as_ref().map(|(explainer, pointed)| Explain {
        explainer: explainer.clone(),
        target: pointed.target.clone(),
        spot: pointed.spot,
        whole: Spot { part: None, rect: core.rect, node: core.id },
        pressed: pointed.pressed || core.press.phase.is_press() || core.results.values().any(|result| result.press.phase.is_press()),
        apart: pointed.under_pointer && keyboards.is_some_and(|named| pointed.target.part != Some(named)),
        look: &look,
    });
    let call = TipCall {
        ctx: &core.ctx,
        owner: core.memory.owner(),
        id: core.id,
        env: input.env,
        layer: input.ui.layer_id(),
        rect,
        text: &text,
        rich: if part.is_some() { None } else { rich },
        spec,
        at_pointer: false,
        wants_input: hovered,
        pointed,
        pressed,
        // A list, menu or panel the component opened hangs where its tooltip would, so none of its tooltips shows over it,
        // however it was opened.
        opened: core.state.flags.contains(Flags::OPEN),
        subject,
        describes: subject.is_none().then_some(core.id),
        explain,
    };
    show_tip(call);
}

/// The part under the pointer of the component or the member `id`. A disabled part reports no hover, so a part whose rect
/// holds the pointer counts while the component is hovered.
pub(crate) fn part_under<'a>(core: &'a super::CxCore<'_>, parts: &[PartDecl], id: egui::Id) -> Option<(PartRef, &'a PartResult)> {
    let at = |decl: &PartDecl| {
        let part = PartRef { key: decl.key, index: decl.index };
        core.results.get(&(part.key, part.index)).map(|result| (part, result))
    };
    if let Some(found) = parts.iter().filter_map(at).find(|(_, result)| result.hovered) {
        return Some(found);
    }
    if !core.response.hovered() && !pointer::hovers(&core.ctx, id) {
        return None;
    }
    let pos = core.ctx.input(|input| input.pointer.latest_pos())?;
    let to_screen = areas::layer_to_screen(&core.ctx, core.response.layer_id);
    parts.iter().filter_map(at).find(|(_, result)| (to_screen * result.rect).contains(pos))
}

/// What the pointer or the keyboard is on, found with none of the component's access data.
struct Pointed {
    target: Target,
    spot: Spot,
    pressed: bool,
    /// The pointer is on a member, a toggle cell or a part, not only the keyboard.
    under_pointer: bool,
    from: From,
}

/// What a target is: how the app is asked for its text.
#[derive(Clone, Copy, PartialEq, Eq)]
enum From {
    /// A member or a toggle cell: its key is known.
    Keyed {
        falls_back: bool,
    },
    /// A part of the component: its node knows its key. `greyed` out by itself, whatever the component is.
    Part {
        part: PartRef,
        greyed: bool,
    },
    Component,
}

/// The member, the toggle cell or the part under the pointer, else the part or the member the keyboard is on, else the
/// component.
fn target_of(core: &super::CxCore<'_>, cell: Option<(CellKey, bool)>, parts: &Decls, keyboard: bool) -> Pointed {
    let member = |hovered: bool| core.member_tip.as_ref().filter(|member| member.hovered == hovered).and_then(|member| member.explained.clone());
    let over = member(true).or_else(|| cell.map(|(cell, pressed)| cell.target(pressed)));
    let under = if over.is_none() { part_under(core, parts.parts(), core.id) } else { None };
    let under_pointer = over.is_some() || under.is_some();
    let part = under.or_else(|| {
        let active = core.active.filter(|_| keyboard && over.is_none())?;
        core.results.get(&(active.key, active.index)).map(|result| (active, result))
    });
    if let Some(member) = over.or_else(|| if part.is_none() { member(false) } else { None }) {
        let MemberTarget { part, rect, node, key, enabled, falls_back, pressed } = member;
        let target = Target { part: Some(part), key, command: None, enabled, takes_press: true };
        return Pointed { target, spot: Spot { part: Some(part), rect, node }, pressed, under_pointer, from: From::Keyed { falls_back } };
    }
    let key = core.resolved.automation_key.map(std::sync::Arc::from);
    let command = core.command.as_deref().map(|command| std::sync::Arc::from(command.command.id.as_ref()));
    let enabled = core.resolved.enabled;
    let Some((part, result)) = part else {
        let target = Target { part: None, key, command, enabled, takes_press: true };
        return Pointed { target, spot: Spot { part: None, rect: core.rect, node: core.id }, pressed: false, under_pointer, from: From::Component };
    };
    let greyed = result.inactive || core.paint.borrow().faces.iter().any(|face| face.part == part && !face.enabled);
    let enabled = enabled && !greyed;
    let target = Target { part: Some(part), key, command, enabled, takes_press: result.sense.takes_press() };
    let spot = Spot { part: Some(part), rect: result.rect, node: crate::runtime::access::sub_node_id(core.id, part) };
    Pointed { target, spot, pressed: false, under_pointer, from: From::Part { part, greyed } }
}

/// Asks the app for the text of `pointed`, else of the component it belongs to.
fn look_up(core: &super::CxCore<'_>, explainer: &Explainer, pointed: &Pointed, input: &TipIn<'_>) -> Option<Found> {
    let enabled = pointed.target.enabled;
    let of_target = |key: Option<&str>, enabled: bool| {
        let text = explainer.explain(&Explained::key(key?).enabled(enabled))?;
        Some(Found { text: text.into(), part: pointed.spot.part })
    };
    match pointed.from {
        From::Keyed { falls_back } => {
            let found = of_target(pointed.target.key.as_deref(), enabled);
            if found.is_some() || !falls_back {
                return found;
            }
        }
        From::Part { part, greyed } => {
            let facts = (input.part_facts)(part);
            let key = facts.as_ref().and_then(|facts| facts.key.as_deref());
            let greyed = greyed || facts.as_ref().is_some_and(|facts| !facts.enabled);
            let found = of_target(key, core.resolved.enabled && !greyed);
            if found.is_some() || is_own_control(core, input.parts, (part, greyed), facts.and_then(|facts| facts.button).as_deref()) {
                return found;
            }
        }
        From::Component => {}
    }
    if input.menu_row {
        return None;
    }
    let command = core.command.as_deref().map(|command| command.command.id.as_ref());
    let control = Explained { key: core.resolved.automation_key, command, enabled: core.resolved.enabled };
    Some(Found { text: explainer.explain(&control)?.into(), part: None })
}

/// Whether the part `part` is a control of its own inside the component: it takes a press, or did until it was `greyed`
/// out, and it has a name that is
/// not the component's, in a tooltip or as a button (`button` on its node, or on its painted face). The app's text for
/// the component says nothing true of it: the star on a theme's chip does not pick the theme.
fn is_own_control(core: &super::CxCore<'_>, parts: &Decls, (part, greyed): (PartRef, bool), button: Option<&str>) -> bool {
    let Some((decl, extras)) = parts.iter().find(|(decl, _)| decl.key == part.key && decl.index == part.index) else { return false };
    if !greyed && !decl.sense.takes_press() {
        return false;
    }
    let text = |tooltip: &Tooltip| resolve_spec(&core.env, tooltip.spec(), core.resolved.enabled);
    let tooltip = extras.tooltip.as_ref().map(text);
    let whole = core.resolved.tooltip.map(text);
    let own = |name: &str| !name.is_empty() && name != core.resolved.label && whole.as_deref() != Some(name);
    let paint = core.paint.borrow();
    let mut faces = paint.faces.iter().filter(|face| face.part == part && face.role == crate::contract::Role::BUTTON);
    tooltip.as_deref().is_some_and(own) || button.is_some_and(own) || faces.any(|face| matches!(&face.name, Name::Text(name) if own(name)))
}

/// What tells one member's part under the pointer from the next.
#[derive(Clone, PartialEq)]
pub(crate) struct MemberPartOf {
    pub member: egui::Id,
    pub part: PartRef,
    pub enabled: bool,
    /// The member's own key.
    pub key: Option<std::sync::Arc<str>>,
}

/// The key and the enabled state of a member's part, from the part's node.
#[derive(Clone)]
pub(crate) struct MemberPartFacts {
    pub key: Option<std::sync::Arc<str>>,
    pub enabled: bool,
}

/// What the access data of the member's part under the pointer said, kept while the pointer stays on it: a member has no
/// lifetime memory of its own.
#[derive(Default)]
pub(crate) struct MemberPart(Option<(MemberPartOf, MemberPartFacts)>);

/// The facts of the member's part `of`. `build` reads them from the member's access data, once for each part the pointer
/// comes to.
pub(crate) fn member_part(ctx: &egui::Context, of: MemberPartOf, build: impl FnOnce() -> MemberPartFacts) -> MemberPartFacts {
    let held = pass_state::with::<MemberPart, _>(ctx, |held| held.0.as_ref().filter(|(held, _)| *held == of).map(|(_, facts)| facts.clone()));
    held.unwrap_or_else(|| {
        let facts = build();
        pass_state::with::<MemberPart, _>(ctx, |held| held.0 = Some((of, facts.clone())));
        facts
    })
}

impl CellKey {
    /// The cell as the app may explain it. `pressed` while its collection holds a press on it.
    pub(crate) fn target(self, pressed: bool) -> MemberTarget {
        let CellKey { part, rect, key, node, enabled } = self;
        MemberTarget { part, rect, node, key: Some(key), enabled, falls_back: false, pressed }
    }
}

/// Shows `tooltip` for a raw egui response during the app migration: the same delay, grace and placement as a
/// component's tooltip, none of its pipeline.
pub fn attach(response: &egui::Response, tooltip: &Tooltip) {
    let ctx = &response.ctx;
    let Some(env) = Env::root_of(ctx) else { return };
    memory::register_owner(ctx, response.id);
    let spec = tooltip.spec();
    let text = || Some(spec_text(ctx, &env.view(), spec, response.enabled()));
    let call = TipCall {
        ctx,
        owner: response.id,
        id: response.id,
        env: &env,
        layer: response.layer_id,
        rect: response.rect,
        text: &text,
        rich: None,
        spec: Some(spec),
        at_pointer: false,
        wants_input: response.hovered() || response.has_focus(),
        pointed: response.hovered(),
        pressed: crate::runtime::egui::response::is_pressed(response),
        opened: false,
        subject: None,
        describes: Some(response.id),
        explain: None,
    };
    show_tip(call);
}

/// Shows `tip` at the pointer for a surface whose tips have no part of their own (a canvas tool's hover tip): the same
/// delay, grace, look and hiding as a component's tooltip, placed at the pointer whatever the tip's `at` says.
///
/// `owner` is whose memory keeps the timer: a component, or an id of the surface's own. `at` is where the pointer rests in
/// `ui`'s layer, `None` once it left; `pressed` is a press or drag that hides the tip. With no tip, a tip shown hides.
pub fn at_pointer(ui: &Ui, owner: egui::Id, tip: Option<&Tooltip>, at: Option<egui::Pos2>, pressed: bool) {
    let ctx = ui.ctx();
    // An id that is no component is registered by nothing else, and the end hook would drop its box in every pass.
    memory::register_owner(ctx, owner);
    let env = Env::of(ui);
    let spec = tip.map(Tooltip::spec);
    let text = || spec.map(|spec| spec_text(ctx, &env.view(), spec, true));
    let call = TipCall {
        ctx,
        owner,
        id: sub(owner, "pointer tip"),
        env: &env,
        layer: ui.layer_id(),
        rect: Rect::from_center_size(at.unwrap_or_default(), Vec2::ZERO),
        text: &text,
        rich: None,
        spec,
        at_pointer: true,
        wants_input: at.is_some(),
        pointed: at.is_some(),
        pressed,
        opened: false,
        subject: None,
        describes: Some(owner),
        explain: None,
    };
    show_tip(call);
}

/// What `show_tip` shows a tooltip from.
struct TipCall<'a> {
    ctx: &'a egui::Context,
    /// Whose memory holds the timer: the component, or the raw response.
    owner: egui::Id,
    id: egui::Id,
    env: &'a Env,
    /// The layer the rect is in.
    layer: areas::Layer,
    /// The rect the tooltip hangs from, in the layer's space.
    rect: Rect,
    /// Builds the text; `show_tip` calls it only for a tooltip that is wanted or shown.
    text: &'a dyn Fn() -> Option<String>,
    rich: Option<TipFn<'a>>,
    spec: Option<&'a TooltipSpec>,
    /// The tooltip shows at the pointer whatever its spec's `at` says. Such a tip has no subject a press could
    /// dismiss it from: it hides only while the press lasts.
    at_pointer: bool,
    /// The pointer rests on the subject or the keyboard is on it.
    wants_input: bool,
    /// The pointer rests on it, not only the keyboard.
    pointed: bool,
    pressed: bool,
    /// A popup or container the owner opened shows: the tooltip hides while it does.
    opened: bool,
    subject: Option<PartRef>,
    /// The node the tooltip describes; `None` for a part's tooltip.
    describes: Option<egui::Id>,
    /// What the app may explain; `None` unless the pointer or the keyboard is on it.
    explain: Option<Explain<'a>>,
}

fn show_tip(call: TipCall<'_>) {
    let TipCall {
        ctx,
        owner,
        id,
        env,
        layer: rect_layer,
        rect,
        text: build,
        rich,
        spec,
        at_pointer,
        wants_input,
        pointed,
        pressed,
        opened,
        subject,
        describes,
        explain,
    } = call;
    let independent = rich.is_some() && spec.is_some_and(|spec| spec.independent_rich_content);
    let wants_input = wants_input && (env.tooltips || independent);
    // What only the keyboard is on makes way for the box of another component the pointer is on: whether there is one, and
    // whether it has grown.
    let other = if wants_input && !pointed {
        replay::note_input(ctx, Input::Tips);
        held_by_pointer(ctx).into_iter().filter(|(held, _)| *held != owner).map(|(_, grown)| grown).reduce(|a, b| a || b)
    } else {
        None
    };
    let explain = explain.filter(|_| other.is_none());
    let state_id = sub(id, "tip_state");
    let built = std::cell::OnceCell::new();
    let text = || built.get_or_init(build).as_deref().filter(|text| !text.is_empty());
    let named = wants_input && other != Some(true) && (rich.is_some() || text().is_some());
    // A component no pointer or keyboard wants a tooltip of, with no timer or fading layer left from before, has
    // nothing to advance.
    if !named && explain.is_none() && !store::exists::<TipState>(ctx, state_id) {
        return;
    }
    let now = frame::clock(ctx);
    let mut state = store::take::<TipState>(ctx, state_id).unwrap_or_else(|| {
        memory::adopt::<TipState>(ctx, owner, state_id);
        TipState::default()
    });
    if state.subject != subject {
        state = TipState { subject, rest: state.rest.take(), drawn: state.drawn.take(), ..TipState::default() };
    }
    let when_now = spec.is_some_and(|spec| spec.when == TooltipWhen::Now);
    let screen = areas::layer_to_screen(ctx, rect_layer) * rect;
    if !wants_input {
        state.dismissed = false;
    } else if pressed && !at_pointer {
        state.dismissed = true;
    }
    let blocked = pressed || opened || overlay_blocks(ctx, screen.center()) || pointer::press_captured(ctx) || drag::running(ctx);
    state.rest = explain.as_ref().map(|explain| Rest::on(state.rest.take(), explain, blocked || explain.pressed, now));
    if let Some(rest) = &mut state.rest {
        rest.keyed((!pointed).then(|| keys::sent(ctx)), now);
    }
    // One box, for what the pointer is on: the name of the keyboard's part makes way for the text of the pointer's.
    let apart = explain.as_ref().is_some_and(|explain| explain.apart) && state.rest.as_ref().is_some_and(Rest::has_text);
    let named = named && !apart;
    if named {
        state.since.get_or_insert(now);
    } else {
        state.since = None;
    }
    // A press on the subject silences its name, and what is explained under that name.
    let silent = named && state.dismissed;
    let due = state.since.map(|since| since + if when_now { 0.0 } else { DELAY });
    let coming = state.rest.as_ref().and_then(Rest::due).filter(|_| !silent).map(|(found, due)| (found.clone(), due));
    let in_grace = pass_state::with::<Grace, _>(ctx, |grace| grace.0.is_some_and(|hid| now - hid < GRACE));
    let grown = !blocked && coming.as_ref().is_some_and(|(_, due)| now >= *due);
    let show = grown || (!blocked && !silent && due.is_some_and(|due| now >= due || in_grace));
    hold(ctx, (owner, id), (pointed && !blocked && ((named && !silent) || coming.is_some())).then_some(grown));
    // One request, for the next moment the box changes.
    let next =
        [due.filter(|_| !show && !silent), coming.as_ref().map(|(_, due)| *due)].into_iter().flatten().filter(|due| *due > now).reduce(f64::min);
    if let Some(next) = next.filter(|_| !blocked) {
        repaint::request_after(ctx, pass::current_viewport(ctx), next - now);
    }
    if state.shown && !show {
        pass_state::with::<Grace, _>(ctx, |grace| grace.0 = Some(now));
    }
    state.shown = show;
    let tip_id = sub(id, "tip");
    let presence = motion::layer_presence(ctx, tip_id, owner, env.motion, show, overlay_motion());
    if !presence.visible {
        state.drawn = None;
        if state.since.is_some() || state.dismissed || state.rest.is_some() {
            store::put(ctx, state_id, state);
        }
        overlay::forget_layer(ctx, tip_id, owner);
        return;
    }
    let drawn = match state.drawn.take().filter(|_| !show) {
        // The name of the same subject may still change as it fades, and one taken away under the pointer (a message that
        // is true no more) or by a press (a canvas tool's tip) goes at once; what the rest was built from is gone.
        Some(mut last) => {
            if !last.grown
                && last.subject == subject
                && rich.is_none()
                && let Some(text) = text().or((wants_input || pressed).then_some(""))
            {
                text.clone_into(&mut last.text);
            }
            last
        }
        None => {
            let found = coming.as_ref().map(|(found, _)| found);
            let spot = found.zip(explain.as_ref()).map(|(found, explain)| explain.spot_of(found));
            // A box with no name hangs from what it explains; a part's explanation describes the part.
            let rect = spot.filter(|_| !named).map_or(rect, |spot| spot.rect);
            let describes = spot.filter(|_| grown).map_or(describes, |spot| Some(spot.node));
            let anchor = areas::layer_to_screen(ctx, rect_layer) * rect;
            let name = if rich.is_some() || apart { None } else { text() };
            let at_pointer = at_pointer || spec.is_some_and(|spec| spec.at == TooltipAt::Pointer);
            draw_box(ctx, env, (rect, anchor), at_pointer, (name, found.map(|found| &*found.text), grown), (subject, describes))
        }
    };
    let tooltip = Overlay::tooltip().place(drawn.place.clone());
    let layer =
        Layer { id: tip_id, owner, overlay: &tooltip, anchor: drawn.anchor, env, exiting: !show, fade: presence.t, size: drawn.size, region: None };
    state.drawn = Some(drawn.clone());
    store::put(ctx, state_id, state);
    let mut rich = rich;
    overlay::host(ctx, &layer, &mut |ui| match rich.take() {
        Some(content) => content(ui),
        // A rich tip that shows with plain tooltips off fades out empty once its host has none: the plain text the
        // control takes back must not show in its layer.
        None if !env.tooltips => {}
        None => {
            if !drawn.text.is_empty() {
                let (text, grown, wrap) = (drawn.text.as_str(), drawn.grown, drawn.wrap);
                let tip = TipText { common: Common::default(), text, grown, wrap }.id_salt(tip_id).show(ui);
                if let Some(node) = drawn.describes {
                    describe(ctx, node, tip.id);
                }
            }
        }
    });
}

/// The box over `rect`, `anchor` on the screen: the name `name`, with the explanation `more` under it once it has
/// `grown`. While the explanation is still to come, the name's box takes the side the grown card will, and beside a menu
/// the height too; under or over its subject it stands across the window where it does with no explanation. `at_pointer`,
/// each box is placed by its own size.
fn draw_box(
    ctx: &egui::Context,
    env: &Env,
    (rect, anchor): (Rect, Rect),
    at_pointer: bool,
    (name, more, grown): (Option<&str>, Option<&str>, bool),
    (subject, describes): (Option<PartRef>, Option<egui::Id>),
) -> Drawn {
    let full = match (name, more) {
        (Some(name), Some(more)) => Some(format!("{name}\n{more}")),
        (None, Some(more)) => Some(more.to_owned()),
        (_, None) => None,
    };
    let mut anchor = anchor;
    // The wrap width and the size of the grown card.
    let mut card = full.as_deref().map(|full| {
        let wrap = widest_card(ctx, env).min(EXPLAIN_WRAP);
        (wrap, card_size(ctx, env, full, wrap, true))
    });
    let place = if at_pointer {
        Place::anchored(Anchor::Pointer, Side::Below, Align::Start)
    } else if let Some(menu) = menu_at(ctx, anchor.center()) {
        // Menu tooltips sit outside the menu, including tooltips for individual icons.
        let room = overlay::layer_room(ctx);
        let beside = (menu.left() - room.left()).max(room.right() - menu.right());
        let side = if beside < MIN_BESIDE {
            anchor = menu;
            match full.as_deref() {
                Some(full) => {
                    let (across, wrap, size) = place_card(ctx, env, menu, name, full);
                    card = Some((wrap, size));
                    if grown {
                        (anchor.min.x, anchor.max.x) = (across.min, across.max);
                    }
                    side_for(ctx, env, menu, size.y, Side::Above)
                }
                None => Side::Above,
            }
        } else {
            anchor.min.x = menu.left();
            anchor.max.x = menu.right();
            match (full.as_deref(), &mut card) {
                (Some(full), Some((wrap, size))) => {
                    let (side, across) = beside_menu(env, menu, room, size.x);
                    if *wrap > across {
                        *wrap = across;
                        *size = card_size(ctx, env, full, across, true);
                    }
                    // Both boxes start as high as the grown card has to, to end inside the window.
                    anchor.min.y = anchor.min.y.min((room.bottom() - size.y).max(room.top()));
                    side
                }
                _ => Side::End,
            }
        };
        Place::anchored(Anchor::Rect(anchor), side, Align::Start)
    } else if let Some(full) = full.as_deref() {
        let (across, wrap, size) = place_card(ctx, env, anchor, name, full);
        card = Some((wrap, size));
        let side = side_for(ctx, env, anchor, size.y, Side::Below);
        // The name's box keeps its place; the grown card shares an edge with it.
        if grown {
            (anchor.min.x, anchor.max.x) = (across.min, across.max);
        }
        Place::anchored(Anchor::Rect(anchor), side, Align::Start)
    } else {
        Place::anchored(Anchor::Rect(rect), Side::Below, Align::Start)
    };
    let (wrap, size) = card.unzip();
    Drawn {
        place,
        anchor,
        subject,
        describes,
        text: full.filter(|_| grown).or_else(|| name.map(str::to_owned)).unwrap_or_default(),
        grown,
        wrap: wrap.filter(|_| grown),
        // A grown card is placed by the size it takes in this pass: by the name card's size, the one the layer had, it
        // would stand over its subject near the window's edge until something repainted.
        size: size.filter(|_| grown),
    }
}

/// The width the tooltip's layer offers a card.
fn widest_card(ctx: &egui::Context, env: &Env) -> f32 {
    let room = overlay::layer_room(ctx);
    Overlay::tooltip().capped_size(room.size(), env.tokens.space.inset.screen).x.min(room.width())
}

/// The size the card of `text` takes, wrapped at `wrap`; a `grown` card has the air of a one-line one around it.
fn card_size(ctx: &egui::Context, env: &Env, text: &str, wrap: f32, grown: bool) -> Vec2 {
    let style = crate::style::resolve_style(&StyleCx::of_env(ctx, env), TipTextStyleKey, ctx, <TipText<'static> as Component>::style);
    let ink = egui::Color32::PLACEHOLDER;
    let text_env = TextEnv { tokens: &env.tokens, direction: env.direction, ink, fonts: crate::fonts::stack_facts(ctx) };
    let run = TextRun::new(text).wrap(Wrap::Wrap);
    let air = if grown { style.air(TextRun::new("x").layout(ctx, &text_env, f32::INFINITY).size().y) } else { 0.0 };
    style.card_size(wrap, |width| run.layout(ctx, &text_env, width).size() + Vec2::new(0.0, air))
}

/// Where the grown card of `full` stands across the window, its wrap width and its size. The box of `name` starts at the
/// start of `anchor`, or as far in as it has to to end inside the window. The card starts at the start of `anchor` too and
/// wraps into the room up to the window's edge. With too little room there, and more the other way, it ends where the
/// name's box ends and wraps into the room up to the other edge. With no name and too little room it takes its own width
/// and stands against the edge.
fn place_card(ctx: &egui::Context, env: &Env, anchor: Rect, name: Option<&str>, full: &str) -> (egui::Rangef, f32, Vec2) {
    let room = overlay::layer_room(ctx);
    let rtl = env.layer_direction().is_rtl();
    let widest = widest_card(ctx, env);
    let named = name.map_or(0.0, |name| card_size(ctx, env, name, widest, false).x);
    let want = EXPLAIN_WRAP.max(named).min(widest);
    let beside = if rtl { anchor.right() - room.left() } else { room.right() - anchor.left() };
    // Where the name's box ends, and the room from there back to the other edge of the window.
    let end = if rtl { (anchor.right() - named).max(room.left()) } else { (anchor.left() + named).min(room.right()) };
    let back = if rtl { room.right() - end } else { end - room.left() };
    let starts = beside >= EXPLAIN_LEAST.max(named) || (name.is_some() && beside >= back);
    let ends = name.filter(|_| !starts).map(|_| end);
    let wrap = match ends {
        _ if starts => want.min(beside),
        Some(_) => want.min(back),
        None => want,
    };
    let size = card_size(ctx, env, full, wrap, true);
    let across = if rtl {
        let right = ends.map_or(anchor.right(), |end| end + size.x).max(room.left() + size.x).min(room.right());
        egui::Rangef::new(right - size.x, right)
    } else {
        let left = ends.map_or(anchor.left(), |end| end - size.x).min(room.right() - size.x).max(room.left());
        egui::Rangef::new(left, left + size.x)
    };
    (across, wrap, size)
}

/// The side of `anchor` a card `height` high takes, as the overlay's placement would choose it: `wanted`, below or above,
/// or the other when the room there is too short and the other's is larger.
fn side_for(ctx: &egui::Context, env: &Env, anchor: Rect, height: f32, wanted: Side) -> Side {
    let room = overlay::layer_room(ctx);
    let (below, above) = (room.bottom() - anchor.bottom(), anchor.top() - room.top());
    let (here, there, other) = if wanted == Side::Above { (above, below, Side::Below) } else { (below, above, Side::Above) };
    let gap = env.tokens.space.inset.screen;
    if here < height + gap && there > here { other } else { wanted }
}

/// The side of `menu` a card `width` wide takes, as the overlay's placement would choose it, and the room it has there:
/// the end, or the start when the card is too wide for the end and the start has more room.
fn beside_menu(env: &Env, menu: Rect, room: Rect, width: f32) -> (Side, f32) {
    let gap = env.tokens.space.inset.screen;
    let (left, right) = (menu.left() - room.left() - gap, room.right() - menu.right() - gap);
    let (start, end) = if env.layer_direction().is_rtl() { (right, left) } else { (left, right) };
    if end < width && start > end { (Side::Start, start) } else { (Side::End, end) }
}

fn overlay_motion() -> motion::MotionSpec {
    motion::spec::OPEN_FADE
}

/// Whether a menu owns the keys: tooltips stay hidden then.
/// An open menu blocks the tooltips of what lies outside it; its own rows keep theirs.
fn overlay_blocks(ctx: &egui::Context, at: egui::Pos2) -> bool {
    crate::runtime::overlay::class_open_away_from(ctx, OwnerClass::Menu, at)
}

/// This returns the screen rect of an open menu that contains `at`.
fn menu_at(ctx: &egui::Context, at: egui::Pos2) -> Option<Rect> {
    crate::runtime::overlay::class_rect_at(ctx, OwnerClass::Menu, at)
}

/// The look of a tooltip card.
///
/// The card's surface and metrics are its own, not the framework's `#[style(..)]` parts: [`TipStyle::paint`] and
/// `TipText` both lay out and paint the card through `card_size` and `paint_card`, so the framework neither pads nor
/// paints a surface for `TipText`, and the card paints once.
#[derive(Clone, Debug, PartialEq, ComponentStyle)]
#[non_exhaustive]
pub struct TipStyle {
    /// The card's surface.
    surface: SurfaceLook,
    /// The card's padding, least size and wrap width.
    card: Metrics,
    /// What the framework adds around `TipText`: nothing, as the card is its whole paint.
    #[style(metrics)]
    metrics: Metrics,
    /// How far below the pointer a card drawn at the pointer stands, clear of the cursor.
    below: f32,
}

impl TipStyle {
    /// The tooltip card's look in the scope `ui` paints in: the style the tooltips themselves resolve, through the
    /// same style registry, so a theme's tooltip look applies to every card. It takes the `PaintUi`, not an `Env`: the
    /// registry is per context, and an `Env` carries none.
    pub fn of(ui: &super::PaintUi<'_>) -> std::sync::Arc<TipStyle> {
        let ctx = ui.ui.ctx();
        let cx = StyleCx::of_env(ctx, ui.env);
        crate::style::resolve_style(&cx, TipTextStyleKey, ctx, <TipText<'static> as Component>::style)
    }

    /// Paints `text` on a tooltip card below the pointer at `at`: a tip that follows a gesture (a drag's offset or
    /// level), which shows at once and through the press, where a hover tooltip would wait and hide. The card stays
    /// inside the clip in force: past the bottom it stands above the pointer, past an edge it moves back in.
    pub fn paint(&self, ui: &mut super::PaintUi<'_>, text: &str, at: egui::Pos2) {
        if text.is_empty() || !at.is_finite() {
            return;
        }
        let clip = ui.ui.clip_rect();
        let run = TextRun::new(text).wrap(Wrap::Wrap);
        let draw = ui.draw();
        let size = self.card_size(clip.width(), |width| draw.layout(&run, width).size());
        let mut top = at.y + self.below;
        if top + size.y > clip.bottom() {
            top = at.y - self.below - size.y;
        }
        let left = at.x.min(clip.right() - size.x).max(clip.left());
        let top = top.min(clip.bottom() - size.y).max(clip.top());
        self.paint_card(ui, Rect::from_min_size(egui::pos2(left, top), size), &run, 0.0);
    }

    /// The size of the card for a text `room` points across: the text's size from `text_size` at the wrap width the
    /// card leaves it (the room less the padding, capped at the card's wrap width), plus the padding, and at least the
    /// card's least size.
    fn card_size(&self, room: f32, text_size: impl FnOnce(f32) -> Vec2) -> Vec2 {
        let pad = self.card.padding;
        let (across, down) = (pad.start + pad.end, pad.top + pad.bottom);
        let room = (room - across).max(0.0);
        let text = text_size(self.card.max_width.map_or(room, |max| max.min(room)));
        (text + Vec2::new(across, down)).max(self.card.min_size)
    }

    /// The room a one-line card leaves above and below a line `line` high.
    fn air(&self, line: f32) -> f32 {
        (self.card.min_size.y - line).max(0.0)
    }

    /// Paints the card over `rect`: its surface, and `run` inside its padding in the card's ink, not in that of the
    /// surface under it.
    fn paint_card(&self, ui: &super::PaintUi<'_>, rect: Rect, run: &TextRun<'_>, air: f32) {
        let state = crate::style::StateSet::default();
        ui.draw().surface_look(rect, &self.surface, &state);
        let ink = super::steps::surface_ink(Some(&self.surface), &state, ui.ink);
        let draw = crate::primitives::Draw::new(
            ui.ui.painter(),
            ui.record,
            crate::primitives::DrawEnv {
                tokens: &ui.env.tokens,
                direction: ui.env.direction,
                ink,
                mark: ui.env.get::<crate::primitives::FlagMark>(),
            },
        )
        .text_direction(ui.env.text_direction)
        .data(ui.data);
        let pad = self.card.padding;
        let inner = Rect::from_min_max(
            egui::pos2(rect.left() + pad.start, rect.top() + pad.top + air / 2.0),
            egui::pos2(rect.right() - pad.end, rect.bottom() - pad.bottom - air / 2.0),
        );
        draw.text(inner, run);
    }
}

/// The text of a tooltip, on a popup surface.
#[derive(crate::contract::Component)]
#[component(sample = TipText::sample)]
pub(crate) struct TipText<'a> {
    #[common]
    common: Common,
    text: &'a str,
    /// The card holds an explanation: its lines keep the room above and below that a one-line card has.
    grown: bool,
    /// How wide the card wraps, in place of the room its layer offers.
    wrap: Option<f32>,
}

impl TipText<'static> {
    fn sample() -> Self {
        TipText { common: Common::default(), text: "Hides the layer", grown: false, wrap: None }
    }
}

impl Component for TipText<'_> {
    const ROLE: super::Role = super::Role::TOOLTIP;
    const PARTS: bool = false;
    const INPUT: craft_behavior::Input = craft_behavior::Input::Display;
    type Style = TipStyle;
    type Output = egui::Response;

    fn style(cx: &StyleCx<'_>, _: TipTextStyleKey) -> TipStyle {
        let fill = StyleColor(cx.surface(SurfaceKind::Popup).fill);
        TipStyle {
            surface: SurfaceLook::new(Stateful::new(fill)).kind(SurfaceKind::Popup),
            card: cx.control().metrics(),
            metrics: Metrics::new(),
            below: cx.tokens.size.hit.target,
        }
    }

    fn measure(&mut self, cx: &super::MeasureCx<'_, Self>) -> Vec2 {
        let run = TextRun::new(self.text).wrap(Wrap::Wrap);
        let air = if self.grown { cx.style.air(cx.layout_at(&TextRun::new("x"), f32::INFINITY).size().y) } else { 0.0 };
        let room = cx.room.unwrap_or(f32::INFINITY).min(self.wrap.unwrap_or(f32::INFINITY));
        cx.style.card_size(room, |width| cx.layout_at(&run, width).size() + Vec2::new(0.0, air))
    }

    fn sense(&self) -> craft_behavior::Sense {
        craft_behavior::Sense::empty()
    }

    fn access(&self, access: &mut Access, _: &Cx<'_, Self>) {
        access.name(Name::Text(self.text.to_owned()));
    }

    /// The card at the place the overlay gave the tip.
    fn paint(&mut self, ui: &mut super::PaintUi<'_>, cx: &Cx<'_, Self>) {
        let air = if self.grown { cx.style.air(ui.draw().layout(&TextRun::new("x"), f32::INFINITY).size().y) } else { 0.0 };
        cx.style.paint_card(ui, cx.rect, &TextRun::new(self.text).wrap(Wrap::Wrap), air);
    }

    fn finish(self, cx: Cx<'_, Self>) -> egui::Response {
        cx.response.clone()
    }
}
