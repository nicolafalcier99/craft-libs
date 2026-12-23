//! The on-screen keyboard pane (`Options::keyboard`): a US ANSI layout coloured by who holds each key with the
//! chosen modifiers, modifier toggles, the shortcuts of the clicked key and Assign to Selected.

use std::collections::HashMap;
use std::sync::Arc;

use craft_behavior::ColumnWidth;
use craft_behavior::nav::NavShape;
use craft_behavior::{Metrics, PartKey, Roving, Sense};
use craft_keymap::{Binding, Chord, CommandRef, Holder, Key, Keymap, Mods, Overrides, Platform, Scope, Trigger};
use craft_theme::Variant;
use craft_theme::variant::{Emphasis, Tone};
use craft_ui::buttons::{Button, ToggleButton};
use craft_ui::contract::{
    Access, Bind, BodyCx, Component, Cx, Gap, Input, MeasureCx, Name, NoValue, Outcome, PaintUi, PartsCx, Pointer as _, Props as _, Role, Scroll,
    Show as _, ShowContainer as _, Sizing, clicked,
};
use craft_ui::display::{Badge, Text};
use craft_ui::layout_components::{Grid, Row, Stack};
use craft_ui::primitives::{PaintShape, StrokeWidth, TextRun, Wrap};
use craft_ui::style::{ComponentStyle, FocusLook, StyleColor, StyleCx, SurfaceKind, TextLook, TypeRole};
use egui::{Color32, CornerRadius, Pos2, Rect, Response, Ui, Vec2, vec2};

use super::state::{DialogState, Env};
use super::view::part;
use super::words::Say;
use super::{CapNames, KeyboardPlace};

/// The keyboard's width and height in key units: 15 for the main block, a gap, 3 for the navigation cluster; six
/// rows and the gap under the function row.
const UNITS_W: f32 = 18.5;
const UNITS_H: f32 = 6.25;
/// The gap under the function row, in key units.
const ROW_GAP: f32 = 0.25;
/// Where the navigation cluster starts, in key units.
const NAV_AT: f32 = 15.5;

/// The share of the pane's width the keys take beside the clicked key's shortcuts, and the share those take.
const CAPS_SHARE: f32 = 0.7;
const LIST_SHARE: f32 = 0.3;
const COLUMNS: [ColumnWidth; 2] = [ColumnWidth::fill(CAPS_SHARE), ColumnWidth::fill(LIST_SHARE)];

/// With [`Options::key_sections`](super::Options::key_sections): a number pad beside the navigation cluster, and above
/// the function row the section names and F13 to F24.
const PAD_AT: f32 = 18.75;
const WHOLE_W: f32 = 22.75;
const SECTION_H: f32 = 0.8;
const UPPER_AT: f32 = SECTION_H + 0.2;
const FUNCTION_AT: f32 = UPPER_AT + 1.0;
const WHOLE_H: f32 = FUNCTION_AT + 1.0 + ROW_GAP + 5.0;

/// The whole keyboard takes more of the width than the plain pane's keys: its caps carry names on 22 columns.
const WHOLE_COLUMNS: [ColumnWidth; 2] = [ColumnWidth::fill(0.82), ColumnWidth::fill(0.18)];
/// With a mouse side, the column beside the keys is wider.
const MOUSE_COLUMNS: [ColumnWidth; 2] = [ColumnWidth::fill(0.76), ColumnWidth::fill(0.24)];

/// How many passes after opening the whole keyboard watches for a field that took the focus by itself.
const OPENING_PASSES: u8 = 4;

/// The text colour on every section's colour: one for all of them.
const SECTION_INK: Color32 = Color32::WHITE;

const KEY: PartKey = PartKey::new("key");
const PAD: PartKey = PartKey::new("pad");
const SECTION: PartKey = PartKey::new("section");
const MODIFIER: PartKey = PartKey::new("modifier");

/// A modifier the pane toggles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mod {
    Cmd,
    Ctrl,
    Alt,
    Shift,
}

impl Mod {
    fn get(self, m: Mods) -> bool {
        match self {
            Mod::Cmd => m.cmd,
            Mod::Ctrl => m.ctrl,
            Mod::Alt => m.alt,
            Mod::Shift => m.shift,
        }
    }

    fn flip(self, m: &mut Mods) {
        match self {
            Mod::Cmd => m.cmd = !m.cmd,
            Mod::Ctrl => m.ctrl = !m.ctrl,
            Mod::Alt => m.alt = !m.alt,
            Mod::Shift => m.shift = !m.shift,
        }
    }

    fn glyph(self) -> &'static str {
        match self {
            Mod::Cmd => "⌘",
            Mod::Ctrl => "⌃",
            Mod::Alt => "⌥",
            Mod::Shift => "⇧",
        }
    }

    /// The modifier's word in automation keys, the same on every platform.
    fn key_word(self) -> &'static str {
        match self {
            Mod::Cmd => "Cmd",
            Mod::Ctrl => "Ctrl",
            Mod::Alt => "Alt",
            Mod::Shift => "Shift",
        }
    }
}

/// A keycap: a key, a modifier, a key the dialog does not bind (Caps Lock, Win), or a gap.
#[derive(Clone, Copy)]
enum Cap {
    Key(Key),
    Mod(Mod),
    CapsLock,
    /// Win on Windows, Super on Linux; a Mac has none.
    System,
    /// A number pad key, apart from its twin in the main block.
    Pad(Key),
    /// A number pad key nothing can bind.
    Inert(&'static str),
    /// A section's name over the keys.
    Section(usize),
    Gap,
}

type CapRow = &'static [(Cap, f32)];

const fn k(key: Key) -> (Cap, f32) {
    (Cap::Key(key), 1.0)
}

const MAIN_ROWS: [CapRow; 4] = [
    &[
        k(Key::Backtick),
        k(Key::Num1),
        k(Key::Num2),
        k(Key::Num3),
        k(Key::Num4),
        k(Key::Num5),
        k(Key::Num6),
        k(Key::Num7),
        k(Key::Num8),
        k(Key::Num9),
        k(Key::Num0),
        k(Key::Minus),
        k(Key::Equals),
        (Cap::Key(Key::Backspace), 2.0),
    ],
    &[
        (Cap::Key(Key::Tab), 1.5),
        k(Key::Q),
        k(Key::W),
        k(Key::E),
        k(Key::R),
        k(Key::T),
        k(Key::Y),
        k(Key::U),
        k(Key::I),
        k(Key::O),
        k(Key::P),
        k(Key::OpenBracket),
        k(Key::CloseBracket),
        (Cap::Key(Key::Backslash), 1.5),
    ],
    &[
        (Cap::CapsLock, 1.75),
        k(Key::A),
        k(Key::S),
        k(Key::D),
        k(Key::F),
        k(Key::G),
        k(Key::H),
        k(Key::J),
        k(Key::K),
        k(Key::L),
        k(Key::Semicolon),
        k(Key::Quote),
        (Cap::Key(Key::Enter), 2.25),
    ],
    &[
        (Cap::Mod(Mod::Shift), 2.25),
        k(Key::Z),
        k(Key::X),
        k(Key::C),
        k(Key::V),
        k(Key::B),
        k(Key::N),
        k(Key::M),
        k(Key::Comma),
        k(Key::Period),
        k(Key::Slash),
        (Cap::Mod(Mod::Shift), 2.75),
    ],
];

const FUNCTION_ROW: CapRow = &[
    k(Key::Escape),
    (Cap::Gap, 1.0),
    k(Key::F1),
    k(Key::F2),
    k(Key::F3),
    k(Key::F4),
    (Cap::Gap, 0.5),
    k(Key::F5),
    k(Key::F6),
    k(Key::F7),
    k(Key::F8),
    (Cap::Gap, 0.5),
    k(Key::F9),
    k(Key::F10),
    k(Key::F11),
    k(Key::F12),
];

const MAC_BOTTOM: CapRow = &[
    (Cap::Mod(Mod::Ctrl), 1.5),
    (Cap::Mod(Mod::Alt), 1.25),
    (Cap::Mod(Mod::Cmd), 1.5),
    (Cap::Key(Key::Space), 6.5),
    (Cap::Mod(Mod::Cmd), 1.5),
    (Cap::Mod(Mod::Alt), 1.25),
    (Cap::Mod(Mod::Ctrl), 1.5),
];

/// Off macOS the Ctrl keys are the command modifier.
const PC_BOTTOM: CapRow = &[
    (Cap::Mod(Mod::Cmd), 1.5),
    (Cap::System, 1.25),
    (Cap::Mod(Mod::Alt), 1.5),
    (Cap::Key(Key::Space), 6.5),
    (Cap::Mod(Mod::Alt), 1.5),
    (Cap::System, 1.25),
    (Cap::Mod(Mod::Cmd), 1.5),
];

/// The navigation cluster: (row, column in units, key). Row 0 is the function row.
const NAV: &[(usize, f32, Key)] = &[
    (1, 0.0, Key::Insert),
    (1, 1.0, Key::Home),
    (1, 2.0, Key::PageUp),
    (2, 0.0, Key::Delete),
    (2, 1.0, Key::End),
    (2, 2.0, Key::PageDown),
    (4, 1.0, Key::Up),
    (5, 0.0, Key::Left),
    (5, 1.0, Key::Down),
    (5, 2.0, Key::Right),
];

/// A binding on a key and the scope it works in.
#[derive(Clone, Debug)]
pub(crate) struct KeyHolder {
    pub holder: Holder,
    pub scope: Scope,
}

/// Who holds a key with given modifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Free,
    App,
    Scoped,
    Both,
}

impl Class {
    fn of(holders: &[KeyHolder]) -> Class {
        match (holders.iter().any(|h| h.scope.is_app()), holders.iter().any(|h| !h.scope.is_app())) {
            (false, false) => Class::Free,
            (true, false) => Class::App,
            (false, true) => Class::Scoped,
            (true, true) => Class::Both,
        }
    }

    /// The theme tone a class is drawn in.
    const fn tone(self) -> Tone {
        match self {
            Class::Free => Tone::Neutral,
            Class::App => Tone::Accent,
            Class::Scoped => Tone::Warn,
            Class::Both => Tone::Bad,
        }
    }
}

type Index = HashMap<Chord, Vec<KeyHolder>>;

/// The pane's state between passes.
#[derive(Clone, Debug, Default)]
pub(crate) struct KeyboardState {
    /// Hidden with the header's Keyboard toggle.
    pub hidden: bool,
    /// The modifiers toggled on.
    pub mods: Mods,
    /// The key whose shortcuts are listed.
    pub key: Option<Key>,
    /// How tall the keys' part was drawn last: what stands beside it is as tall.
    height: Option<f32>,
    /// Where the sectioned keyboard was drawn last, for a recorder that must not end when it is pressed.
    rect: Option<Rect>,
    /// Passes since opening, up to [`OPENING_PASSES`]: until then a field focused by no press of the pointer gives the
    /// focus back, so keys pressed at once are picked, not typed.
    opening: u8,
    /// Number pad keys held now, each with the main-block key its press typed.
    pads: Vec<(Key, Key)>,
    /// Every binding by effective chord, rebuilt when the overrides change.
    index: Option<Arc<(Overrides, Index)>>,
}

impl KeyboardState {
    /// Whether the pointer is down on the sectioned keyboard.
    pub(crate) fn pressed(&self, ui: &Ui) -> bool {
        self.pressed_at(ui.input(|i| i.pointer.press_origin()))
    }

    pub(crate) fn pressed_at(&self, origin: Option<Pos2>) -> bool {
        self.rect.zip(origin).is_some_and(|(rect, at)| rect.contains(at))
    }

    fn index(&mut self, keymap: &Keymap) -> Arc<(Overrides, Index)> {
        if let Some(i) = self.index.as_ref().filter(|i| i.0 == *keymap.overrides()) {
            return i.clone();
        }
        let platform = keymap.platform();
        let mut map: Index = HashMap::new();
        for b in keymap.catalog() {
            // The pane shows what a press of a key does; a hold does not change that, so the switch needs no new key.
            // A click is no key of the pane.
            for binding in keymap.bindings(&b.command) {
                let Some(chord) = binding.trigger.chord().filter(|_| !binding.trigger.is_hold()) else { continue };
                let scope = binding.scope_or(&b.scope).clone();
                let holder = Holder { command: b.command.clone(), binding };
                map.entry(chord.effective(platform)).or_default().push(KeyHolder { holder, scope });
            }
        }
        let index = Arc::new((keymap.overrides().clone(), map));
        self.index = Some(index.clone());
        index
    }
}

/// One cap as the pane shows it this pass.
struct CapView {
    cap: Cap,
    at: Vec2,
    width: f32,
    height: f32,
    /// The points left clear around the cap, so two coloured keys never touch.
    gap: f32,
    /// The colours of the sections using the key with the chosen modifiers; empty without sections or when free.
    colours: Vec<Color32>,
    /// Lit: a modifier that is on, or a key held on the real keyboard.
    lit: bool,
    class: Class,
    /// A modifier cap that is on, or the selected key.
    marked: bool,
    legend: String,
    title: Option<String>,
    name: String,
    description: String,
}

/// What the pane reports.
#[non_exhaustive]
pub(crate) struct PaneOutput {
    pub response: Response,
    /// The key clicked this pass.
    pub key: Option<Key>,
    /// The modifier cap clicked this pass.
    pub toggled: Option<Mod>,
    /// The section name clicked this pass.
    pub section: Option<usize>,
}

impl Outcome for PaneOutput {
    type Value = NoValue;

    fn response(&self) -> &Response {
        &self.response
    }
}

/// The style of the pane.
#[derive(Clone, Debug, PartialEq, ComponentStyle)]
#[non_exhaustive]
pub(crate) struct PaneStyle {
    #[style(metrics)]
    metrics: Metrics,
    #[style(focus)]
    focus: FocusLook,
    #[style(text)]
    text: TextLook,
    /// The height of one line of the caps' text.
    line: f32,
    /// The step one key unit is: a control's height.
    step: f32,
    radius: CornerRadius,
    /// Cap fills by class, and the ink that reads on each: free, application, panel or context, both.
    fills: [StyleColor; 4],
    inks: [StyleColor; 4],
    /// The thin edge of every cap, so a cap whose fill is the dialog's own still reads as a key.
    edge: StyleColor,
    /// A modifier cap that is on.
    on_fill: StyleColor,
    on_ink: StyleColor,
}

/// The keycaps, one part each, over the layout table.
#[derive(craft_ui::contract::Component)]
#[component(sample = KeyCaps::sample)]
struct KeyCaps {
    #[common]
    common: craft_ui::contract::Common,
    caps: Vec<CapView>,
    /// The dialog's automation key, which the caps' keys sit under.
    keys: Option<std::sync::Arc<str>>,
    /// The layout's size in key units.
    units: Vec2,
    section: Option<usize>,
    /// How the caps write their commands' names ([`Options::cap_names`](super::Options::cap_names)).
    names: CapNames,
    key: Option<Key>,
    toggled: Option<Mod>,
}

impl KeyCaps {
    /// The keycaps of an empty layout, for the registry's style measurements.
    fn sample() -> Self {
        KeyCaps {
            common: craft_ui::contract::Common::new(),
            caps: Vec::new(),
            keys: None,
            units: vec2(UNITS_W, UNITS_H),
            section: None,
            names: CapNames::Elided,
            key: None,
            toggled: None,
        }
    }

    fn unit(&self, rect: Rect) -> f32 {
        (rect.width() / self.units.x).min(rect.height() / self.units.y)
    }

    fn cell(rect: Rect, unit: f32, view: &CapView) -> Rect {
        Rect::from_min_size(rect.min + view.at * unit, vec2(view.width, view.height) * unit).shrink(view.gap)
    }

    fn part(index: usize, view: &CapView) -> craft_behavior::PartRef {
        match view.cap {
            Cap::Key(_) => KEY.at(index as u64),
            Cap::Pad(_) => PAD.at(index as u64),
            Cap::Section(_) => SECTION.at(index as u64),
            _ => MODIFIER.at(index as u64),
        }
    }

    fn interactive(view: &CapView) -> bool {
        matches!(view.cap, Cap::Key(_) | Cap::Mod(_) | Cap::Pad(_) | Cap::Section(_))
    }
}

impl Component for KeyCaps {
    const ROLE: Role = Role::GROUP;
    const OVERLAYS: bool = false;
    const KEYS: craft_ui::runtime::focus::KeyUse = craft_ui::runtime::focus::KeyUse::of(Input::Pointer).with_moves();
    type Style = PaneStyle;
    type Output = PaneOutput;

    fn style(cx: &StyleCx<'_>, _: Self::StyleKey) -> PaneStyle {
        let classes = [Class::Free, Class::App, Class::Scoped, Class::Both];
        // The solid look of a tone: its fill and the ink that reads on it.
        let solid = |tone: Tone| {
            let look = cx.with_variant(Variant::look(Emphasis::Solid, tone)).variant_look();
            (look.fill.off.rest, look.text.off.rest)
        };
        PaneStyle {
            metrics: Metrics::new(),
            focus: cx.focus_look(),
            text: TextLook::new(TypeRole::Caption, craft_theme::Stateful::new(cx.ink(craft_ui::style::Ink::OnPanel))),
            line: cx.tokens.typography.get(TypeRole::Caption).line_height,
            step: cx.control().height,
            radius: cx.surface(craft_ui::style::SurfaceKind::Raised).radius,
            // A free key is a raised cap (the neutral tone's soft fill is the sunken surface, which a dialog may share); a
            // held key is the solid fill of its tone, so the classes read at a glance.
            fills: classes.map(|c| if c == Class::Free { StyleColor(cx.surface(SurfaceKind::Raised).fill) } else { solid(c.tone()).0 }),
            inks: classes.map(|c| if c == Class::Free { cx.ink(craft_ui::style::Ink::OnPanel) } else { solid(c.tone()).1 }),
            edge: cx.color(cx.tokens.color.line.border),
            on_fill: solid(Tone::Info).0,
            on_ink: solid(Tone::Info).1,
        }
    }

    fn measure(&mut self, cx: &MeasureCx<'_, Self>) -> Vec2 {
        // The caps keep their proportions: 18.5 units go across the pane and 6.25 down it, so the pane is as tall as
        // the width it is given makes the keys, and a wider pane draws bigger keys rather than the same keys one
        // control high. Measured at its least, the pane is 18.5 controls wide, so a key is one control; a pane given
        // less room than that takes the room it is given (down to the plot's least height), so its keys can come out
        // smaller than a control. A pane measured in a column that offers it no room still learns the height it shows
        // at, as `picture_size` has the column sweep again with the width the pane settles on.
        let step = cx.style.step;
        let units = self.units;
        // The whole keyboard may grow further: its keys carry names on 22 columns.
        let most = if units.x > UNITS_W { 3.0 } else { 2.0 };
        cx.picture_size(units.x * step, most * units.x * step, |width| width / units.x * units.y)
    }

    fn sense(&self) -> Sense {
        Sense::HOVER
    }

    fn parts(&mut self, rect: Rect, cx: &mut PartsCx<'_, Self>) {
        let unit = self.unit(rect);
        for (at, view) in self.caps.iter().enumerate().filter(|(_, view)| Self::interactive(view)) {
            let part = cx.part(Self::part(at, view), Self::cell(rect, unit, view)).sense(Sense::CLICK | Sense::FOCUS).focusable();
            if view.marked {
                part.selected();
            }
        }
        cx.roving(Roving::new(NavShape::Spatial));
    }

    fn update(&mut self, cx: &mut Cx<'_, Self>) {
        for (at, view) in self.caps.iter().enumerate().filter(|(_, view)| Self::interactive(view)) {
            if cx.part_activated(Self::part(at, view)).is_some() {
                match view.cap {
                    Cap::Key(key) | Cap::Pad(key) => self.key = Some(key),
                    Cap::Mod(m) => self.toggled = Some(m),
                    Cap::Section(section) => self.section = Some(section),
                    _ => {}
                }
            }
        }
    }

    fn access(&self, access: &mut Access, _cx: &Cx<'_, Self>) {
        let mut mods_seen: Vec<Mod> = Vec::new();
        for (at, view) in self.caps.iter().enumerate().filter(|(_, view)| Self::interactive(view)) {
            // `<dialog>.key.<Key>` and `<dialog>.mod.<Mod>`; a modifier's second cap, on the right, adds `.right`.
            let tail = match view.cap {
                Cap::Key(key) => Some(format!("key.{}", key.name())),
                Cap::Mod(m) => {
                    let right = mods_seen.contains(&m);
                    mods_seen.push(m);
                    Some(format!("mod.{}{}", m.key_word(), if right { ".right" } else { "" }))
                }
                Cap::Pad(key) => Some(format!("numpad.{}", key.name())),
                Cap::Section(section) => Some(format!("section.{section}")),
                _ => None,
            };
            let node = access.node(Self::part(at, view), Role::BUTTON);
            node.name = Name::Text(view.name.clone());
            node.description = Some(view.description.clone());
            if let (Some(dialog), Some(tail)) = (&self.keys, tail) {
                node.full_key(craft_ui::runtime::access::part_key(dialog, &tail));
            }
        }
    }

    fn paint(&mut self, ui: &mut PaintUi<'_>, cx: &Cx<'_, Self>) {
        let unit = self.unit(cx.rect);
        let style = cx.style;
        let draw = ui.draw();
        for (at, view) in self.caps.iter().enumerate() {
            if let Cap::Section(_) = view.cap {
                // A section's name fills its strip, on two lines when it needs them.
                let cell = Self::cell(cx.rect, unit, view);
                let shape = PaintShape::Rect(cell, style.radius);
                let ink = StyleColor(Color32::WHITE);
                draw.fill(&shape, StyleColor(view.colours.first().copied().unwrap_or_default()));
                if view.marked || cx.part(Self::part(at, view)).hovered {
                    draw.stroke(&shape, if view.marked { StrokeWidth::Thick } else { StrokeWidth::Medium }, ink);
                }
                let inner = cell.shrink2(vec2(4.0, 1.0));
                let lines = if inner.height() >= 2.0 * style.line { 2 } else { 1 };
                let words = StyleColor(SECTION_INK);
                draw.text(inner, &TextRun::new(view.legend.as_str()).role(style.text.role).color(words).wrap(Wrap::Clamp(lines)));
                continue;
            }
            if matches!(view.cap, Cap::Gap) {
                continue;
            }
            let cell = Self::cell(cx.rect, unit, view);
            let (fill, ink) = if view.lit || (view.marked && matches!(view.cap, Cap::Mod(_))) {
                (style.on_fill, style.on_ink)
            } else if let Some(&last) = view.colours.last() {
                (StyleColor(last), StyleColor(Color32::WHITE))
            } else {
                (style.fills[view.class as usize], style.inks[view.class as usize])
            };
            let shape = PaintShape::Rect(cell, style.radius);
            draw.fill(&shape, fill);
            if view.colours.len() > 1 && !view.lit {
                // Over the last colour, each other slice reaches a little under the next, so no background shows
                // between two colours.
                let cuts = slice_cuts(view.colours.len(), cell.size() * 0.5);
                for (i, (&colour, pair)) in view.colours.iter().zip(cuts.windows(2)).take(view.colours.len() - 1).enumerate() {
                    let under = if i + 2 < view.colours.len() { 0.12 } else { 0.0 };
                    draw.fill(&PaintShape::Polygon(slice(cell, f32::from(style.radius.nw), pair[0], pair[1] + under)), StyleColor(colour));
                }
            } else if view.colours.is_empty() {
                draw.stroke(&shape, StrokeWidth::Thin, style.edge);
            }
            if Self::interactive(view) && cx.part(Self::part(at, view)).hovered {
                draw.stroke(&shape, StrokeWidth::Medium, ink);
            }
            if view.marked && !matches!(view.cap, Cap::Mod(_)) {
                draw.stroke(&shape, StrokeWidth::Thick, ink);
            }
            // The names stand off the cap's edges, so a long one is cut before it touches the next key.
            let pad = (unit * 0.1).clamp(2.0, 4.0);
            let inner = cell.shrink2(vec2(pad, pad * 0.5));
            // A section colour picks its own text colour; outlines stay as they were.
            let ink = if view.lit || view.colours.is_empty() { ink } else { StyleColor(SECTION_INK) };
            match self.names {
                CapNames::Elided => {
                    let (top, bottom) = inner.split_top_bottom_at_fraction(0.5);
                    if let Some(title) = &view.title {
                        draw.text(top, &TextRun::new(title.as_str()).role(style.text.role).color(ink).wrap(Wrap::Elide));
                    }
                    draw.text(bottom, &TextRun::new(view.legend.as_str()).role(style.text.role).color(ink).wrap(Wrap::Elide));
                }
                // The legend keeps the cap's last line; the command's name wraps over the lines above it, up to three,
                // and only a name longer than that ends in an ellipsis. A cap with no line to spare above its legend
                // shows the legend alone; its name stays in the key's accessible name.
                CapNames::Wrapped => {
                    let (top, bottom) = inner.split_top_bottom_at_y((inner.bottom() - style.line).max(inner.top()));
                    if let Some(title) = view.title.as_ref().filter(|_| top.height() >= style.line) {
                        let lines = (2..=3_u8).rev().find(|&n| top.height() >= f32::from(n) * style.line).unwrap_or(1);
                        draw.text(top, &TextRun::new(title.as_str()).role(style.text.role).color(ink).wrap(Wrap::Clamp(lines)));
                    }
                    draw.text(bottom, &TextRun::new(view.legend.as_str()).role(style.text.role).color(ink).wrap(Wrap::Elide));
                }
            }
        }
    }

    fn finish(self, cx: Cx<'_, Self>) -> PaneOutput {
        PaneOutput { response: cx.response.clone(), key: self.key, toggled: self.toggled, section: self.section }
    }
}

/// Where the slices of a key of half size `half` start and end, in radians clockwise from twelve o'clock: one more
/// entry than there are slices. Three, five, seven and nine start at the middle of the top edge; two and four run
/// corner to corner; the other even counts start at the top right corner.
fn slice_cuts(count: usize, half: Vec2) -> Vec<f32> {
    use std::f32::consts::{PI, TAU};
    let corner = half.x.atan2(half.y);
    let mut cuts = match count {
        2 => vec![corner, corner + PI],
        4 => vec![corner, PI - corner, PI + corner, TAU - corner],
        _ => {
            let start = if count.is_multiple_of(2) { corner } else { 0.0 };
            (0..count).map(|i| start + i as f32 * TAU / count as f32).collect()
        }
    };
    if let Some(&first) = cuts.first() {
        cuts.push(first + TAU);
    }
    cuts
}

/// The angle of `point` from a centre, clockwise from twelve o'clock, in `[from, from + 2π)`.
fn angle_from(point: Vec2, from: f32) -> f32 {
    from + (point.x.atan2(-point.y) - from).rem_euclid(std::f32::consts::TAU)
}

/// The part of the rounded rect `cell` between the angles `from` and `to`, as a polygon from its centre.
fn slice(cell: Rect, radius: f32, from: f32, to: f32) -> Vec<Pos2> {
    let half = cell.size() * 0.5;
    let inner = half - vec2(radius, radius);
    // Where the ray at `angle` leaves the rounded rect, from the centre.
    let edge = |angle: f32| {
        let dir = vec2(angle.sin(), -angle.cos());
        let straight = (half.x / dir.x.abs()).min(half.y / dir.y.abs());
        let hit = dir * straight;
        if hit.x.abs() <= inner.x || hit.y.abs() <= inner.y {
            return hit;
        }
        let corner = vec2(inner.x * dir.x.signum(), inner.y * dir.y.signum());
        let along = dir.dot(corner);
        dir * (along + (along * along - corner.length_sq() + radius * radius).max(0.0).sqrt())
    };
    // The rounded corners, sampled; the straight edges need no points of their own.
    let mut arc: Vec<(f32, Vec2)> = Vec::new();
    for (sx, sy) in [(1.0, -1.0), (1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0)] {
        for step in 0..=4 {
            let turn = step as f32 * std::f32::consts::FRAC_PI_8;
            let point = vec2(sx * (inner.x + radius * turn.cos()), sy * (inner.y + radius * turn.sin()));
            let angle = angle_from(point, from);
            if angle > from && angle < to {
                arc.push((angle, point));
            }
        }
    }
    arc.sort_by(|a, b| a.0.total_cmp(&b.0));
    let centre = cell.center();
    let mut out = vec![centre, centre + edge(from)];
    out.extend(arc.into_iter().map(|(_, point)| centre + point));
    out.push(centre + edge(to));
    out
}

fn mods_shown(platform: Platform) -> &'static [Mod] {
    if platform.is_mac() { &[Mod::Cmd, Mod::Ctrl, Mod::Alt, Mod::Shift] } else { &[Mod::Cmd, Mod::Alt, Mod::Shift] }
}

/// A modifier cap's word, without the glyph (which goes above it on macOS).
fn mod_word(say: &Say, m: Mod, mac: bool) -> String {
    let w = say.words();
    match (m, mac) {
        (Mod::Cmd, true) => w.command.as_str(),
        (Mod::Ctrl, true) => w.control.as_str(),
        (Mod::Alt, true) => w.option.as_str(),
        (Mod::Cmd | Mod::Ctrl, false) => w.ctrl.as_str(),
        (Mod::Alt, false) => w.alt.as_str(),
        (Mod::Shift, _) => w.shift.as_str(),
    }
    .to_owned()
}

/// A modifier's name, with its glyph on macOS.
fn mod_name(say: &Say, m: Mod, mac: bool) -> String {
    let word = mod_word(say, m, mac);
    if mac { format!("{} {word}", m.glyph()) } else { word }
}

/// The English legend printed on a key: Apple's words on macOS, PC words elsewhere. A key with a word in the
/// scope's language shows that word.
fn cap_legend(say: &Say, key: Key, platform: Platform) -> String {
    let mac = platform.is_mac();
    let printed = match (key, mac) {
        (Key::Escape, true) => "esc",
        (Key::Escape, false) => "Esc",
        (Key::Backspace, true) => "delete",
        (Key::Delete, true) => "fwd del",
        (Key::Insert, true) => "ins",
        (Key::Enter, true) => "return",
        (Key::Tab, true) => "tab",
        (Key::PageUp, true) => "page up",
        (Key::PageDown, true) => "page down",
        (Key::Home, true) => "home",
        (Key::End, true) => "end",
        (Key::Insert, false) => "Ins",
        (Key::PageUp, false) => "PgUp",
        (Key::PageDown, false) => "PgDn",
        (Key::Delete, false) => "Del",
        (Key::Space, true) => "",
        (k, _) => {
            return say.trigger(
                &Trigger::single(Chord::plain(k)),
                if matches!(k, Key::Up | Key::Down | Key::Left | Key::Right) { Platform::Mac } else { platform },
            );
        }
    };
    printed.to_owned()
}

/// What a number pad cap prints: the character it types, or the Enter key's word.
fn pad_legend(say: &Say, key: Key, platform: Platform) -> String {
    let printed = match key {
        Key::NumpadEnter => return cap_legend(say, Key::Enter, platform),
        Key::NumpadAdd => "+",
        Key::NumpadSubtract => "-",
        Key::NumpadMultiply => "*",
        Key::NumpadDivide => "/",
        Key::NumpadDecimal => ".",
        Key::NumpadEqual => "=",
        other => other.name().trim_start_matches("Numpad"),
    };
    printed.to_owned()
}

/// The holder's label, with its scope when that is not Application.
fn holder_text(say: &Say, keymap: &Keymap, h: &KeyHolder) -> String {
    let label = say.label_of(keymap, &h.holder.command);
    if h.scope.is_app() {
        label
    } else {
        say.words().label_scope.fill(&[("label", label.as_str()), ("scope", say.scope_name(keymap.scopes(), &h.scope).as_str())])
    }
}

/// Every cap of the whole keyboard under the section names, as (cap, place, width, height).
fn whole_layout(sections: usize, mac: bool) -> Vec<(Cap, Vec2, f32, f32)> {
    let mut placed = Vec::new();
    let width = WHOLE_W / sections.max(1) as f32;
    for i in 0..sections {
        placed.push((Cap::Section(i), vec2(i as f32 * width, 0.0), width - 0.1, SECTION_H));
    }
    let upper = [Key::F13, Key::F14, Key::F15, Key::F16, Key::F17, Key::F18, Key::F19, Key::F20, Key::F21, Key::F22, Key::F23, Key::F24];
    for (i, key) in upper.into_iter().enumerate() {
        // Over F1 to F12: after Escape and its gap, in fours.
        placed.push((Cap::Key(key), vec2(2.0 + i as f32 + (i / 4) as f32 * 0.5, UPPER_AT), 1.0, 1.0));
    }
    let bottom = if mac { MAC_BOTTOM } else { PC_BOTTOM };
    let main_at = FUNCTION_AT + 1.0 + ROW_GAP;
    let rows = std::iter::once(FUNCTION_ROW).chain(MAIN_ROWS.iter().copied()).chain(std::iter::once(bottom));
    for (r, row) in rows.enumerate() {
        let y = if r == 0 { FUNCTION_AT } else { main_at + (r - 1) as f32 };
        let mut x = 0.0;
        for &(cap, w) in row {
            placed.push((cap, vec2(x, y), w, 1.0));
            x += w;
        }
    }
    for &(r, col, key) in NAV {
        let y = if r == 0 { FUNCTION_AT } else { main_at + (r - 1) as f32 };
        placed.push((Cap::Key(key), vec2(NAV_AT + col, y), 1.0, 1.0));
    }
    let pad = |key| Cap::Pad(key);
    let first: [[Cap; 4]; 3] = [
        [Cap::Inert("clear"), pad(Key::NumpadEqual), pad(Key::NumpadDivide), pad(Key::NumpadMultiply)],
        [pad(Key::Numpad7), pad(Key::Numpad8), pad(Key::Numpad9), pad(Key::NumpadSubtract)],
        [pad(Key::Numpad4), pad(Key::Numpad5), pad(Key::Numpad6), pad(Key::NumpadAdd)],
    ];
    for (r, row) in first.into_iter().enumerate() {
        for (c, cap) in row.into_iter().enumerate() {
            placed.push((cap, vec2(PAD_AT + c as f32, main_at + r as f32), 1.0, 1.0));
        }
    }
    for (c, key) in [Key::Numpad1, Key::Numpad2, Key::Numpad3].into_iter().enumerate() {
        placed.push((pad(key), vec2(PAD_AT + c as f32, main_at + 3.0), 1.0, 1.0));
    }
    placed.push((pad(Key::NumpadEnter), vec2(PAD_AT + 3.0, main_at + 3.0), 1.0, 2.0));
    placed.push((pad(Key::Numpad0), vec2(PAD_AT, main_at + 4.0), 2.0, 1.0));
    placed.push((pad(Key::NumpadDecimal), vec2(PAD_AT + 2.0, main_at + 4.0), 1.0, 1.0));
    placed
}

/// Every cap of the layout with its colour, legend and name for `mods`. `down` are the keys held on the real keyboard.
fn cap_views(env: &Env<'_>, state: &KeyboardState, index: &Index, mods: Mods, down: &[Key], shown: Option<usize>, dark: bool) -> Vec<CapView> {
    let say = env.text;
    let platform = env.keymap.platform();
    let mac = platform.is_mac();
    let words = say.words();
    let bottom = if mac { MAC_BOTTOM } else { PC_BOTTOM };
    let sections = env.options.key_sections.as_ref();
    let mut placed: Vec<(Cap, Vec2, f32, f32)> = Vec::new();
    let rows = std::iter::once(FUNCTION_ROW).chain(MAIN_ROWS.iter().copied()).chain(std::iter::once(bottom));
    for (r, row) in rows.enumerate() {
        let y = r as f32 + if r > 0 { ROW_GAP } else { 0.0 };
        let mut x = 0.0;
        for &(cap, w) in row {
            placed.push((cap, vec2(x, y), w, 1.0));
            x += w;
        }
    }
    for &(r, col, key) in NAV {
        placed.push((Cap::Key(key), vec2(NAV_AT + col, r as f32 + ROW_GAP), 1.0, 1.0));
    }
    if let Some(sections) = sections {
        placed = whole_layout(sections.list.len(), mac);
    }
    placed
        .into_iter()
        .map(|(cap, at, width, height)| {
            let mut view = CapView {
                cap,
                at,
                width,
                height,
                gap: if sections.is_some() { 1.5 } else { 0.0 },
                colours: Vec::new(),
                lit: false,
                class: Class::Free,
                marked: false,
                legend: String::new(),
                title: None,
                name: String::new(),
                description: String::new(),
            };
            match cap {
                Cap::Key(key) | Cap::Pad(key) => {
                    let holders = index.get(&Chord { mods, key }.effective(platform)).map_or(&[][..], Vec::as_slice);
                    view.class = Class::of(holders);
                    let first = holders.iter().find(|h| h.scope.is_app()).or(holders.first());
                    view.title = first.map(|h| say.label_of(env.keymap, &h.holder.command));
                    view.legend = match cap {
                        Cap::Pad(key) => pad_legend(say, key, platform),
                        _ => cap_legend(say, key, platform),
                    };
                    let spoken =
                        if mods.is_none() { say.key_word(key, platform) } else { say.trigger(&Trigger::single(Chord { mods, key }), platform) };
                    let mut names: Vec<String> = Vec::new();
                    for h in holders {
                        let t = holder_text(say, env.keymap, h);
                        if !names.contains(&t) {
                            names.push(t);
                        }
                    }
                    view.name = if names.is_empty() {
                        spoken
                    } else {
                        words.chord_label.fill(&[("chord", spoken.as_str()), ("label", names.join(", ").as_str())])
                    };
                    view.description = match view.class {
                        Class::Free => words.not_assigned.as_str(),
                        Class::App => words.application.as_str(),
                        Class::Scoped => words.panel_or_context.as_str(),
                        Class::Both => words.both.as_str(),
                    }
                    .to_owned();
                    view.marked = state.key == Some(key);
                    if let Some(sections) = sections {
                        // With nothing held the key shows everything on it, behind any modifiers.
                        let on_key: Vec<&KeyHolder> = if mods.is_none() {
                            index.iter().filter(|(chord, _)| chord.key == key).flat_map(|(_, held)| held).collect()
                        } else {
                            holders.iter().collect()
                        };
                        let mut used: Vec<usize> =
                            on_key.iter().filter_map(|h| env.keymap.bindable(&h.holder.command)).map(|b| (sections.of)(b)).collect();
                        used.sort_unstable();
                        used.dedup();
                        view.colours = used.iter().filter_map(|&i| sections.colour(i, dark)).collect();
                        // Held keys light up; the class colours are the plain pane's.
                        view.lit = down.contains(&key);
                        view.class = Class::Free;
                    }
                }
                Cap::Inert(legend) => view.legend = legend.to_owned(),
                Cap::Section(i) => {
                    if let Some(((name, _), colour)) = sections.and_then(|s| s.list.get(i).zip(s.colour(i, dark))) {
                        let count = env
                            .keymap
                            .catalog()
                            .iter()
                            .filter(|b| env.options.visible.is_none_or(|f| f(b)))
                            .filter(|b| sections.is_some_and(|s| (s.of)(b) == i))
                            .count();
                        view.legend = format!("{name} {count}");
                        view.name = name.clone();
                        view.colours = vec![colour];
                        view.marked = shown == Some(i);
                    }
                }
                Cap::Mod(m) => {
                    view.legend = mod_word(say, m, mac);
                    view.title = mac.then(|| m.glyph().to_owned());
                    view.marked = m.get(mods);
                    view.name = mod_name(say, m, mac);
                }
                Cap::CapsLock => view.legend = words.caps_lock.as_str().to_owned(),
                Cap::System => {
                    view.legend = if platform == Platform::Windows { words.win.as_str().to_owned() } else { words.super_key.as_str().to_owned() }
                }
                Cap::Gap => {}
            }
            view
        })
        .collect()
}

/// The held keys' names as the pane writes them.
pub(super) fn shift_name(say: &Say, platform: Platform) -> String {
    mod_name(say, Mod::Shift, platform.is_mac())
}

pub(super) fn alt_name(say: &Say, platform: Platform) -> String {
    mod_name(say, Mod::Alt, platform.is_mac())
}

pub(super) fn cmd_name(say: &Say, platform: Platform) -> String {
    mod_name(say, Mod::Cmd, platform.is_mac())
}

/// Shows the pane: the modifier toggles, the keys, the clicked key's shortcuts and Assign to Selected.
pub(crate) fn show(ui: &mut Ui, _cx: &mut BodyCx<'_>, env: &mut Env<'_>, state: &mut DialogState) {
    let say = env.text;
    let platform = env.keymap.platform();
    let mac = platform.is_mac();
    let words = say.words();
    let mut toggled = None;
    let mut picked_key = None;
    let mut go = None;
    let mut assign = false;
    let index = state.keyboard.index(env.keymap);
    let sectioned = env.options.key_sections.is_some();
    // The whole keyboard also shows what is held on the real one, and picks a key pressed there.
    let (mut mods, mut down, mut pressed) = (state.keyboard.mods, Vec::new(), None);
    if sectioned {
        let (held, keys) = ui.input(|i| (Mods::from_egui(&i.modifiers, platform), i.keys_down.iter().copied().collect::<Vec<_>>()));
        mods = Mods { cmd: mods.cmd || held.cmd, ctrl: mods.ctrl || held.ctrl, alt: mods.alt || held.alt, shift: mods.shift || held.shift };
        down = keys.into_iter().filter_map(Key::from_egui).collect();
        // egui lists a held pad key as the key it types; light the pad's own cap instead.
        ui.input(|i| {
            for event in &i.events {
                let egui::Event::Key { key, physical_key: Some(physical), pressed, .. } = event else { continue };
                let Some(pad) = Key::from_egui(*physical).filter(|k| k.is_numpad()) else { continue };
                state.keyboard.pads.retain(|(held, _)| *held != pad);
                if let Some(typed) = Key::from_egui(*key).filter(|_| *pressed) {
                    state.keyboard.pads.push((pad, typed));
                }
            }
        });
        for &(pad, typed) in &state.keyboard.pads {
            down.retain(|key| *key != typed);
            down.push(pad);
        }
        if state.keyboard.opening < OPENING_PASSES && !ui.is_sizing_pass() {
            // A field focused by the person's own press stays focused.
            let pointer = ui.input(|i| i.pointer.any_pressed() || i.pointer.any_down() || i.pointer.any_released());
            let focused = !pointer && ui.ctx().text_edit_focused();
            if focused {
                ui.ctx().memory_mut(|memory| {
                    if let Some(id) = memory.focused() {
                        memory.surrender_focus(id);
                    }
                });
            }
            state.keyboard.opening = if pointer || focused { OPENING_PASSES } else { state.keyboard.opening + 1 };
        }
        // A recorder takes its own keys. A text field keeps its typing and its editing shortcuts; other keys pressed
        // with ⌘ or ⌃ are still picked there.
        if state.recording.is_none() {
            let typing = ui.ctx().text_edit_focused();
            ui.input_mut(|i| {
                i.events.retain(|event| {
                    let egui::Event::Key { key, physical_key, pressed: true, repeat: false, .. } = event else { return true };
                    let pad = physical_key.and_then(Key::from_egui).filter(|k| k.is_numpad());
                    let Some(key) = pad.or_else(|| Key::from_egui(*key)) else { return true };
                    let editing = matches!(key, Key::A | Key::C | Key::V | Key::X | Key::Z);
                    if matches!(key, Key::Escape | Key::Tab | Key::Enter) || (typing && (editing || !(mods.cmd || mods.ctrl))) {
                        return true;
                    }
                    pressed = Some(key);
                    false
                });
            });
        }
    }
    let mut section_clicked = None;
    // Over the commands, the legend reads under the keys it explains; under them, it heads the pane.
    let legend_below = env.options.keyboard_place == KeyboardPlace::Above;
    // The legend: each word on the solid fill its keys take.
    let legend = |ui: &mut Ui| {
        for (tone, word) in
            [(Tone::Accent, &words.application), (Tone::Warn, &words.panel_or_context), (Tone::Bad, &words.both), (Tone::Info, &words.modifier_on)]
        {
            Badge::new(word.clone()).variant(Variant::look(Emphasis::Solid, tone)).id_salt(("shortcuts.legend", word.as_str())).show(ui);
        }
    };
    let mut pane = |ui: &mut Ui| {
        if !sectioned {
            Row::new().show(ui, |ui, _| {
                let layout = if mac { &words.keyboard_us_macos } else { &words.keyboard_us };
                Text::new(layout.clone()).show(ui);
                for &m in mods_shown(platform) {
                    let mut on = m.get(mods);
                    // (`<dialog>.mod.<Mod>` is the modifier's key on the drawn keyboard)
                    let toggle = ToggleButton::new(mod_name(say, m, mac), Bind::bound(&mut on)).id_salt(("shortcuts.mod", m.glyph()));
                    env.keyed(toggle, &format!("mods.{}", m.key_word())).show(ui);
                    if on != m.get(mods) {
                        toggled = Some(m);
                    }
                }
                if !legend_below {
                    legend(ui);
                }
            });
        }
        // The keys take most of the width; the clicked key's shortcuts the rest, under the keys' own height.
        let mouse = sectioned && env.options.mouse.is_some();
        if mouse {
            part(ui, true, false, |ui, _| super::mouse::tool_row(ui, env, state));
        }
        let columns = if mouse {
            &MOUSE_COLUMNS
        } else if sectioned {
            &WHOLE_COLUMNS
        } else {
            &COLUMNS
        };
        let grid = Grid::new(columns).fill_width();
        let grid = if sectioned { grid.gap(Gap::Section) } else { grid };
        // a mouse side taller than the keys scrolls beside them
        let grid = match state.keyboard.height {
            Some(height) if mouse => grid.room_height(height),
            _ => grid,
        };
        grid.show(ui, |ui, _| {
            let height = part(ui, sectioned, false, |ui, _| {
                let caps = KeyCaps {
                    common: craft_ui::contract::Common::new(),
                    caps: cap_views(
                        env,
                        &state.keyboard,
                        &index.1,
                        mods,
                        &down,
                        state.section,
                        craft_ui::runtime::env::Env::of(ui).view().mode() == craft_theme::Mode::Dark,
                    ),
                    keys: env.key.clone(),
                    units: if sectioned { vec2(WHOLE_W, WHOLE_H) } else { vec2(UNITS_W, UNITS_H) },
                    names: env.options.cap_names,
                    key: None,
                    toggled: None,
                    section: None,
                };
                let pane = caps.id_salt("shortcuts.keyboardCaps").sizing(Sizing::FillWidth).show(ui);
                if sectioned {
                    state.keyboard.rect = Some(pane.response.rect);
                }
                picked_key = pane.key;
                section_clicked = pane.section;
                toggled = toggled.or(pane.toggled);
            })
            .height();
            state.keyboard.height = Some(height);
            part(ui, sectioned, false, |ui, _| {
                if !mouse {
                    return key_list(ui, env, state, &index.1, mods, &mut go, &mut assign);
                }
                // as tall as the keys beside it; the rest scrolls
                Stack::new().fill_width().scroll(Scroll::vertical()).show(ui, |ui, _| {
                    key_list(ui, env, state, &index.1, mods, &mut go, &mut assign);
                    super::mouse::panel(ui, env, state, mods);
                });
            });
        });
        if legend_below && !sectioned {
            Row::new().show(ui, |ui, _| legend(ui));
        }
    };
    // The sectioned keyboard's parts stand in the page's own column. A stack around them keeps the height a first
    // measuring pass gave it, which leaves the list under it no room at some window sizes.
    if sectioned {
        pane(ui);
    } else {
        Stack::new().fill_width().show(ui, |ui, _| pane(ui));
    }
    if let Some(m) = toggled {
        m.flip(&mut state.keyboard.mods);
    }
    if let Some(section) = section_clicked {
        state.section = (state.section != Some(section)).then_some(section);
    }
    if let Some(key) = picked_key.or(pressed) {
        let chord = Chord { mods, key };
        if sectioned && state.recording.is_some() {
            let now = ui.input(|i| i.time);
            state.feed(env, &[chord], now);
        } else {
            state.keyboard.key = Some(key);
            let holder = index.1.get(&chord.effective(platform)).and_then(|held| held.iter().find(|h| h.scope.is_app()).or(held.first()));
            if sectioned && let Some(holder) = holder {
                state.go_to(env, &holder.holder.command);
            }
        }
    }
    if let Some(c) = go {
        state.go_to(env, &c);
    }
    if assign && let (Some(command), Some(key)) = (state.selected.clone(), state.keyboard.key) {
        let trigger = Trigger::single(Chord { mods, key });
        let binding = match &state.context {
            Some(scope) => Binding::in_scope(trigger, scope.clone()),
            None => Binding::new(trigger),
        };
        state.stop_recording();
        state.commit(env, &command, None, binding);
    }
}

/// The clicked key's shortcuts with any modifiers, and Assign to Selected.
fn key_list(ui: &mut Ui, env: &Env<'_>, state: &DialogState, index: &Index, mods: Mods, go: &mut Option<CommandRef>, assign: &mut bool) {
    let say = env.text;
    let words = say.words();
    let platform = env.keymap.platform();
    let Some(key) = state.keyboard.key else {
        Text::new(words.click_a_key_to_see_its.clone()).shade(craft_ui::display::Shade::Muted).sizing(Sizing::FillWidth).show(ui);
        return;
    };
    let title = Text::new(words.key_key.fill(&[("key", say.key_word(key, platform).as_str())]));
    // beside the mouse's table, the key's shortcuts are one too
    let tabled = env.options.mouse.is_some();
    if tabled {
        title.role(craft_ui::style::TypeRole::Heading).id_salt("shortcuts.keyTitle").show(ui)
    } else {
        title.show(ui)
    };
    if env.options.editable {
        let chord = say.trigger(&Trigger::single(Chord { mods, key }), platform);
        let selected = state.selected.clone().filter(|c| env.keymap.bindable(c).is_some());
        let tip = match &selected {
            Some(c) => super::words::around_chord(
                say.rtl(),
                &words.assign_chord_to_label.fill(&[("chord", chord.as_str()), ("label", say.label_of(env.keymap, c).as_str())]),
                &chord,
            ),
            None => words.select_a_command_first.as_str().to_owned(),
        };
        let button = Button::new(words.assign_to_selected.clone()).id_salt("shortcuts.assignKey").enabled(selected.is_some()).tooltip(tip);
        if clicked(&env.keyed(button, "assignKey").show(ui)) {
            *assign = true;
        }
    }
    let mut entries: Vec<(Chord, &KeyHolder)> =
        index.iter().filter(|(c, _)| c.key == key).flat_map(|(c, hs)| hs.iter().map(move |h| (*c, h))).collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.holder.command.id.cmp(&b.1.holder.command.id)));
    if entries.is_empty() {
        Text::new(words.nothing_uses_this_key.clone()).shade(craft_ui::display::Shade::Muted).show(ui);
        return;
    }
    let current = Chord { mods, key }.effective(platform);
    for (at, (chord, holder)) in entries.iter().enumerate() {
        let text = say.trigger(&holder.holder.binding.trigger, platform);
        let shade = if *chord == current { craft_ui::display::Shade::Normal } else { craft_ui::display::Shade::Muted };
        let keys = |ui: &mut Ui| {
            Text::new(text.clone()).shade(shade).id_salt(("shortcuts.keyChord", at)).show(ui);
        };
        let mut command = |ui: &mut Ui| {
            let link = craft_ui::buttons::Link::new(holder_text(say, env.keymap, holder)).id_salt(("shortcuts.keyHolder", at));
            if clicked(&env.keyed(link, &format!("keyHolder.{at}")).show(ui)) {
                *go = Some(holder.holder.command.clone());
            }
        };
        if tabled {
            super::mouse::line(ui, at % 2 == 1, &super::mouse::CHORD_COLUMNS, keys, command);
        } else {
            Row::new().show(ui, |ui, _| {
                keys(ui);
                command(ui);
            });
        }
    }
}
