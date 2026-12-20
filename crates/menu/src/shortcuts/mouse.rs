//! The mouse side of the dialog ([`Options::mouse`](super::Options::mouse)): the tools with their keys over the keyboard,
//! what each of the chosen tool's gestures does with the keys held now, another job for a held key, and the side buttons.
//! The app says what the gestures are; the dialog keeps the jobs picked and hands them back with OK.

use std::collections::BTreeMap;

use craft_behavior::{ColumnWidth, IconId};
use craft_keymap::{CommandRef, Mods};
use craft_ui::buttons::{Button, ToggleButton};
use craft_ui::contract::{Bind, Props, Show as _, ShowContainer as _, Sizing, clicked};
use craft_ui::display::{Shade, Text};
use craft_ui::layout_components::{Grid, Row, Stack};
use craft_ui::primitives::IconSpec;
use craft_ui::runtime::access::part_key;
use craft_ui::runtime::env::Env as UiEnv;
use craft_ui::style::{Ink, StyleCx, TypeRole};
use egui::{CornerRadius, Stroke, StrokeKind, Ui, pos2, vec2};

use super::state::{DialogState, Env};

/// A tool shown over the keys: the command that picks it, and its icon.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct MouseTool {
    /// The command that picks the tool.
    pub command: String,
    /// The tool's icon.
    pub icon: IconId,
}

impl MouseTool {
    /// The tool `command` picks, drawn with `icon`.
    pub fn new(command: impl Into<String>, icon: IconId) -> Self {
        MouseTool { command: command.into(), icon }
    }
}

/// Something the mouse does: a click or a drag somewhere. Every text is already translated.
#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct MouseGesture {
    /// Names the gesture, and its settings unless [`setting`](Self::setting) names others: the job of Shift is the value
    /// `"{id}.shift"`, then `.alt` and `.cmd`.
    pub id: String,
    /// The settings read where they are another gesture's; empty: its own.
    pub setting: String,
    /// Whether the jobs are only told here and picked on the gesture they belong to.
    pub read_only: bool,
    /// What the user does, as "Drag a clip's end".
    pub name: String,
    /// The commands of the tools it belongs to; empty: every tool.
    pub tools: Vec<String>,
    /// What it does with no key held.
    pub plain: String,
    /// The jobs a held key can be given, each a setting value and its name; empty: the keys are fixed.
    pub jobs: Vec<(String, String)>,
    /// What Shift, Alt and Cmd do where they are fixed.
    pub held: [Option<String>; 3],
    /// What held keys do together where it is not the two jobs side by side: which of Shift, Alt, Cmd, and the job.
    pub combos: Vec<([bool; 3], String)>,
}

impl MouseGesture {
    /// The gesture whose settings `id` names, shown as `name`, doing `plain` with no key held.
    pub fn new(id: impl Into<String>, name: impl Into<String>, plain: impl Into<String>) -> Self {
        MouseGesture { id: id.into(), name: name.into(), plain: plain.into(), ..MouseGesture::default() }
    }

    /// The tools it belongs to, by their commands.
    #[must_use]
    pub fn tools<T: Into<String>>(mut self, tools: impl IntoIterator<Item = T>) -> Self {
        self.tools = tools.into_iter().map(Into::into).collect();
        self
    }

    /// The jobs a held key can be given.
    #[must_use]
    pub fn jobs<V: Into<String>, L: Into<String>>(mut self, jobs: impl IntoIterator<Item = (V, L)>) -> Self {
        self.jobs = jobs.into_iter().map(|(value, label)| (value.into(), label.into())).collect();
        self
    }

    /// Reads the settings of the gesture `setting` instead of its own.
    #[must_use]
    pub fn of_setting(mut self, setting: impl Into<String>) -> Self {
        self.setting = setting.into();
        self
    }

    /// Says what was picked, and offers no picking.
    #[must_use]
    pub fn read_only(mut self) -> Self {
        self.read_only = true;
        self
    }

    /// The name its settings start with.
    fn setting_name(&self) -> &str {
        if self.setting.is_empty() { &self.id } else { &self.setting }
    }

    /// What Shift, Alt and Cmd do, where the user cannot change it.
    #[must_use]
    pub fn held<L: Into<String>>(mut self, held: [Option<L>; 3]) -> Self {
        self.held = held.map(|job| job.map(Into::into));
        self
    }

    /// What the keys marked in `keys` (Shift, Alt, Cmd) do together.
    #[must_use]
    pub fn combo(mut self, keys: [bool; 3], job: impl Into<String>) -> Self {
        self.combos.push((keys, job.into()));
        self
    }

    fn is_of(&self, tool: &str) -> bool {
        self.tools.is_empty() || self.tools.iter().any(|t| t == tool)
    }

    /// The name of the job `value`.
    fn job_name<'a>(&'a self, value: &'a str) -> &'a str {
        self.jobs.iter().find(|(v, _)| v == value).map_or(value, |(_, name)| name)
    }

    /// What it does with `held` (Shift, Alt, Cmd) down and the jobs `values`.
    fn job(&self, held: [bool; 3], values: &BTreeMap<String, String>) -> String {
        if let Some((_, job)) = self.combos.iter().find(|(keys, _)| *keys == held) {
            return job.clone();
        }
        let mut jobs: Vec<&str> = Vec::new();
        for (at, key) in KEYS.iter().enumerate() {
            if !held.get(at).copied().unwrap_or(false) {
                continue;
            }
            // a fixed job stands in place of the setting's
            let fixed = self.held.get(at).and_then(Option::as_deref);
            let job = fixed.or_else(|| {
                values.get(&format!("{}.{key}", self.setting_name())).filter(|_| !self.jobs.is_empty()).map(|value| self.job_name(value))
            });
            // a key that only does the plain job adds nothing to the others
            if let Some(job) = job
                && job != self.plain
                && !jobs.contains(&job)
            {
                jobs.push(job);
            }
        }
        if jobs.is_empty() { self.plain.clone() } else { jobs.join(" + ") }
    }

    /// Whether the search `query` (lower case) finds it.
    fn found_by(&self, query: &str) -> bool {
        let has = |text: &str| text.to_lowercase().contains(query);
        has(&self.name) || has(&self.plain) || self.jobs.iter().any(|(_, name)| has(name)) || self.held.iter().flatten().any(|job| has(job))
    }
}

/// What the app gives the dialog about the mouse.
#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct MouseOptions {
    /// The tools shown over the keys; the first is chosen when the dialog opens.
    pub tools: Vec<MouseTool>,
    /// What the mouse does, in the order shown.
    pub gestures: Vec<MouseGesture>,
    /// The settings as they are: `"{gesture}.shift"` and so on, and `"back"` and `"forward"`, each the command of that side
    /// button or empty for walking back and forward through folders.
    pub values: BTreeMap<String, String>,
    /// What Reset Mouse puts back.
    pub defaults: BTreeMap<String, String>,
}

/// The settings' names of the held keys, in the order [`MouseGesture`] counts them.
const KEYS: [&str; 3] = ["shift", "alt", "cmd"];

/// What the mouse side keeps between passes.
#[derive(Clone, Debug, Default)]
pub(crate) struct MouseState {
    /// The settings as the user left them; `None` until the side was shown.
    pub(crate) values: Option<BTreeMap<String, String>>,
    /// The chosen tool's command.
    tool: Option<String>,
    /// The gesture whose jobs are shown for picking.
    open: Option<String>,
}

/// Gives `control` the automation id `mouse.{tail}` under the dialog's.
fn keyed<W: Props>(control: W, env: &Env<'_>, tail: String) -> W {
    match &env.key {
        Some(dialog) => control.automation_key(part_key(dialog, &format!("mouse.{tail}"))),
        None => control,
    }
}

/// The tools over the keys, each with its icon and key: clicking one shows its gestures and finds its command.
pub(crate) fn tool_row(ui: &mut Ui, env: &Env<'_>, state: &mut DialogState) {
    let Some(mouse) = &env.options.mouse else { return };
    let say = env.text;
    let platform = env.keymap.platform();
    let current = state.mouse.tool.clone().or_else(|| mouse.tools.first().map(|t| t.command.clone()));
    let mut picked = None;
    let names: Vec<String> = mouse
        .tools
        .iter()
        .map(|tool| {
            let command = CommandRef::from(tool.command.as_str());
            let name = say.label_of(env.keymap, &command);
            match env.keymap.bindings(&command).first() {
                Some(binding) => format!("{name}  {}", say.trigger(&binding.trigger, platform)),
                None => name,
            }
        })
        .collect();
    let (rows, columns) = tool_shape(ui, &names);
    let columns = &EVEN[..columns];
    // the rows share the tools evenly, and every row has the same columns, so they line up
    let mut at = 0;
    for row in 0..rows {
        let here = names.len() / rows + usize::from(row < names.len() % rows);
        Grid::new(columns).fill_width().show(ui, |ui, _| {
            for (tool, name) in mouse.tools.iter().zip(&names).skip(at).take(here) {
                let mut on = current.as_deref() == Some(tool.command.as_str());
                let was = on;
                keyed(
                    ToggleButton::new(name.clone(), Bind::bound(&mut on))
                        .icon(IconSpec::svg(tool.icon.clone()))
                        .id_salt(("shortcuts.mouse.tool", tool.command.as_str())),
                    env,
                    format!("tool.{}", tool.command),
                )
                .show(ui);
                if on != was {
                    picked = Some(CommandRef::from(tool.command.as_str()));
                }
            }
        });
        at += here;
    }
    if let Some(command) = picked {
        state.mouse.tool = Some(command.id.to_string());
        state.mouse.open = None;
        state.go_to(env, &command);
    }
}

/// Equal columns, as many as a row of tools may take.
const EVEN: [ColumnWidth; 32] = [ColumnWidth::fill(1.0); 32];

/// How many rows the tools stand in, and how many equal columns: as few rows as hold the longest of `names` whole.
fn tool_shape(ui: &Ui, names: &[String]) -> (usize, usize) {
    let env = UiEnv::of(ui);
    let cx = StyleCx::of_env(ui.ctx(), &env);
    let label = cx.tokens.typography.get(TypeRole::Label);
    let font = egui::FontId::proportional(label.size);
    // beside its words a button holds an icon, the space after it and the padding at both ends
    let around = label.line_height * 3.0;
    let widest = names
        .iter()
        .map(|name| ui.painter().layout_no_wrap(name.clone(), font.clone(), egui::Color32::PLACEHOLDER).size().x + around)
        .fold(0.0, f32::max);
    let gap = ui.spacing().item_spacing.x;
    let room = ui.available_width();
    let columns = |rows: usize| names.len().div_ceil(rows).clamp(1, EVEN.len());
    let fits = |columns: usize| columns as f32 * widest + columns.saturating_sub(1) as f32 * gap <= room;
    let rows = (1..names.len()).find(|&rows| fits(columns(rows))).unwrap_or(names.len()).max(1);
    (rows, columns(rows))
}

/// The mouse, the chosen tool's gestures (or those the search finds) with what they do while `mods` are held, and the
/// side buttons.
pub(crate) fn panel(ui: &mut Ui, env: &Env<'_>, state: &mut DialogState, mods: Mods) {
    let Some(mouse) = &env.options.mouse else { return };
    let say = env.text;
    let words = say.words();
    let platform = env.keymap.platform();
    let held = [mods.shift, mods.alt, mods.cmd];
    let mut values = state.mouse.values.take().unwrap_or_else(|| mouse.values.clone());
    let tool = state.mouse.tool.clone().or_else(|| mouse.tools.first().map(|t| t.command.clone())).unwrap_or_default();
    let query = state.query.trim().to_lowercase();
    let found: Vec<&MouseGesture> = mouse.gestures.iter().filter(|g| if query.is_empty() { g.is_of(&tool) } else { g.found_by(&query) }).collect();

    let heading = if query.is_empty() {
        let name = say.label_of(env.keymap, &CommandRef::from(tool.as_str()));
        words.mouse_tool.fill(&[("tool", name.as_str())])
    } else {
        words.mouse_search.as_str().to_owned()
    };
    Text::new(heading).role(TypeRole::Heading).id_salt("shortcuts.mouse.heading").show(ui);
    drawing(ui);
    let mut rows = 0;
    ui.add_space(ui.spacing().item_spacing.y);
    Text::new(words.side_buttons.clone()).role(TypeRole::BodyStrong).id_salt("shortcuts.mouse.sides").show(ui);
    let selected = state.selected.clone().filter(|c| env.keymap.bindable(c).is_some());
    for (setting, name, plain, assign, reset) in [
        ("back", &words.back_button, &words.go_back_folders, &words.assign_to_back, &words.reset_back),
        ("forward", &words.forward_button, &words.go_forward_folders, &words.assign_to_forward, &words.reset_forward),
    ] {
        let command = values.get(setting).filter(|command| !command.is_empty()).cloned();
        let job = command.as_ref().map_or_else(|| plain.as_str().to_owned(), |c| say.label_of(env.keymap, &CommandRef::from(c.as_str())));
        rows += 1;
        line(
            ui,
            rows % 2 == 0,
            &COLUMNS,
            |ui| {
                Text::new(name.clone()).shade(Shade::Muted).id_salt(("shortcuts.mouse.sideName", setting)).show(ui);
            },
            |ui| {
                Text::new(job.clone()).id_salt(("shortcuts.mouse.side", setting)).sizing(Sizing::FillWidth).show(ui);
                let give = keyed(
                    Button::new(assign.clone()).id_salt(("shortcuts.mouse.assign", setting)).enabled(selected.is_some()),
                    env,
                    format!("assign.{setting}"),
                );
                let give = if selected.is_none() { give.tooltip(words.select_a_command_first.as_str().to_owned()) } else { give };
                if clicked(&give.show(ui))
                    && let Some(chosen) = &selected
                {
                    values.insert(setting.to_owned(), chosen.id.to_string());
                }
                if command.is_some()
                    && clicked(
                        &keyed(Button::new(reset.clone()).id_salt(("shortcuts.mouse.reset", setting)), env, format!("reset.{setting}")).show(ui),
                    )
                {
                    values.insert(setting.to_owned(), String::new());
                }
            },
        );
    }
    ui.add_space(ui.spacing().item_spacing.y * 2.0);
    Text::new(words.mouse_gestures.clone()).role(TypeRole::BodyStrong).id_salt("shortcuts.mouse.gestures").show(ui);
    rows = 0;
    let key_names = [super::keyboard::shift_name(say, platform), super::keyboard::alt_name(say, platform), super::keyboard::cmd_name(say, platform)];
    for gesture in found {
        let mut title = gesture.name.clone();
        if !query.is_empty()
            && let Some(of) = gesture.tools.first()
        {
            title = format!("{title} · {}", say.label_of(env.keymap, &CommandRef::from(of.as_str())));
        }
        let job = gesture.job(held, &values);
        let picking = !gesture.jobs.is_empty() && !gesture.read_only;
        let open = picking && state.mouse.open.as_deref() == Some(gesture.id.as_str());
        // the gesture in one column, what it does in the other: a button where another job can be picked
        rows += 1;
        line(
            ui,
            rows % 2 == 0,
            &COLUMNS,
            |ui| {
                Text::new(title.clone()).shade(Shade::Muted).id_salt(("shortcuts.mouse.name", gesture.id.as_str())).show(ui);
            },
            |ui| {
                if !picking {
                    Text::new(job.clone()).id_salt(("shortcuts.mouse.job", gesture.id.as_str())).show(ui);
                    return;
                }
                let button = Button::new(job.clone()).id_salt(("shortcuts.mouse.open", gesture.id.as_str()));
                if clicked(&keyed(button, env, format!("open.{}", gesture.id)).show(ui)) {
                    state.mouse.open = (!open).then(|| gesture.id.clone());
                }
            },
        );
        if !open {
            continue;
        }
        // with a key held only its jobs are offered; with none, each key's
        let any = held.contains(&true);
        for (((key, name), down), fixed) in KEYS.iter().zip(&key_names).zip(held).zip(&gesture.held) {
            if fixed.is_some() || (any && !down) {
                continue;
            }
            let setting = format!("{}.{key}", gesture.setting_name());
            let current = values.get(&setting).cloned().unwrap_or_default();
            Text::new(name.clone()).id_salt(("shortcuts.mouse.key", gesture.id.as_str(), *key)).show(ui);
            Row::new().wrap(true).wrap_width(craft_ui::contract::WrapWidth::Room).show(ui, |ui, _| {
                for (value, label) in &gesture.jobs {
                    let mut on = *value == current;
                    let was = on;
                    let salt = ("shortcuts.mouse.pick", gesture.id.as_str(), *key, value.as_str());
                    keyed(ToggleButton::new(label.clone(), Bind::bound(&mut on)).id_salt(salt), env, format!("pick.{}.{key}.{value}", gesture.id))
                        .show(ui);
                    if on != was && on {
                        values.insert(setting.clone(), value.clone());
                    }
                }
            });
        }
    }

    let changed = values != mouse.defaults;
    if clicked(
        &keyed(Button::new(words.reset_mouse.clone()).id_salt("shortcuts.mouse.resetAll").enabled(changed), env, "resetAll".to_owned()).show(ui),
    ) {
        values.clone_from(&mouse.defaults);
    }
    state.mouse.values = Some(values);
}

/// The panel's two columns: what is done with the mouse, and what that does.
const COLUMNS: [ColumnWidth; 2] = [ColumnWidth::fill(0.5), ColumnWidth::fill(0.5)];
/// A chord beside what it runs: the chord is short, the command's name is long.
pub(super) const CHORD_COLUMNS: [ColumnWidth; 2] = [ColumnWidth::fill(0.25), ColumnWidth::fill(0.75)];

/// One line of the panel's table: `name` beside `job`, ruled under, and tinted on every second line.
pub(super) fn line(ui: &mut Ui, tinted: bool, columns: &'static [ColumnWidth; 2], mut name: impl FnMut(&mut Ui), mut job: impl FnMut(&mut Ui)) {
    let env = UiEnv::of(ui);
    let cx = StyleCx::of_env(ui.ctx(), &env);
    let tint = cx.color(cx.tokens.color.state.stripe).0;
    let rule = Stroke::new(cx.tokens.stroke.thin, cx.color(cx.tokens.color.line.divider).0);
    // room above and under what the line says
    let pad = cx.tokens.space.gap.inline / 2.0;
    ui.add_space(pad);
    // the tint goes under what is drawn next, once the line's height is known
    let under = ui.painter().add(egui::Shape::Noop);
    let drawn = Grid::new(columns).fill_width().show(ui, |ui, _| {
        Stack::new().fill_width().show(ui, |ui, _| name(ui));
        Stack::new().fill_width().show(ui, |ui, _| job(ui));
    });
    let rect = drawn.output.rect.expand2(vec2(0.0, pad + ui.spacing().item_spacing.y / 2.0));
    ui.add_space(pad);
    if tinted {
        ui.painter().set(under, egui::Shape::rect_filled(rect, CornerRadius::ZERO, tint));
    }
    ui.painter().hline(rect.x_range(), rect.bottom(), rule);
}

/// The mouse seen from above, with its two side buttons.
fn drawing(ui: &mut Ui) {
    let env = UiEnv::of(ui);
    let cx = StyleCx::of_env(ui.ctx(), &env);
    let line = Stroke::new(1.5, cx.color(cx.tokens.color.line.border).0);
    let ink = cx.ink(Ink::OnPanel).0;
    let text = cx.tokens.typography.get(TypeRole::Caption).line_height;
    let size = vec2(text * 3.0, text * 4.5);
    let (room, _) = ui.allocate_exact_size(vec2(ui.available_width(), size.y), egui::Sense::hover());
    let body = egui::Rect::from_center_size(room.center(), size);
    let painter = ui.painter();
    let round = CornerRadius::same((size.x / 2.0) as u8);
    painter.rect_stroke(body, round, line, StrokeKind::Inside);
    // the two main buttons and the wheel between them
    let split = body.top() + size.y * 0.42;
    painter.line_segment([pos2(body.left(), split), pos2(body.right(), split)], line);
    let wheel = egui::Rect::from_center_size(pos2(body.center().x, body.top() + size.y * 0.21), vec2(text * 0.6, text * 1.4));
    painter.rect_stroke(wheel, CornerRadius::same(4), line, StrokeKind::Outside);
    // Forward is the front side button, Back the rear one
    for (at, letter) in [(0.5, "F"), (0.68, "B")] {
        let button = egui::Rect::from_min_size(pos2(body.left() - text * 0.5, body.top() + size.y * at), vec2(text, text));
        painter.rect_stroke(button, CornerRadius::same(3), line, StrokeKind::Inside);
        painter.text(button.center(), egui::Align2::CENTER_CENTER, letter, egui::FontId::proportional(text * 0.7), ink);
    }
}
