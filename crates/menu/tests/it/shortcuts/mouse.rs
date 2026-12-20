//! The mouse side of the window: the tools over the keys, what each of the chosen tool's gestures does with the keys
//! held, giving a held key another job, and the side buttons.

use craft_behavior::IconId;
use craft_keymap::Platform;
use craft_menu::shortcuts::{KeySections, KeyboardPlace, MouseGesture, MouseOptions, MouseTool, Options};
use craft_ui::contract::Role;
use craft_ui::testing::trial;

use super::fixture::Rig;

fn with_a_mouse(options: &mut Options) {
    options.keyboard = true;
    options.keyboard_place = KeyboardPlace::Above;
    options.key_sections = Some(KeySections::new(vec![("Everything".to_owned(), egui::Color32::DARK_GREEN)], |_| 0));
    options.size = Some(egui::vec2(3400.0, 2000.0));
    let values: std::collections::BTreeMap<String, String> =
        [("end.shift", "inPlace"), ("end.alt", "same"), ("end.cmd", "ripple")].map(|(k, v)| (k.to_owned(), v.to_owned())).into();
    let mut mouse = MouseOptions::default();
    mouse.tools = vec![MouseTool::new("tool.marquee", IconId::new("select")), MouseTool::new("tool.ellipse", IconId::new("select"))];
    mouse.gestures = vec![
        MouseGesture::new("end", "Drag an end", "Trim").tools(["tool.marquee"]).jobs([
            ("same", "Trim"),
            ("inPlace", "Stay in place"),
            ("ripple", "Ripple"),
        ]),
        MouseGesture::new("again", "Drag that same end a second time over", "Trim")
            .tools(["tool.marquee"])
            .of_setting("end")
            .jobs([("same", "Trim"), ("inPlace", "Stays too"), ("ripple", "Trim")])
            .read_only(),
        MouseGesture::new("corner", "Drag a corner", "Stretch").tools(["tool.ellipse"]).held([Some("Keep round"), None, None]),
    ];
    mouse.values = values.clone();
    mouse.defaults = values;
    options.mouse = Some(mouse);
}

fn shows(rig: &Rig, text: &str) -> bool {
    rig.fixture.texts().iter().any(|shown| shown.text == text)
}

fn value(rig: &Rig, key: &str) -> Option<String> {
    rig.shared.borrow().state.mouse_values().and_then(|values| values.get(key).cloned())
}

/// The dialog in a window so wide that the keys, and the panel as tall as they are, show the panel whole.
fn rig() -> Rig {
    let mut rig = Rig::tuned(Platform::Windows, with_a_mouse);
    rig.fixture.room(egui::vec2(3500.0, 2100.0));
    rig.pass();
    rig
}

fn hold_shift(rig: &mut Rig) {
    let cap = rig.named("Shift", Role::BUTTON);
    rig.fixture.click(&cap);
    rig.pass();
}

/// The panel says what the chosen tool's gestures do, and says what they do with a key held once one is on.
#[trial]
fn the_panel_says_what_each_gesture_does_with_the_keys_held() {
    let mut rig = rig();
    assert!(shows(&rig, "Drag an end") && !shows(&rig, "Drag a corner"), "the first tool's gestures");
    assert!(!shows(&rig, "Stay in place"), "no key is held");
    hold_shift(&mut rig);
    assert!(shows(&rig, "Stay in place"), "what Shift does");
    rig.click("Elliptical Marquee Tool  M");
    assert!(shows(&rig, "Drag a corner") && !shows(&rig, "Drag an end"), "the other tool's gestures");
    assert!(shows(&rig, "Keep round"), "a fixed gesture says what the held key does");
}

/// With two keys held, one that only does the plain job adds no words to what the other does.
#[trial]
fn a_key_with_the_plain_job_adds_nothing_to_the_others() {
    let mut rig = rig();
    hold_shift(&mut rig);
    let alt = rig.named("Alt", Role::BUTTON);
    rig.fixture.click(&alt);
    rig.pass();
    assert!(shows(&rig, "Stay in place"), "Shift's job alone: Alt is set to the same trim");
}

/// A gesture that reads another's setting says what was picked there, and offers no picking of its own.
#[trial]
fn a_following_gesture_says_what_was_picked_elsewhere() {
    let mut rig = rig();
    hold_shift(&mut rig);
    assert!(shows(&rig, "Stays too") && !rig.names_with(Role::BUTTON, "Stays too").iter().any(|name| name == "Stays too"));
    rig.click("Stay in place");
    rig.click("Ripple");
    assert!(!shows(&rig, "Stays too"), "Shift ripples now, which this gesture does not tell apart from a trim");
}

/// A held key is given another job by picking it, and the dialog hands the jobs back.
#[trial]
fn a_held_key_is_given_another_job_by_picking_it() {
    let mut rig = rig();
    hold_shift(&mut rig);
    rig.click("Stay in place");
    rig.click("Ripple");
    assert_eq!(value(&rig, "end.shift").as_deref(), Some("ripple"));
    assert_eq!(value(&rig, "end.cmd").as_deref(), Some("ripple"), "the other keys keep theirs");
    rig.click("Reset Mouse");
    assert_eq!(value(&rig, "end.shift").as_deref(), Some("inPlace"));
}

/// A side button takes the command selected in the table, and goes back to walking folders.
#[trial]
fn a_side_button_takes_the_selected_command() {
    let mut rig = rig();
    rig.set_json_field("command", serde_json::json!("file.save")).expect("the command is listed");
    rig.pass();
    rig.click("Assign to Back");
    assert_eq!(value(&rig, "back").as_deref(), Some("file.save"));
    rig.click("Reset Back");
    assert_eq!(value(&rig, "back").as_deref(), Some(""));
}

/// What the gestures do reads as one column beside their names, however long each name is.
#[trial]
fn what_the_gestures_do_lines_up_in_a_column() {
    let mut rig = rig();
    hold_shift(&mut rig);
    let left = |text: &str| rig.fixture.texts().iter().find(|painted| painted.text == text).map(|painted| painted.rect).expect(text);
    let (short, long) = (left("Drag an end"), left("Drag that same end a second time over"));
    let (picked, told) = (left("Stay in place"), left("Stays too"));
    assert!(picked.left() >= short.right() && told.left() >= long.right(), "beside the name");
    // a button's words stand in by its padding
    assert!((picked.left() - told.left()).abs() < 24.0, "{} beside {}", picked.left(), told.left());
    assert!(told.top() > picked.bottom(), "a line each");
}

/// One long name among short ones, in a window with no room for them all in one row.
fn with_one_long_tool(options: &mut Options) {
    with_a_mouse(options);
    options.size = Some(egui::vec2(1000.0, 1200.0));
    if let Some(mouse) = options.mouse.as_mut() {
        mouse.tools = ["tool.ellipse", "timeline.loop", "type.bold", "file.save", "file.export", "object.front"]
            .into_iter()
            .map(|command| MouseTool::new(command, IconId::new("select")))
            .collect();
    }
}

/// The tools' columns are as wide as the longest name needs: no tool's name is cut.
#[trial]
fn a_long_tool_name_is_not_cut() {
    let mut rig = Rig::tuned(Platform::Windows, with_one_long_tool);
    rig.fixture.room(egui::vec2(1100.0, 1300.0));
    rig.pass();
    rig.pass();
    let names = rig.fixture.texts();
    let long = names.iter().find(|shown| shown.text == "Elliptical Marquee Tool  M");
    assert!(long.is_some_and(|shown| !shown.elided && shown.clip.contains_rect(shown.rect)), "the long name is cut: {long:?}");
}
