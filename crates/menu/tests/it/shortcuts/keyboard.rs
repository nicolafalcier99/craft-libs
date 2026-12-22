//! The keyboard pane, the set row's buttons and the shortcut column keep the look the dialog had before the port: readable keys
//! beside the clicked key's shortcuts, filled keys and a legend in the same fills, framed set buttons, and the add button right
//! after the chips of every row.

use craft_keymap::{Platform, Profiles};
use craft_theme::{Contrast, Mode};
use craft_ui::contract::Role;
use craft_ui::testing::{Target, trial};
use egui::Shape;

use super::fixture::Rig;

/// The pane as an app opens it: a size of its own in the rig's 1000 by 700 point window. The pane takes the height its
/// width gives the keys.
fn pane_like_an_app(options: &mut craft_menu::shortcuts::Options) {
    options.keyboard = true;
    options.size = Some(egui::vec2(900.0, 620.0));
}

/// The key named `name` on the pane (its node is a button of that name).
fn cap(rig: &Rig, name: &str) -> Target {
    rig.named(name, Role::BUTTON)
}

/// The pane `width` points wide, with the height of one control and a key's rect: the footer's OK is a control.
fn pane(width: f32) -> (f32, egui::Rect) {
    let rig = Rig::tuned(Platform::Windows, |options| {
        options.keyboard = true;
        options.size = Some(egui::vec2(width, 620.0));
    });
    (rig.named("OK", Role::BUTTON).rect.height(), cap(&rig, "Q").rect)
}

/// The rects of the painted rectangles that have a fill.
fn filled(shapes: &[Shape]) -> Vec<(egui::Rect, egui::Color32)> {
    shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Rect(rect) if rect.fill.a() > 0 => Some((rect.visual_bounding_rect(), rect.fill)),
            _ => None,
        })
        .collect()
}

/// With the keyboard pane on, a key is readable (at least a control tall and wide) and the clicked key's shortcuts stand
/// beside the whole block of keys, not between them.
#[trial]
fn the_keyboard_keeps_readable_keys_beside_the_key_list() {
    let rig = Rig::tuned(Platform::Windows, pane_like_an_app);
    let q = cap(&rig, "Q").rect;
    assert!(q.width() >= 24.0 && q.height() >= 24.0, "a key stays readable: {q:?}");
    let hint = rig.fixture.texts().iter().find(|text| text.text.starts_with("Click a key")).expect("the hint").rect;
    // Q starts 1.5 units in and the block is 18.5 units wide, so the block ends 17 key widths past Q's left edge.
    assert!(hint.left() > q.left() + 17.0 * q.width(), "the hint stands beside the whole block of keys (a key is {q:?}): {hint:?}");
}

/// The keys keep their proportions in the room the app gives the pane: a wider pane is taller, so its keys stand above one
/// control's height rather than staying one control high however wide the dialog is.
///
/// Both dialogs keep the pane's two columns beside each other, so the keys take the same share of the room in each and
/// the wider one draws the taller keys. A `Grid` stacks its columns only when their least widths do not fit: the caps
/// ask for 18.5 control heights (444 points at the compact preset's 24 point control) and the shortcut column for its
/// hint's readable least, which a 700 point dialog's 684 points of room (its two 8 point pads taken off) leaves well
/// inside. A stacked grid would give the caps the whole width instead, and they would come out wider, and so taller,
/// in the narrower dialog.
#[trial]
fn a_wider_pane_is_taller_and_its_keys_stand_above_a_control() {
    let (control, narrow) = pane(700.0);
    let (_, wide) = pane(950.0);
    assert!(wide.height() > narrow.height(), "a wider pane draws taller keys: {:?} against {:?}", wide, narrow);
    assert!(wide.height() > control, "the keys stand above one control's height: {:?} against {control}", wide);
}

/// Keys are painted with a fill of their own, and the legend words stand on fills too.
#[trial]
fn keys_and_the_legend_are_filled() {
    let mut rig = Rig::tuned(Platform::Windows, pane_like_an_app);
    let q = cap(&rig, "Q").rect;
    let legend = rig.fixture.texts().iter().find(|text| text.text == "Application").expect("the legend word Application").rect;
    let fills = filled(&rig.fixture.frame_shapes());
    assert!(fills.iter().any(|(rect, _)| (rect.center() - q.center()).length() < 2.0 && rect.width() > 20.0), "the key Q has a fill: {q:?}");
    assert!(fills.iter().any(|(rect, _)| rect.contains_rect(legend)), "the legend word stands on a fill: {legend:?}");
}

/// The texts painted inside the M key, bound to the marquee tools: its letter's rect and the command's name.
fn m_key_texts(rig: &Rig) -> (egui::Rect, egui::Rect, egui::Rect, String) {
    let m = rig
        .fixture
        .by_role(Role::BUTTON)
        .into_iter()
        .find(|node| rig.fixture.tree().name_of(node.node).is_some_and(|name| name.starts_with("M:")))
        .expect("the M key, bound to the marquee tools")
        .rect;
    let texts = rig.fixture.texts();
    let inside: Vec<_> = texts.iter().filter(|text| m.contains(text.rect.center())).collect();
    let legend = inside.iter().find(|text| text.text == "M").expect("the key's letter").rect;
    let name = inside.iter().find(|text| text.text != "M").expect("the command's name on the key");
    (m, legend, name.rect, name.text.clone())
}

/// By default a key's command name takes one line on the cap's upper half, cut short with an ellipsis, over the key's
/// letter.
#[trial]
fn a_long_command_name_is_one_line_over_its_key_by_default() {
    let rig = Rig::tuned(Platform::Windows, pane_like_an_app);
    let (m, legend, name, _) = m_key_texts(&rig);
    assert!(m.expand(0.5).contains_rect(name), "the name stays inside its key {m:?}: {name:?}");
    assert!(name.bottom() <= legend.top() + 0.5, "the name stands above the letter: {name:?} and {legend:?}");
    assert!(name.height() < 1.5 * legend.height(), "the name keeps to one line: {name:?}");
}

/// Under `CapNames::Wrapped` a key's command name too long for one line of its cap wraps onto the lines above the
/// key's letter instead of being cut to its first letters, and stays inside the cap.
#[trial]
fn a_long_command_name_wraps_inside_its_key() {
    let rig = Rig::tuned(Platform::Windows, |options| {
        pane_like_an_app(options);
        options.cap_names = craft_menu::shortcuts::CapNames::Wrapped;
    });
    // A bound key is named by its letter and its commands.
    let m = rig
        .fixture
        .by_role(Role::BUTTON)
        .into_iter()
        .find(|node| rig.fixture.tree().name_of(node.node).is_some_and(|name| name.starts_with("M:")))
        .expect("the M key, bound to the marquee tools")
        .rect;
    let texts = rig.fixture.texts();
    let inside: Vec<_> = texts.iter().filter(|text| m.contains(text.rect.center())).collect();
    let legend = inside.iter().find(|text| text.text == "M").expect("the key's letter").rect;
    let name = inside.iter().find(|text| text.text != "M").expect("the command's name on the key");
    assert!(m.expand(0.5).contains_rect(name.rect), "the name stays inside its key {m:?}: {:?}", name.rect);
    assert!(!name.rect.intersects(legend), "the name stands above the letter: {:?} and {legend:?}", name.rect);
    assert!(
        !name.text.contains('\u{2026}') || name.rect.height() > 1.5 * legend.height(),
        "a name cut short has used more than one line first: {:?} in {:?}",
        name.text,
        name.rect
    );
}

/// The set row's actions are framed buttons.
#[trial]
fn the_set_row_buttons_are_framed() {
    let mut rig = Rig::mac_with_sets(Profiles::default());
    let new = rig.find("New Set\u{2026}").rect;
    let shapes = rig.fixture.frame_shapes();
    let framed = shapes.iter().any(|shape| match shape {
        Shape::Rect(rect) => {
            let r = rect.visual_bounding_rect();
            (r.center() - new.center()).length() < 3.0 && r.width() >= new.width() - 3.0 && (rect.fill.a() > 0 || !rect.stroke.is_empty())
        }
        _ => false,
    });
    assert!(framed, "New Set\u{2026} is drawn as a framed button: {new:?}");
}

/// A shortcut is one keycap per key (`Ctrl`, `S`), the framework's look for a chord.
#[trial]
fn a_shortcut_is_one_keycap_per_key() {
    let rig = Rig::tuned(Platform::Windows, |_| {});
    let texts: Vec<&str> = rig.fixture.texts().iter().map(|text| text.text.as_str()).collect();
    assert!(texts.contains(&"Ctrl") && texts.contains(&"S"), "Save's shortcut shows a keycap for Ctrl and one for S: {texts:?}");
    assert!(!texts.contains(&"Ctrl+S"), "not one text for the chord: {texts:?}");
}

/// The add button stands right after the last text of its row's shortcut cell, whether the cell holds a chord or None.
#[trial]
fn the_add_button_follows_the_chips_of_every_row() {
    let rig = Rig::tuned(Platform::Windows, |_| {});
    let adds: Vec<Target> = rig
        .fixture
        .by_role(Role::BUTTON)
        .into_iter()
        .filter(|node| rig.fixture.tree().name_of(node.node).is_some_and(|name| name.starts_with("Add a shortcut to")))
        .collect();
    assert!(adds.len() >= 3, "rows with an add button: {}", adds.len());
    for add in adds {
        let before = rig
            .fixture
            .texts()
            .iter()
            .filter(|text| (text.rect.center().y - add.rect.center().y).abs() < 6.0 && text.rect.right() <= add.rect.left() + 1.0)
            .map(|text| text.rect.right())
            .fold(f32::MIN, f32::max);
        assert!(add.rect.left() - before < 24.0, "the add button {:?} follows its chips ({before})", add.rect);
    }
}

const ALPHA: egui::Color32 = egui::Color32::from_rgb(200, 40, 40);
const BETA: egui::Color32 = egui::Color32::from_rgb(40, 160, 90);

/// Two sections: the elliptical marquee and Save As are Beta, everything else Alpha. `M` holds one of each, and `S`
/// one of each behind different modifiers.
fn sectioned(options: &mut craft_menu::shortcuts::Options) {
    options.keyboard = true;
    options.keyboard_place = craft_menu::shortcuts::KeyboardPlace::Above;
    options.size = Some(egui::vec2(980.0, 690.0));
    options.record_assigns = true;
    options.key_sections = Some(craft_menu::shortcuts::KeySections::new(vec![("Alpha".into(), ALPHA), ("Beta".into(), BETA)], |command| {
        usize::from(matches!(command.command.id.as_str(), "tool.ellipse" | "file.saveAs"))
    }));
}

fn sectioned_rig() -> Rig {
    Rig::tuned(Platform::Mac, sectioned)
}

/// Every colour painted inside `rect`: rect fills and mesh vertices.
fn colours_in(shapes: &[Shape], rect: egui::Rect) -> Vec<egui::Color32> {
    let inside = rect.expand(0.5);
    let mut out = Vec::new();
    for shape in shapes {
        match shape {
            Shape::Rect(r) if inside.contains_rect(r.rect) => out.push(r.fill),
            Shape::Mesh(mesh) => out.extend(mesh.vertices.iter().filter(|v| inside.contains(v.pos)).map(|v| v.color)),
            _ => {}
        }
    }
    out
}

fn painted(rig: &Rig, text: &str) -> bool {
    rig.fixture.texts().iter().any(|painted| painted.text.contains(text))
}

fn click_cap(rig: &mut Rig, name: &str) {
    let target = rig
        .fixture
        .by_role(Role::BUTTON)
        .into_iter()
        .find(|node| rig.fixture.tree().name_of(node.node).is_some_and(|n| n == name || n.ends_with(&format!(": {name}"))))
        .unwrap_or_else(|| panic!("no key {name}"));
    rig.fixture.click(&target);
    rig.fixture.settle();
}

#[trial]
fn a_key_with_two_sections_is_cut_in_their_colours() {
    let mut rig = sectioned_rig();
    let m = rig.names_with(Role::BUTTON, "Marquee").into_iter().next().expect("the M key is named after its commands");
    let m = cap(&rig, &m).rect;
    let l = rig.names_with(Role::BUTTON, "Loop").into_iter().next().expect("the L key");
    let l = cap(&rig, &l).rect;
    let shapes = rig.fixture.frame_shapes();
    let two = colours_in(&shapes, m);
    assert!(two.contains(&ALPHA) && two.contains(&BETA), "M shows both sections: {two:?}");
    let one = colours_in(&shapes, l);
    assert!(one.contains(&ALPHA) && !one.contains(&BETA), "L shows its one section: {one:?}");
}

#[trial]
fn the_sectioned_keyboard_has_upper_function_keys_and_a_number_pad() {
    let rig = sectioned_rig();
    cap(&rig, "F13");
    cap(&rig, "F24");
    cap(&rig, "7");
    cap(&rig, "Numpad7");
    assert!(rig.fixture.by_label("Alpha").is_some() || painted(&rig, "Alpha"), "the sections are named");
    assert!(painted(&rig, "Beta"), "the sections are named");
}

#[trial]
fn held_modifiers_show_what_their_combination_does() {
    let mut rig = sectioned_rig();
    assert!(rig.names_with(Role::BUTTON, "⇧⌘S:").is_empty(), "premise: nothing held, no key is named with ⇧⌘");
    rig.fixture.hold(egui::Modifiers { mac_cmd: true, command: true, shift: true, ..Default::default() });
    rig.fixture.idle(2);
    let held = rig.names_with(Role::BUTTON, "⇧⌘S:");
    assert!(held.iter().any(|name| name.contains("Save As")), "⇧⌘ held: S shows Save As, not {held:?}");
}

#[trial]
fn a_clicked_key_opens_its_command() {
    let mut rig = sectioned_rig();
    assert!(!painted(&rig, "timeline.loop"), "premise: Loop is not selected");
    let l = rig.names_with(Role::BUTTON, "Loop").into_iter().next().expect("the L key");
    click_cap(&mut rig, &l);
    assert!(painted(&rig, "timeline.loop"), "its details are shown");
}

#[trial]
fn a_pressed_key_opens_its_command() {
    let mut rig = sectioned_rig();
    rig.press(egui::Modifiers::NONE, egui::Key::L);
    assert!(painted(&rig, "timeline.loop"), "its details are shown");
}

#[trial]
fn a_key_clicked_while_recording_becomes_the_shortcut() {
    let mut rig = sectioned_rig();
    let l = rig.names_with(Role::BUTTON, "Loop").into_iter().next().expect("the L key");
    click_cap(&mut rig, &l);
    let recorder = rig.names_with(Role::BUTTON, "New shortcut").into_iter().next().expect("the recorder");
    rig.click(&recorder);
    click_cap(&mut rig, "F20");
    let keys = rig.shared.borrow().km.bindings(&craft_keymap::CommandRef::new("timeline.loop"));
    assert!(keys.iter().any(|binding| binding.trigger.chord().is_some_and(|chord| chord.key == craft_keymap::Key::F20)), "F20 runs Loop: {keys:?}");
}

#[trial]
fn a_section_in_the_legend_narrows_the_table() {
    let mut rig = sectioned_rig();
    assert!(!rig.names_with(Role::ROW, "Bring to Front").is_empty(), "premise: every command is listed");
    let beta = rig.names_with(Role::BUTTON, "Beta").into_iter().next().expect("the section button");
    rig.click(&beta);
    assert!(rig.names_with(Role::ROW, "Bring to Front").is_empty(), "Bring to Front is not Beta: {:?}", rig.names_with(Role::ROW, ""));
    assert!(!rig.names_with(Role::ROW, "Elliptical").is_empty(), "the Beta command is listed");
    rig.click(&beta);
    assert!(!rig.names_with(Role::ROW, "Bring to Front").is_empty(), "a second click lists all again");
}

/// With nothing held a key shows every section that uses it with any modifiers; a held combination shows its own.
#[trial]
fn a_key_shows_every_section_until_modifiers_are_held() {
    let mut rig = sectioned_rig();
    let s = cap(&rig, "S").rect;
    let all = colours_in(&rig.fixture.frame_shapes(), s);
    assert!(all.contains(&ALPHA) && all.contains(&BETA), "⌘S and ⇧⌘S are of two sections: {all:?}");
    rig.fixture.hold(egui::Modifiers { mac_cmd: true, command: true, ..Default::default() });
    rig.fixture.idle(2);
    let save = rig.names_with(Role::BUTTON, "⌘S:").into_iter().next().expect("the S key with ⌘");
    let s = cap(&rig, &save).rect;
    let held = colours_in(&rig.fixture.frame_shapes(), s);
    assert!(held.contains(&ALPHA) && !held.contains(&BETA), "⌘S alone: {held:?}");
}

/// The number pad's keys are recorded as themselves, apart from the number row.
#[trial]
fn a_pad_key_clicked_while_recording_is_the_pads_own() {
    let mut rig = sectioned_rig();
    let l = rig.names_with(Role::BUTTON, "Loop").into_iter().next().expect("the L key");
    click_cap(&mut rig, &l);
    let recorder = rig.names_with(Role::BUTTON, "New shortcut").into_iter().next().expect("the recorder");
    rig.click(&recorder);
    click_cap(&mut rig, "Numpad5");
    let keys = rig.shared.borrow().km.bindings(&craft_keymap::CommandRef::new("timeline.loop"));
    assert!(
        keys.iter().any(|binding| binding.trigger.chord().is_some_and(|chord| chord.key == craft_keymap::Key::Numpad5)),
        "the pad's 5 runs Loop: {keys:?}"
    );
    assert!(
        !keys.iter().any(|binding| binding.trigger.chord().is_some_and(|chord| chord.key == craft_keymap::Key::Num5)),
        "not the number row's: {keys:?}"
    );
}

const PALE: egui::Color32 = egui::Color32::from_rgb(178, 148, 45);
const DEEP: egui::Color32 = egui::Color32::from_rgb(22, 134, 93);
const DEEP_TOO: egui::Color32 = egui::Color32::from_rgb(128, 80, 189);

/// Sections Alpha and Beta: a deep and a pale colour in a dark theme, two deep ones in a light theme.
fn themed_rig() -> Rig {
    Rig::tuned(Platform::Mac, |options| {
        sectioned(options);
        options.key_sections = options.key_sections.take().map(|mut sections| {
            sections.list[0].1 = BETA;
            sections.list[1].1 = PALE;
            sections.with_light(vec![DEEP, DEEP_TOO])
        });
    })
}

/// The colours of the text painted inside `rect`.
fn inks_in(shapes: &[Shape], rect: egui::Rect) -> Vec<egui::Color32> {
    let inside = rect.expand(0.5);
    shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Text(text) if inside.contains(text.visual_bounding_rect().center()) => text.override_text_color.or_else(|| {
                let own = text.galley.job.sections.first().map(|section| section.format.color);
                own.filter(|c| *c != egui::Color32::PLACEHOLDER).or(Some(text.fallback_color))
            }),
            _ => None,
        })
        .collect()
}

#[trial]
fn each_theme_paints_its_own_section_colours_with_white_text_on_all_of_them() {
    let mut rig = themed_rig();
    for (mode, loop_key, ink) in
        [(Mode::Dark, BETA, egui::Color32::WHITE), (Mode::Light, DEEP, egui::Color32::WHITE), (Mode::Dark, BETA, egui::Color32::WHITE)]
    {
        rig.fixture.theme(mode, Contrast::Standard).settle();
        let l = rig.names_with(Role::BUTTON, "Loop").into_iter().next().expect("the L key");
        let l = cap(&rig, &l).rect;
        let shapes = rig.fixture.frame_shapes();
        let fills = colours_in(&shapes, l);
        assert!(fills.contains(&loop_key), "{mode:?}: L wears Alpha's colour of this theme: {fills:?}");
        let inks = inks_in(&shapes, l);
        assert!(!inks.is_empty() && inks.iter().all(|c| *c == ink), "{mode:?}: white text: {inks:?}");
    }
    // One text colour for every section, also on Beta's pale dark-theme colour.
    let beta = rig.names_with(Role::BUTTON, "Beta").into_iter().next().expect("Beta's strip");
    let beta = cap(&rig, &beta).rect;
    let inks = inks_in(&rig.fixture.frame_shapes(), beta);
    assert!(!inks.is_empty() && inks.iter().all(|c| *c == egui::Color32::WHITE), "white on the pale colour too: {inks:?}");
    rig.fixture.theme(Mode::Light, Contrast::Standard).settle();
    let beta = rig.names_with(Role::BUTTON, "Beta").into_iter().next().expect("Beta's strip");
    let beta = cap(&rig, &beta).rect;
    let shapes = rig.fixture.frame_shapes();
    assert!(colours_in(&shapes, beta).contains(&DEEP_TOO), "Beta's light colour");
    let inks = inks_in(&shapes, beta);
    assert!(!inks.is_empty() && inks.iter().all(|c| *c == egui::Color32::WHITE), "white on its light colour: {inks:?}");
}

/// Narrowing the table to one section and back leaves its columns where they were.
#[trial]
fn narrowing_to_a_section_keeps_the_shortcut_column_in_place() {
    let mut rig = sectioned_rig();
    let column = |rig: &Rig| {
        rig.fixture.texts().iter().find(|painted| painted.text == "Shortcut").map(|painted| painted.rect.left()).expect("the column's header")
    };
    let all = column(&rig);
    for section in ["Alpha", "Beta"] {
        let name = rig.names_with(Role::BUTTON, section).into_iter().next().expect("the section over the keys");
        rig.click(&name);
        assert!((column(&rig) - all).abs() < 0.5, "{section}: {} beside {all}", column(&rig));
        rig.click(&name);
    }
}
