//! The Keyboard Shortcuts dialog on the dialog host.

use std::cell::RefCell;
use std::rc::Rc;

use craft_keymap::{Binding, CommandDef, CommandRef, Keymap, Overrides, Platform, Profiles, Scope, Scopes};
use craft_menu::shortcuts::{ClickCells, DialogState, HoldSetting, HostedShortcuts, Layout, ShortcutsDialog};
use craft_ui::contract::Role;
use craft_ui::dialog::{DialogHost, DialogResult};
use craft_ui::testing::{Fixture, trial};
use serde_json::json;

use super::fixture::{builtins, keymap, options};

/// A keyed dialog keys a command's shortcut cell `<key>.cell.<command key>`: a click on it records, and the recording
/// field, which holds key focus, carries the cell's key, so one key names the cell before and while it records.
#[trial]
fn a_shortcut_cell_is_keyed_and_its_recording_field_keeps_the_key() {
    let host = Rc::new(RefCell::new(DialogHost::new()));
    let shown = Rc::clone(&host);
    let mut fixture = Fixture::new(move |ui| shown.borrow_mut().run(ui));
    fixture.room(egui::vec2(1000.0, 700.0));
    host.borrow_mut().open(HostedShortcuts::new(keymap(Platform::Mac)).automation_key("shortcuts"));
    fixture.settle();
    let keyed = |fixture: &Fixture, key: &str| {
        let keyed = fixture.tree().find_key(key);
        let [node] = keyed.as_slice() else { panic!("{key} names one node, not {}", keyed.len()) };
        fixture.target(*node).expect("the node is on screen")
    };
    let idle = keyed(&fixture, "shortcuts.cell.file.save");
    fixture.click(&idle).settle();
    let recording = keyed(&fixture, "shortcuts.cell.file.save");
    assert_eq!(fixture.tree().focused_key(), recording.node, "the recording field under the cell's key holds key focus");
    fixture.key(egui::Key::Escape, egui::Modifiers::NONE).settle();

    // From the search field, a command found with no shortcut: its None cell records and takes the focus from the field
    // when it is clicked through its node.
    let search = keyed(&fixture, "shortcuts.search");
    fixture.click(&search).settle();
    fixture.type_text("Front");
    fixture.settle();
    // A script's click on the cell is the node's own action, as a screen reader's is.
    let none = keyed(&fixture, "shortcuts.cell.object.front");
    fixture.access(craft_ui::testing::focus::AccessActionKind::Click, &none).settle();
    let recording = keyed(&fixture, "shortcuts.cell.object.front");
    assert_eq!(fixture.tree().focused_key(), recording.node, "the recording field took the focus from the search field");
}

/// A keyed dialog keys its footer buttons under its key, also while a cell records: a script presses OK as `<key>.ok`,
/// and that click answers OK. Guards against a footer with unkeyed buttons, which a script could not press after
/// assigning a key (FilmCraft's Close Gap shortcut, clicked through `shortcuts.ok`).
#[trial]
fn a_keyed_dialogs_footer_buttons_are_keyed_under_it_and_ok_answers() {
    let host = Rc::new(RefCell::new(DialogHost::new()));
    let shown = Rc::clone(&host);
    let mut fixture = Fixture::new(move |ui| shown.borrow_mut().run(ui));
    fixture.room(egui::vec2(1000.0, 700.0));
    host.borrow_mut().open(HostedShortcuts::new(keymap(Platform::Mac)).automation_key("shortcuts"));
    fixture.settle();
    let keyed = |fixture: &Fixture, key: &str| {
        let keyed = fixture.tree().find_key(key);
        let [node] = keyed.as_slice() else { panic!("{key} names one node, not {}", keyed.len()) };
        fixture.target(*node).expect("the node is on screen")
    };
    let _ = keyed(&fixture, "shortcuts.cancel");
    let cell = keyed(&fixture, "shortcuts.cell.file.save");
    fixture.click(&cell).settle();
    let _ = keyed(&fixture, "shortcuts.ok");
    let _ = keyed(&fixture, "shortcuts.cancel");
    fixture.key(egui::Key::Escape, egui::Modifiers::NONE).settle();

    let ok = keyed(&fixture, "shortcuts.ok");
    fixture.click(&ok).settle();
    let answer = host.borrow_mut().take::<HostedShortcuts>();
    assert!(matches!(answer, Some(DialogResult::Ok(_))), "a click on shortcuts.ok answers OK: {answer:?}");
}

/// The hosted dialog edits the keymap it was handed, which the app reads live while it is open, and leaves the app's
/// own as it was; a refused import changes nothing; OK hands the edited keymap back.
#[trial]
fn a_hosted_shortcuts_dialog_edits_its_own_keymap_and_hands_it_back_on_ok() {
    let save = CommandRef::parse_key("file.save").expect("a command key");
    let chord = Binding::parse("Cmd+Shift+J").expect("a chord");
    let app = keymap(Platform::Mac);
    let host = Rc::new(RefCell::new(DialogHost::new()));
    let shown = Rc::clone(&host);
    let mut fixture = Fixture::new(move |ui| shown.borrow_mut().run(ui));
    fixture.room(egui::vec2(1000.0, 700.0));
    let id = host.borrow_mut().open(HostedShortcuts::new(app.clone()).automation_key("shortcuts"));
    fixture.settle();
    let listed = host.borrow().open_dialogs().into_iter().find(|open| open.id == id).and_then(|open| open.key);
    assert_eq!(listed.as_deref(), Some("shortcuts"), "the host lists the dialog under its key");

    let ctx = fixture.ctx().clone();
    for (field, value) in [("command", json!("file.save")), ("pressed", json!("Cmd+Shift+J")), ("assign", json!(true))] {
        assert_eq!(host.borrow_mut().set_json_field(&ctx, id, field, value), Ok(()), "{field}");
    }
    fixture.settle();
    let live = |host: &DialogHost| host.get::<HostedShortcuts>().is_some_and(|dialog| dialog.keymap().bindings(&save).contains(&chord));
    assert!(live(&host.borrow()), "the open dialog's keymap has the new key");
    assert!(!app.bindings(&save).contains(&chord), "the app's own keymap is as it was");

    let refused = host.borrow_mut().get_mut::<HostedShortcuts>().map(|dialog| dialog.import_text(&ctx, "not a shortcut set"));
    assert!(matches!(refused, Some(Err(_))), "a text that is no set is refused");
    assert!(live(&host.borrow()), "a refused import changes nothing");

    assert!(host.borrow_mut().confirm_by_id(&ctx, id), "OK answers");
    let answer = host.borrow_mut().take::<HostedShortcuts>();
    let Some(DialogResult::Ok(answer)) = answer else { panic!("OK hands the keymap back: {answer:?}") };
    assert!(answer.keymap.bindings(&save).contains(&chord), "the answer's keymap has the new key");
}

/// The shortcuts dialog on a host shown each pass, opened with the fixture catalog for the Mac under the key
/// `shortcuts`, and Save's cell clicked so it records; with the host, the fixture and the recording field.
fn recording_save() -> (Rc<RefCell<DialogHost>>, Fixture, craft_ui::testing::Target) {
    let host = Rc::new(RefCell::new(DialogHost::new()));
    let shown = Rc::clone(&host);
    let mut fixture = Fixture::new(move |ui| shown.borrow_mut().run(ui));
    fixture.room(egui::vec2(1000.0, 700.0));
    host.borrow_mut().open(HostedShortcuts::new(keymap(Platform::Mac)).automation_key("shortcuts"));
    fixture.settle();
    let cell = keyed(&fixture, "shortcuts.cell.file.save");
    fixture.click(&cell).settle();
    let recording = keyed(&fixture, "shortcuts.cell.file.save");
    assert_eq!(fixture.tree().focused_key(), recording.node, "Save's cell records");
    (host, fixture, recording)
}

/// The one node keyed `key`, on screen.
fn keyed(fixture: &Fixture, key: &str) -> craft_ui::testing::Target {
    let keyed = fixture.tree().find_key(key);
    let [node] = keyed.as_slice() else { panic!("{key} names one node, not {}", keyed.len()) };
    fixture.target(*node).expect("the node is on screen")
}

/// Save's bindings in the open dialog's keymap.
fn save_bindings(host: &Rc<RefCell<DialogHost>>) -> Vec<Binding> {
    let save = CommandRef::parse_key("file.save").expect("a command key");
    host.borrow().get::<HostedShortcuts>().map(|dialog| dialog.keymap().bindings(&save).to_vec()).unwrap_or_default()
}

/// A recording cell under a dialog opened over the shortcuts dialog leaves Escape to the dialog on top and keeps
/// recording: once the top dialog is answered, the next key goes into the cell (production TextureCraft's
/// a_covered_shortcut_recorder_leaves_escape_to_the_top_dialog).
#[trial]
fn a_covered_recording_cell_leaves_escape_to_the_dialog_on_top_and_keeps_recording() {
    use craft_ui::dialog::{Alert, HostedAlert};
    let (host, mut fixture, recording) = recording_save();
    host.borrow_mut().open(HostedAlert::new(Alert::new("Reset the interface?", "Panels go back to their places.")));
    fixture.settle();
    fixture.key(egui::Key::Escape, egui::Modifiers::NONE).settle();
    assert!(host.borrow_mut().take::<HostedAlert>().is_some(), "Escape answers the dialog on top");
    assert!(host.borrow().is_open::<HostedShortcuts>(), "the shortcuts dialog stays open");
    assert_eq!(fixture.tree().focused_key(), recording.node, "the covered cell is still recording");
    fixture.key(egui::Key::F11, egui::Modifiers::NONE).settle();
    let f11 = Binding::parse("F11").expect("a chord");
    assert!(save_bindings(&host).contains(&f11), "the next key goes into the cell");
}

/// A click on OK while a cell records closes the dialog with that click, and the recording records nothing: Save
/// keeps its shortcut (production TextureCraft's clicking_ok_while_recording_keeps_save_and_the_paint_gesture; the
/// paint-gesture half is the app's button routing).
#[trial]
fn ok_clicked_while_a_cell_records_closes_at_once_and_keeps_the_shortcut() {
    let (host, mut fixture, _) = recording_save();
    let before = save_bindings(&host);
    let ok = keyed(&fixture, "shortcuts.ok");
    fixture.click(&ok).settle();
    let answer = host.borrow_mut().take::<HostedShortcuts>();
    let Some(DialogResult::Ok(answer)) = answer else { panic!("one click on OK answers OK: {answer:?}") };
    let save = CommandRef::parse_key("file.save").expect("a command key");
    assert_eq!(answer.keymap.bindings(&save).to_vec(), before, "Save keeps its shortcut");
}

/// A dialog the app closes from elsewhere (a layout change, Reset UI, the control channel) while a cell records stops
/// recording: no stop holds the keys for the recorder and no text field has the keys, so the app's shortcuts and
/// native menu keys work again (production TextureCraft's closing_the_window_from_elsewhere_stops_waiting_for_a_key).
#[trial]
fn closing_the_dialog_from_elsewhere_while_a_cell_records_ends_the_recording() {
    use craft_ui::runtime::windows::WindowHost;
    let (host, mut fixture, recording) = recording_save();
    let ctx = fixture.ctx().clone();
    assert!(host.borrow_mut().cancel::<HostedShortcuts>(&ctx), "the app closes the dialog");
    fixture.settle();
    assert!(!host.borrow().is_open::<HostedShortcuts>());
    assert!(fixture.tree().find_key("shortcuts.cell.file.save").is_empty(), "the recording field is gone");
    assert_ne!(fixture.tree().focused_key(), recording.node, "nothing records");
    assert!(!WindowHost::of(&ctx).typing(), "no field has the keys, so the app's keys work again");
}

/// Reset All puts every shortcut of the open dialog back to its default, the app's own keymap waits for OK, and OK
/// hands back the defaults (production TextureCraft's the_shortcuts_page_has_editable_sections_a_reference_and_reset_all_to_default,
/// its edit and reset half).
#[trial]
fn reset_all_restores_the_defaults_in_the_dialog_and_ok_hands_them_back() {
    let (host, mut fixture, _) = recording_save();
    let defaults = keymap(Platform::Mac);
    let save = CommandRef::parse_key("file.save").expect("a command key");
    fixture.key(egui::Key::F11, egui::Modifiers::NONE).settle();
    assert_ne!(save_bindings(&host), defaults.bindings(&save), "the cell recorded F11");
    let reset = fixture.by_label("Reset All…").expect("Reset All… shows");
    fixture.click(&reset).settle();
    let confirm = fixture.by_label("Reset All").expect("Reset All asks first");
    fixture.click(&confirm).settle();
    assert_eq!(save_bindings(&host), defaults.bindings(&save), "Save is back to its default in the dialog");
    let ok = keyed(&fixture, "shortcuts.ok");
    fixture.click(&ok).settle();
    let Some(DialogResult::Ok(answer)) = host.borrow_mut().take::<HostedShortcuts>() else { panic!("OK answers") };
    assert_eq!(answer.keymap.bindings(&save), defaults.bindings(&save), "OK hands back the default");
}

/// The buttons of the detail pane, of the questions and of the forms under the table have a key of their own, so an app
/// can press them by script and explain them; the set form's Cancel and the close button of a message have none. So does
/// the field that records the shortcut to search for. Guards against a button that takes a shortcut away with no key.
#[trial]
fn the_detail_pane_and_the_answers_are_keyed() {
    let mut profiles = Profiles::default();
    for name in ["Mine", "Other"] {
        profiles.save_as(name, Overrides::new(), &builtins()).expect("a new set");
    }
    let mut options = options();
    options.keyboard = true;
    let host = Rc::new(RefCell::new(DialogHost::new()));
    let shown = Rc::clone(&host);
    let mut fixture = Fixture::new(move |ui| shown.borrow_mut().run(ui));
    fixture.room(egui::vec2(1400.0, 1000.0));
    let dialog = HostedShortcuts::new(keymap(Platform::Mac)).sets(profiles, builtins()).options(options).automation_key("shortcuts");
    let id = host.borrow_mut().open(dialog);
    fixture.settle();
    let ctx = fixture.ctx().clone();
    let set = |fixture: &mut Fixture, field: &str, value: serde_json::Value| {
        assert_eq!(host.borrow_mut().set_json_field(&ctx, id, field, value), Ok(()), "{field}");
        fixture.settle();
    };
    let node = |fixture: &Fixture, key: &str| {
        let keyed = fixture.tree().find_key(&format!("shortcuts.{key}"));
        let [node] = keyed.as_slice() else { panic!("{key} names one node, not {}", keyed.len()) };
        *node
    };
    let click = |fixture: &mut Fixture, key: &str| {
        let target = fixture.target(node(fixture, key)).expect("the node is on screen");
        fixture.click(&target).settle();
    };
    let named = |fixture: &Fixture, keys: &[&str]| {
        for key in keys {
            let _ = node(fixture, key);
        }
    };

    set(&mut fixture, "command", json!("file.save"));
    named(&fixture, &["detail.replace.0", "detail.remove.0", "detail.new", "detail.typeMore", "detail.context"]);
    named(&fixture, &["detail.assign", "detail.useDefault", "detail.clear", "sets", "context"]);
    click(&mut fixture, "key.S");
    named(&fixture, &["assignKey", "keyHolder.0"]);

    click(&mut fixture, "new");
    named(&fixture, &["setForm.name", "setForm.basedOn", "setForm.ok"]);
    fixture.key(egui::Key::Escape, egui::Modifiers::NONE).settle();
    click(&mut fixture, "rename");
    named(&fixture, &["setForm.name", "setForm.ok"]);
    fixture.key(egui::Key::Escape, egui::Modifiers::NONE).settle();

    click(&mut fixture, "searchKey");
    named(&fixture, &["searchRecorder"]);
    click(&mut fixture, "searchKey");

    click(&mut fixture, "delete");
    named(&fixture, &["prompt.delete"]);
    click(&mut fixture, "prompt.cancel");

    set(&mut fixture, "pressed", json!("Cmd+E"));
    named(&fixture, &["detail.holder.0"]);
    set(&mut fixture, "replace", json!({"old": "Cmd+S", "new": "Cmd+E"}));
    named(&fixture, &["conflict.takeIt", "conflict.takeAndGo", "conflict.keepBoth", "conflict.undo"]);
    click(&mut fixture, "conflict.takeIt");
    named(&fixture, &["message.undo"]);
    let live = |host: &DialogHost, command: &str| {
        let command = CommandRef::parse_key(command).expect("a command key");
        host.get::<HostedShortcuts>().map(|dialog| dialog.keymap().bindings(&command).len())
    };
    assert_eq!(live(&host.borrow(), "file.export"), Some(0), "the premise: the key moved");

    click(&mut fixture, "resetAll");
    named(&fixture, &["prompt.resetAll"]);
    click(&mut fixture, "prompt.cancel");
    click(&mut fixture, "set");
    let other = fixture.by_role(Role::LIST_BOX_OPTION).into_iter().find(|entry| fixture.tree().name_of(entry.node) == Some("Mine"));
    fixture.click(&other.expect("the other set")).settle();
    named(&fixture, &["prompt.save", "prompt.dontSave"]);
    click(&mut fixture, "prompt.dontSave");

    set(&mut fixture, "command", json!("file.save"));
    let before = live(&host.borrow(), "file.save");
    click(&mut fixture, "detail.remove.0");
    assert_eq!(live(&host.borrow(), "file.save"), before.map(|held| held - 1), "the key names the button that removes");
}

/// The command lists give their buttons the keys the detail pane gives its own.
#[trial]
fn the_command_lists_buttons_are_keyed_as_the_detail_panes() {
    let mut options = options();
    options.layout = Layout::CommandLists;
    let mut state = DialogState::new();
    state.select(&CommandRef::from("file.save"));
    let host = Rc::new(RefCell::new(DialogHost::new()));
    let shown = Rc::clone(&host);
    let mut fixture = Fixture::new(move |ui| shown.borrow_mut().run(ui));
    fixture.room(egui::vec2(1000.0, 700.0));
    host.borrow_mut().open(HostedShortcuts::new(keymap(Platform::Mac)).options(options).state(state).automation_key("shortcuts"));
    fixture.settle();
    for key in ["search", "detail.assign", "detail.remove", "detail.new", "detail.typeMore"] {
        assert_eq!(fixture.tree().find_key(&format!("shortcuts.{key}")).len(), 1, "{key} names one node");
    }
}

/// A command's id may end in the word a button is keyed by, so the word stands before the command: only rows have a key
/// under `<dialog>.row.`, and an app tells the row of "Add Marker" from an add button by the form of the key alone.
#[trial]
fn a_command_named_like_a_button_keeps_a_row_key_of_its_own_form() {
    let ids = ["markers.add", "markers.addHold", "markers.addClick", "markers.restore"];
    let catalog = ids.map(|id| CommandDef::new(id, id, Scope::app())).to_vec();
    let mut keymap = Keymap::new(catalog, Scopes::new(), Platform::Mac);
    let mut options = options();
    options.clicks = ClickCells::Column;
    let mut holds = HoldSetting::new(true, 0.5, 0.2..=2.0);
    let mut state = DialogState::new();
    let mut fixture = Fixture::new(move |ui| {
        ShortcutsDialog::new(&mut keymap).options(&options).holds(&mut holds).automation_key("shortcuts").show(ui, &mut state);
    });
    fixture.room(egui::vec2(1400.0, 1000.0));
    fixture.settle();
    let tree = fixture.tree();
    let mut rows: Vec<&str> = tree.keys().into_iter().filter_map(|node| tree.key_of(node)).filter(|key| key.starts_with("shortcuts.row.")).collect();
    rows.sort_unstable();
    let mut expected = ids.map(|id| format!("shortcuts.row.{id}"));
    expected.sort_unstable();
    assert_eq!(rows, expected, "one key for each row, none for a button");
    for button in ["add", "addHold", "addClick", "restore"] {
        for id in ids {
            assert_eq!(tree.find_key(&format!("shortcuts.{button}.{id}")).len(), 1, "the {button} button of {id}");
        }
    }
}
