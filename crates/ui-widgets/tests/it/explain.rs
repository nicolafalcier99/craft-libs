//! An app's explanation of a control (`contract::explain`) joins its tooltip box after a longer rest.

use craft_behavior::{ColumnKey, ColumnWidth, DisplayOrder, IconId, ItemSource};
use craft_ui::bars::{BarItem, BarItems};
use craft_ui::buttons::{Button, SplitButton};
use craft_ui::choice::Segmented;
use craft_ui::contract::explain::{Explained, Explainer, set_explainer};
use craft_ui::contract::{Bind, ColumnSpec, Entry, Props as _, Show as _, ShowCollection as _, ToggleColumn};
use craft_ui::list::{List, ListRow, ToggleCell, ToggleState};
use craft_ui::runtime::commands::{CommandState, EditCommands};
use craft_ui::tabs::{StripEnd, Tab, TabStrip};
use craft_ui::testing::{Fixture, pointer, trial};
use craft_ui::tile_grid::{ThumbnailSlider, TileZoom};
use egui::{Key, Modifiers, Pos2, Rect};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

const SPLIT: &str = "Cuts every clip under the playhead in two.";
const JOIN: &str = "Joins the two halves again.";
const OFF: &str = "Select a clip to use this.";

/// Three buttons in a row: "split" and "join" with a tooltip, "plain" with none and greyed out.
fn fixture() -> (Fixture, [Rc<Cell<Rect>>; 3], Arc<AtomicUsize>) {
    let rects: [Rc<Cell<Rect>>; 3] = std::array::from_fn(|_| Rc::new(Cell::new(Rect::NOTHING)));
    let seen = rects.clone();
    let mut fixture = Fixture::new(move |ui| {
        ui.horizontal(|ui| {
            seen[0].set(Button::new("Cut").tooltip("Razor (R)").automation_key("split").show(ui).rect);
            seen[1].set(Button::new("Glue").tooltip("Join (J)").automation_key("join").show(ui).rect);
            seen[2].set(Button::new("Lift").enabled(false).automation_key("plain").show(ui).rect);
        });
    });
    let lookups = Arc::new(AtomicUsize::new(0));
    let count = lookups.clone();
    let explainer = Explainer::new(5.0, move |control| {
        count.fetch_add(1, Ordering::Relaxed);
        match (control.key?, control.enabled) {
            ("split", _) => Some(SPLIT.to_owned()),
            ("join", _) => Some(JOIN.to_owned()),
            ("plain", false) => Some(OFF.to_owned()),
            _ => None,
        }
    });
    set_explainer(fixture.ctx(), Some(explainer));
    fixture.settle();
    (fixture, rects, lookups)
}

fn hover(fixture: &mut Fixture, at: Pos2) {
    fixture.frame(vec![pointer::moved(at)]);
    fixture.idle(1);
}

/// Lets `seconds` pass on the manual clock.
fn wait(fixture: &mut Fixture, seconds: f64) {
    fixture.advance(seconds);
    fixture.idle(3);
}

/// The painted text that holds `needle`.
fn shown(fixture: &Fixture, needle: &str) -> Option<(String, Rect)> {
    fixture.texts().iter().find(|run| run.text.contains(needle)).map(|run| (run.text.clone(), run.rect))
}

#[trial]
fn the_name_box_grows_into_one_box_with_the_explanation_in_place() {
    let (mut fixture, rects, _) = fixture();
    hover(&mut fixture, rects[0].get().center());
    wait(&mut fixture, 1.0);
    let (name, small) = shown(&fixture, "Razor").expect("the name shows after its short wait");
    assert_eq!(name, "Razor (R)", "with no explanation yet");
    wait(&mut fixture, 3.0);
    assert!(shown(&fixture, SPLIT).is_none(), "not before the wait is over");
    wait(&mut fixture, 1.5);
    let (grown, big) = shown(&fixture, SPLIT).expect("the explanation shows after its wait");
    assert_eq!(grown, format!("Razor (R)\n{SPLIT}"), "one box: the name, the explanation under it");
    assert_eq!(fixture.texts().iter().filter(|run| run.text.contains("Razor")).count(), 1, "never two boxes");
    assert!((big.min - small.min).length() < 1.5, "the box does not jump: {small:?} then {big:?}");
}

#[trial]
fn a_neighbour_shows_its_name_at_once_and_its_explanation_only_after_the_whole_wait() {
    let (mut fixture, rects, _) = fixture();
    hover(&mut fixture, rects[0].get().center());
    wait(&mut fixture, 6.0);
    hover(&mut fixture, rects[1].get().center());
    assert!(shown(&fixture, "Join (J)").is_some(), "the premise: the neighbour's name shows at once");
    assert!(shown(&fixture, JOIN).is_none(), "its explanation does not come with it");
    wait(&mut fixture, 4.0);
    assert!(shown(&fixture, JOIN).is_none(), "nor early");
    wait(&mut fixture, 1.5);
    assert!(shown(&fixture, JOIN).is_some(), "it comes after its own wait");
}

#[trial]
fn a_press_hides_the_box_until_the_pointer_leaves() {
    let (mut fixture, rects, _) = fixture();
    let at = rects[0].get().center();
    hover(&mut fixture, at);
    wait(&mut fixture, 6.0);
    assert!(shown(&fixture, SPLIT).is_some(), "the premise");
    fixture.click_at(at);
    wait(&mut fixture, 6.0);
    assert!(shown(&fixture, SPLIT).is_none() && shown(&fixture, "Razor").is_none(), "a press hides it");
}

#[trial]
fn a_greyed_out_button_with_no_name_box_explains_what_it_needs() {
    let (mut fixture, rects, _) = fixture();
    hover(&mut fixture, rects[2].get().center());
    wait(&mut fixture, 4.0);
    assert!(shown(&fixture, OFF).is_none(), "nothing before the wait");
    wait(&mut fixture, 1.5);
    assert_eq!(shown(&fixture, OFF).map(|(text, _)| text).as_deref(), Some(OFF));
}

#[trial]
fn a_focused_button_explains_itself_to_the_eyes_and_the_screen_reader() {
    let (mut fixture, _, _) = fixture();
    fixture.key(Key::Tab, Modifiers::NONE);
    fixture.idle(2);
    wait(&mut fixture, 4.0);
    assert!(shown(&fixture, SPLIT).is_none(), "the keyboard waits as long as the pointer");
    wait(&mut fixture, 1.5);
    assert!(shown(&fixture, SPLIT).is_some(), "the keyboard gets the box");
    let tree = fixture.tree();
    let button = tree.keys().into_iter().find(|key| tree.key_of(*key) == Some("split")).expect("the focused button's node");
    let description = tree.description_of(button).expect("the node has a description");
    assert!(description.contains(SPLIT), "the screen reader hears the explanation: {description}");
    fixture.key(Key::Tab, Modifiers::NONE);
    fixture.idle(2);
    wait(&mut fixture, 4.0);
    assert!(shown(&fixture, JOIN).is_none(), "the next button starts the wait again");
    wait(&mut fixture, 1.5);
    assert!(shown(&fixture, JOIN).is_some());
}

#[trial]
fn the_waiting_box_asks_for_one_repaint_and_nothing_is_looked_up_without_a_hover() {
    let (mut fixture, rects, lookups) = fixture();
    fixture.idle(3);
    assert_eq!(lookups.load(Ordering::Relaxed), 0, "nothing hovered: nothing looked up");
    hover(&mut fixture, rects[0].get().center());
    wait(&mut fixture, 1.0);
    fixture.settle();
    let delay = fixture.repaint_delay().expect("a repaint is due").as_secs_f64();
    assert!(delay > 2.0 && delay < 5.0, "one repaint when the explanation is due, not a running one: {delay}");
    wait(&mut fixture, 5.0);
    fixture.settle();
    assert!(shown(&fixture, SPLIT).is_some(), "the premise: the box has grown");
    assert!(!fixture.next_frame_asked(), "the grown box at rest asks for no frame: {:?}", fixture.repaint_delay());
}

#[trial]
fn a_part_is_explained_by_its_own_key_and_a_neighbouring_part_starts_again() {
    let entries = [Entry::new(1_u8, "Add").key("add"), Entry::new(2_u8, "Cut").key("cut")];
    let mut fixture = Fixture::new(move |ui| {
        let _ = Segmented::new("Combine", Bind::given(0_u8), &entries).automation_key("combine").show(ui);
    });
    let explainer = Explainer::new(5.0, |control| match control.key? {
        "combine.add" => Some(SPLIT.to_owned()),
        "combine.cut" => Some(JOIN.to_owned()),
        _ => None,
    });
    set_explainer(fixture.ctx(), Some(explainer));
    fixture.settle();
    let add = fixture.by_label("Add").expect("the first segment").center();
    let cut = fixture.by_label("Cut").expect("the second segment").center();
    hover(&mut fixture, add);
    wait(&mut fixture, 5.5);
    assert!(shown(&fixture, SPLIT).is_some(), "the segment's own text");
    hover(&mut fixture, cut);
    wait(&mut fixture, 4.0);
    assert!(shown(&fixture, JOIN).is_none() && shown(&fixture, SPLIT).is_none(), "the neighbour starts its wait again");
    wait(&mut fixture, 1.5);
    assert!(shown(&fixture, JOIN).is_some());
}

#[trial]
fn near_the_bottom_edge_the_box_takes_the_side_the_grown_one_fits_from_the_start() {
    let shown_at = Rc::new(Cell::new(Rect::NOTHING));
    let seen = shown_at.clone();
    let mut fixture = Fixture::new(move |ui| {
        // room for a one-line box below the button, none for the grown one
        ui.add_space(300.0 - 24.0 - 34.0);
        seen.set(Button::new("Cut").tooltip("Razor (R)").automation_key("split").show(ui).rect);
    });
    // long enough to wrap onto more lines than fit below the button
    set_explainer(fixture.ctx(), Some(Explainer::new(5.0, |_| Some([SPLIT; 4].join(" ")))));
    fixture.window(egui::vec2(400.0, 300.0)).settle();
    let button = shown_at.get();
    hover(&mut fixture, button.center());
    wait(&mut fixture, 1.0);
    let (_, small) = shown(&fixture, "Razor").expect("the name");
    // The app paints one frame when the explanation is due: the box is in its place in that one.
    fixture.advance(5.0).idle(1);
    let (_, big) = shown(&fixture, SPLIT).expect("the explanation");
    assert!(small.max.y <= button.min.y && big.max.y <= button.min.y, "above both times: {button:?} {small:?} {big:?}");
    assert!((big.max.y - small.max.y).abs() < 1.5, "it grows away from the button: {small:?} then {big:?}");
}

/// Near the end edge the explanation wraps into the room its button leaves it; a button with too little room shows its
/// name from the start where the grown box will stand.
#[trial]
fn near_the_right_edge_the_box_grows_without_moving_sideways() {
    for left in [500.0, 690.0, 850.0, 940.0] {
        let shown_at = Rc::new(Cell::new(Rect::NOTHING));
        let seen = shown_at.clone();
        let mut fixture = Fixture::new(move |ui| {
            let at = Rect::from_min_size(Pos2::new(left, 40.0), egui::vec2(50.0, 24.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(at), |ui| {
                seen.set(Button::new("Cut").tooltip("Razor (R)").automation_key("split").show(ui).rect);
            });
        });
        set_explainer(fixture.ctx(), Some(Explainer::new(5.0, |_| Some([SPLIT; 3].join(" ")))));
        fixture.window(egui::vec2(1000.0, 600.0)).settle();
        hover(&mut fixture, shown_at.get().center());
        wait(&mut fixture, 1.0);
        let (_, small) = shown(&fixture, "Razor").expect("the name");
        fixture.advance(5.0).idle(1);
        let (_, big) = shown(&fixture, SPLIT).expect("the explanation");
        assert!((big.min - small.min).length() < 1.5, "button at {left}: the box stays: {small:?} then {big:?}");
        assert!(big.max.x <= 1000.0 && big.width() < 400.0, "button at {left}: inside the window, a readable width: {big:?}");
    }
}

/// Read right to left, the box keeps its right edge near the left edge of the window.
#[trial]
fn near_the_left_edge_a_right_to_left_box_grows_without_moving_sideways() {
    for left in [10.0, 150.0, 300.0] {
        let shown_at = Rc::new(Cell::new(Rect::NOTHING));
        let seen = shown_at.clone();
        let mut fixture = Fixture::new(move |ui| {
            let at = Rect::from_min_size(Pos2::new(left, 40.0), egui::vec2(50.0, 24.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(at), |ui| {
                seen.set(Button::new("Cut").tooltip("Razor (R)").automation_key("split").show(ui).rect);
            });
        });
        set_explainer(fixture.ctx(), Some(Explainer::new(5.0, |_| Some([SPLIT; 3].join(" ")))));
        fixture.direction(craft_ui::runtime::env::Direction::Rtl).window(egui::vec2(1000.0, 600.0)).settle();
        hover(&mut fixture, shown_at.get().center());
        wait(&mut fixture, 1.0);
        let (_, small) = shown(&fixture, "Razor").expect("the name");
        fixture.advance(5.0).idle(1);
        let (_, big) = shown(&fixture, SPLIT).expect("the explanation");
        assert!((big.right_top() - small.right_top()).length() < 1.5, "button at {left}: the box stays: {small:?} then {big:?}");
        assert!(big.min.x >= 0.0, "button at {left}: inside the window: {big:?}");
    }
}

/// While the box fades out it stays what and where it was: on the side of the grown one, with the text it had.
#[trial]
fn a_box_that_fades_out_keeps_its_place_and_its_text() {
    let away = Pos2::new(390.0, 10.0);
    let long = [SPLIT; 4].join(" ");
    let near_the_bottom = |name: &'static str| {
        let shown_at = Rc::new(Cell::new(Rect::NOTHING));
        let seen = shown_at.clone();
        let mut fixture = Fixture::new(move |ui| {
            ui.add_space(300.0 - 24.0 - 34.0);
            let button = Button::new("Cut").automation_key("split");
            let button = if name.is_empty() { button } else { button.tooltip(name) };
            seen.set(button.show(ui).rect);
        });
        let text = [SPLIT; 4].join(" ");
        set_explainer(fixture.ctx(), Some(Explainer::new(5.0, move |_| Some(text.clone()))));
        fixture.window(egui::vec2(400.0, 300.0)).settle();
        hover(&mut fixture, shown_at.get().center());
        (fixture, shown_at.get())
    };
    let (mut fixture, button) = near_the_bottom("Razor (R)");
    wait(&mut fixture, 1.0);
    let (_, before) = shown(&fixture, "Razor").expect("the name");
    fixture.frame(vec![pointer::moved(away)]);
    let (_, fading) = shown(&fixture, "Razor").expect("the premise: the name fades out");
    assert!(fading.max.y <= button.min.y && (fading.min - before.min).length() < 1.5, "the name fades where it stood: {before:?} then {fading:?}");
    for (name, whole) in [("Razor (R)", format!("Razor (R)\n{long}")), ("", long.clone())] {
        let (mut fixture, _) = near_the_bottom(name);
        wait(&mut fixture, 6.0);
        let (_, before) = shown(&fixture, SPLIT).expect("the explanation");
        fixture.frame(vec![pointer::moved(away)]);
        let (text, fading) = shown(&fixture, SPLIT).expect("the explanation fades out");
        assert_eq!(text, whole, "with its whole text");
        assert!((fading.min - before.min).length() < 1.5, "where it stood: {before:?} then {fading:?}");
        fixture.advance(1.0).idle(3);
        assert!(shown(&fixture, SPLIT).is_none(), "and goes");
    }
}

const LOCK: ColumnKey = ColumnKey::new("lock");
const NAME: ColumnKey = ColumnKey::new("name");

/// Rows of which the last one's toggle is locked.
struct Rows;

impl DisplayOrder<usize> for Rows {
    fn len(&self) -> usize {
        3
    }
    fn key(&self, at: usize) -> usize {
        at
    }
}

impl ItemSource<usize> for Rows {
    fn toggle_enabled(&self, at: usize, _: &ColumnKey) -> bool {
        at != 2
    }
}

/// A list whose rows have a lock cell each, and the cells' centers.
fn cells() -> (Fixture, [Pos2; 3]) {
    let mut fixture = Fixture::new(|ui| {
        let columns = vec![ColumnSpec::toggle(LOCK, "", ToggleColumn::default()), ColumnSpec::new(NAME, "", ColumnWidth::fill(1.0))];
        let _ = List::new("Tracks").columns(columns).show_items(ui, &Rows, &mut |at, icx| {
            ListRow::new(format!("Track {at}"))
                .cells(icx.cells())
                .toggle(ToggleCell::check(LOCK, ToggleState::Off, "Lock {row}"))
                .automation_key(format!("row.{at}"))
        });
    });
    let explainer = Explainer::new(5.0, |control| match (control.key?, control.enabled) {
        ("row.0.lock", true) => Some(SPLIT.to_owned()),
        ("row.1.lock", true) => Some(JOIN.to_owned()),
        ("row.2.lock", false) => Some(OFF.to_owned()),
        _ => None,
    });
    set_explainer(fixture.ctx(), Some(explainer));
    fixture.settle();
    let at = std::array::from_fn(|at| fixture.by_label(&format!("Lock Track {at}")).expect("the lock cell").center());
    (fixture, at)
}

#[trial]
fn a_toggle_cell_of_a_row_is_explained_by_its_own_key() {
    let (mut fixture, at) = cells();
    hover(&mut fixture, at[0]);
    wait(&mut fixture, 5.5);
    assert!(shown(&fixture, SPLIT).is_some(), "the cell's text");
    hover(&mut fixture, at[1]);
    wait(&mut fixture, 4.0);
    assert!(shown(&fixture, JOIN).is_none(), "the next row's cell starts the wait again");
    wait(&mut fixture, 1.5);
    assert!(shown(&fixture, JOIN).is_some());
    hover(&mut fixture, at[2]);
    wait(&mut fixture, 5.5);
    assert!(shown(&fixture, OFF).is_some(), "a locked cell says what it needs");
}

#[trial]
fn a_press_on_a_toggle_cell_hides_its_explanation_until_the_pointer_leaves() {
    for rest in [6.0, 1.0] {
        let (mut fixture, at) = cells();
        hover(&mut fixture, at[0]);
        wait(&mut fixture, rest);
        assert_eq!(shown(&fixture, SPLIT).is_some(), rest > 5.0, "the premise");
        fixture.click_at(at[0]);
        wait(&mut fixture, 0.5);
        assert!(shown(&fixture, SPLIT).is_none(), "a press after {rest} s hides it, the release does not bring it back");
        wait(&mut fixture, 6.0);
        assert!(shown(&fixture, SPLIT).is_none(), "nor does the time");
        hover(&mut fixture, at[1]);
        wait(&mut fixture, 5.5);
        assert!(shown(&fixture, JOIN).is_some(), "the cell of another row was not pressed");
        hover(&mut fixture, at[0]);
        wait(&mut fixture, 5.5);
        assert!(shown(&fixture, SPLIT).is_some(), "the pointer came back");
    }
}

/// A text that says whether its control is taken for one that can be used.
fn by_state(control: &Explained<'_>) -> Option<String> {
    control.key.map(|key| format!("{key} {}", if control.enabled { "works" } else { "needs a clip" }))
}

#[trial]
fn a_greyed_out_part_of_a_usable_component_says_what_it_needs() {
    let mut fixture = Fixture::new(|ui| {
        let usable = BarItem::new(EditCommands::Undo).automation_key("undo");
        let grey = BarItem::new(EditCommands::Cut).automation_key("cut").enabled(false);
        let _ = BarItems::new(vec![usable, grey]).show(ui);
        let entries = [Entry::new(1_u8, "Add").key("add"), Entry::new(2_u8, "Merge").key("merge").enabled(false)];
        let _ = Segmented::new("Combine", Bind::given(0_u8), &entries).automation_key("combine").show(ui);
    });
    set_explainer(fixture.ctx(), Some(Explainer::new(5.0, by_state)));
    fixture.command_state(EditCommands::Undo, CommandState::new());
    fixture.settle();
    for (label, text) in [("Undo", "undo works"), ("Cut", "cut needs a clip"), ("Add", "combine.add works"), ("Merge", "combine.merge needs a clip")]
    {
        let at = fixture.by_label(label).expect("the button").center();
        hover(&mut fixture, at);
        wait(&mut fixture, 5.5);
        assert!(shown(&fixture, text).is_some(), "{label}: {:?}", fixture.texts().iter().map(|run| &run.text).collect::<Vec<_>>());
    }
}

/// Tabs of which the last one is greyed out.
fn tabs() -> Fixture {
    let mut fixture = Fixture::new(|ui| {
        let keys = [0_usize, 1, 2];
        let source = craft_behavior::keyed(&keys, |key: &usize| *key);
        let _ = TabStrip::new("Pages").shown(0).show_items(ui, &source, &mut |key, _| {
            Tab::new(["Import", "Edit", "Export"][*key]).closable(*key == 1).automation_key(format!("tab.{key}")).enabled(*key != 2)
        });
    });
    set_explainer(
        fixture.ctx(),
        Some(Explainer::new(5.0, |control| by_state(control).filter(|_| control.key.is_some_and(|key| !key.ends_with(".close"))))),
    );
    fixture.settle();
    fixture
}

#[trial]
fn a_tab_is_explained_by_its_own_key_and_its_close_button_is_not_the_tab() {
    let mut fixture = tabs();
    for (label, text) in [("Import", "tab.0 works"), ("Edit", "tab.1 works"), ("Export", "tab.2 needs a clip")] {
        let tab = fixture.by_label(label).expect("the tab").center();
        hover(&mut fixture, tab);
        wait(&mut fixture, 4.0);
        assert!(shown(&fixture, text).is_none(), "{label}: not before its own wait");
        wait(&mut fixture, 1.5);
        assert!(shown(&fixture, text).is_some(), "{label}: {:?}", fixture.texts().iter().map(|run| &run.text).collect::<Vec<_>>());
    }
    let import = fixture.by_label("Import").expect("the tab").center();
    hover(&mut fixture, import);
    wait(&mut fixture, 6.0);
    fixture.click_at(import);
    wait(&mut fixture, 6.0);
    assert!(shown(&fixture, "tab.0 works").is_none(), "a press on the tab hides it until the pointer leaves");
    let tree = fixture.tree();
    let close = tree.keys().into_iter().find(|key| tree.key_of(*key) == Some("tab.1.close")).expect("the close button");
    let at = tree.bounds_of(close).expect("its bounds").center();
    hover(&mut fixture, at);
    wait(&mut fixture, 5.5);
    assert!(shown(&fixture, "works").is_none(), "the close button does not do what the tab does");
}

#[trial]
fn the_tab_the_keyboard_is_on_is_explained() {
    let mut fixture = tabs();
    let describes = |fixture: &Fixture, key: &str, text: &str| {
        let tree = fixture.tree();
        let node = tree.keys().into_iter().find(|node| tree.key_of(*node) == Some(key)).expect("the tab's node");
        tree.description_of(node).is_some_and(|description| description.contains(text))
    };
    assert!(!describes(&fixture, "tab.0", "tab.0 works"), "nothing is said of a tab the keyboard is not on");
    fixture.key(Key::Tab, Modifiers::NONE).idle(2);
    assert!(describes(&fixture, "tab.0", "tab.0 works"), "the screen reader hears it");
    wait(&mut fixture, 4.0);
    assert!(shown(&fixture, "tab.0 works").is_none(), "after the same wait");
    wait(&mut fixture, 1.5);
    assert!(shown(&fixture, "tab.0 works").is_some(), "the eyes see it");
}

/// The screen reader hears the explanation of the part the keyboard is on.
#[trial]
fn the_segment_the_keyboard_is_on_has_its_explanation_as_description() {
    let mut fixture = Fixture::new(|ui| {
        let entries = [Entry::new(1_u8, "Add").key("add"), Entry::new(2_u8, "Merge").key("merge")];
        let _ = Segmented::new("Combine", Bind::given(1_u8), &entries).automation_key("combine").show(ui);
    });
    set_explainer(fixture.ctx(), Some(Explainer::new(5.0, by_state)));
    fixture.settle();
    fixture.key(Key::Tab, Modifiers::NONE).idle(2);
    let tree = fixture.tree();
    let said = |label: &str| tree.description_of(fixture.by_label(label).expect("the segment").node).map(str::to_owned).unwrap_or_default();
    assert!(said("Add").contains("combine.add works"), "{}", said("Add"));
    assert!(!said("Merge").contains("combine.merge"), "only the one in focus: {}", said("Merge"));
}

/// A part with an action and a name of its own is not explained as the control around it.
#[trial]
fn a_part_with_its_own_action_does_not_borrow_the_components_explanation() {
    let mut fixture = Fixture::new(|ui| {
        let entries = [Entry::new(1_u8, "Keep text only")];
        let _ = SplitButton::new("Paste", &entries).arrow_label("Paste options").automation_key("paste").show(ui);
    });
    set_explainer(fixture.ctx(), Some(Explainer::new(5.0, by_state)));
    fixture.settle();
    let whole = fixture.by_label("Paste").expect("the button").rect;
    let arrow = fixture.by_label("Paste options").expect("the arrow").center();
    hover(&mut fixture, arrow);
    wait(&mut fixture, 5.5);
    assert!(shown(&fixture, "Paste options").is_some(), "the premise: the arrow shows its name");
    assert!(shown(&fixture, "paste works").is_none(), "the arrow opens a menu, it does not paste");
    hover(&mut fixture, Pos2::new(whole.left() + 6.0, whole.center().y));
    wait(&mut fixture, 5.5);
    assert!(shown(&fixture, "paste works").is_some(), "the button itself");
}

/// A press that comes with the pointer: the app is not asked for a text the press keeps hidden.
#[trial]
fn a_press_on_arrival_asks_for_no_text_and_shows_none() {
    let (mut fixture, rects, lookups) = fixture();
    let at = rects[0].get().center();
    fixture.frame(vec![pointer::moved(at), pointer::press(at)]).idle(2);
    fixture.frame(vec![pointer::release(at)]).idle(1);
    wait(&mut fixture, 6.0);
    assert_eq!(lookups.load(Ordering::Relaxed), 0, "nothing was looked up");
    assert!(shown(&fixture, SPLIT).is_none());
    hover(&mut fixture, rects[1].get().center());
    hover(&mut fixture, at);
    wait(&mut fixture, 5.5);
    assert!(shown(&fixture, SPLIT).is_some(), "the pointer came back");
}

/// The center of the node keyed `key`.
fn keyed(fixture: &Fixture, key: &str) -> Pos2 {
    let tree = fixture.tree();
    let node = tree.keys().into_iter().find(|node| tree.key_of(*node) == Some(key)).unwrap_or_else(|| panic!("no node keyed {key}"));
    tree.bounds_of(node).expect("its bounds").center()
}

/// The keyboard on a tab, the pointer on the strip's overflow button: the button under the pointer is explained. The
/// tab is again once the pointer is gone, and not while the keyboard is on an end item of the strip.
#[trial]
fn the_strips_own_button_under_the_pointer_comes_before_the_tab_the_keyboard_is_on() {
    let mut fixture = Fixture::new(|ui| {
        let keys: Vec<usize> = (0..12).collect();
        let source = craft_behavior::keyed(&keys, |key: &usize| *key);
        let ends = [StripEnd::command("Share", IconId::new("link").into(), EditCommands::Copy)];
        let _ = TabStrip::new("Pages")
            .shown(0)
            .automation_key("pages")
            .trailing(&ends)
            .show_items(ui, &source, &mut |key, _| Tab::new(format!("Document {key}")).automation_key(format!("tab.{key}")));
    });
    set_explainer(fixture.ctx(), Some(Explainer::new(5.0, by_state)));
    fixture.command_state(EditCommands::Copy, CommandState::new());
    fixture.room(egui::vec2(400.0, 80.0)).settle();
    fixture.key(Key::Tab, Modifiers::NONE).idle(2);
    wait(&mut fixture, 5.5);
    assert!(shown(&fixture, "tab.0 works").is_some(), "the premise: the keyboard is on the tab");
    let more = keyed(&fixture, "pages.more");
    hover(&mut fixture, more);
    wait(&mut fixture, 4.0);
    assert!(shown(&fixture, "works").is_none(), "the button starts its own wait");
    wait(&mut fixture, 1.5);
    assert!(shown(&fixture, "pages.more works").is_some(), "the button under the pointer");
    hover(&mut fixture, Pos2::new(200.0, 700.0));
    wait(&mut fixture, 5.5);
    assert!(shown(&fixture, "tab.0 works").is_some(), "the keyboard is still on the tab");
    fixture.key(Key::Tab, Modifiers::NONE).idle(2);
    wait(&mut fixture, 5.5);
    assert!(shown(&fixture, "tab.0 works").is_none(), "the keyboard is on the end item, not on the tab");
}

/// A press on a part of a tab hides the part's explanation until the pointer leaves it, before the text showed and after.
#[trial]
fn a_press_on_a_tabs_close_button_hides_its_explanation_until_the_pointer_leaves() {
    for rest in [6.0, 1.0] {
        let mut fixture = tabs();
        set_explainer(fixture.ctx(), Some(Explainer::new(5.0, by_state)));
        fixture.settle();
        let close = keyed(&fixture, "tab.1.close");
        hover(&mut fixture, close);
        wait(&mut fixture, rest);
        assert_eq!(shown(&fixture, "tab.1.close works").is_some(), rest > 5.0, "the premise");
        fixture.click_at(close);
        wait(&mut fixture, 6.0);
        assert!(shown(&fixture, "works").is_none(), "pressed after {rest} s: nothing until the pointer leaves");
        let other = fixture.by_label("Import").expect("another tab").center();
        hover(&mut fixture, other);
        hover(&mut fixture, close);
        wait(&mut fixture, 5.5);
        assert!(shown(&fixture, "tab.1.close works").is_some(), "the pointer came back");
    }
}

/// A click that greys out its own button hides the explanation all the same: the pointer has not left. Also when the
/// press came with the pointer, and when the app had no text for the button while it could be used.
#[trial]
fn a_button_that_greys_out_on_its_click_stays_silent_until_the_pointer_leaves() {
    for (on_arrival, always) in [(true, true), (false, true), (false, false)] {
        let usable = Rc::new(Cell::new(true));
        let rect = Rc::new(Cell::new(Rect::NOTHING));
        let (state, seen) = (usable.clone(), rect.clone());
        let mut fixture = Fixture::new(move |ui| {
            let button = Button::new("Lift").enabled(state.get()).automation_key("lift").show(ui);
            seen.set(button.rect);
            if craft_ui::contract::clicked(&button) {
                state.set(false);
            }
        });
        let text = move |control: &Explained<'_>| (always || !control.enabled).then(|| OFF.to_owned());
        set_explainer(fixture.ctx(), Some(Explainer::new(5.0, text)));
        fixture.settle();
        let at = rect.get().center();
        if on_arrival {
            fixture.frame(vec![pointer::moved(at), pointer::press(at)]).idle(2);
            fixture.frame(vec![pointer::release(at)]).idle(1);
        } else {
            hover(&mut fixture, at);
            wait(&mut fixture, 1.0);
            fixture.click_at(at);
        }
        wait(&mut fixture, 6.0);
        assert!(!usable.get(), "the premise: the click greyed the button out");
        assert!(shown(&fixture, OFF).is_none(), "on arrival {on_arrival}, always a text {always}: the pointer never left");
        hover(&mut fixture, Pos2::new(at.x, at.y + 300.0));
        hover(&mut fixture, at);
        wait(&mut fixture, 5.5);
        assert!(shown(&fixture, OFF).is_some(), "the pointer came back");
    }
}

/// A row with no switch in the lock column has none to explain there: the row itself is.
#[trial]
fn the_empty_spot_of_a_row_without_a_switch_explains_the_row() {
    let mut fixture = Fixture::new(|ui| {
        let columns = vec![ColumnSpec::toggle(LOCK, "", ToggleColumn::default()), ColumnSpec::new(NAME, "", ColumnWidth::fill(1.0))];
        let _ = List::new("Tracks").columns(columns).show_items(ui, &Rows, &mut |at, icx| {
            let row = ListRow::new(format!("Track {at}")).cells(icx.cells()).automation_key(format!("row.{at}"));
            if *at == 1 { row } else { row.toggle(ToggleCell::check(LOCK, ToggleState::Off, "Lock {row}")) }
        });
    });
    set_explainer(fixture.ctx(), Some(Explainer::new(5.0, by_state)));
    fixture.settle();
    let switch = fixture.by_label("Lock Track 0").expect("the switch of the first row").center();
    let row = keyed(&fixture, "row.1");
    hover(&mut fixture, Pos2::new(switch.x, row.y));
    wait(&mut fixture, 5.5);
    assert!(shown(&fixture, "row.1.lock").is_none(), "there is no such switch");
    assert!(shown(&fixture, "row.1 works").is_some(), "the row under the pointer");
}

/// The step buttons at the ends of a thumbnail slider are controls of their own, a greyed-out one too.
#[trial]
fn the_step_buttons_of_a_thumbnail_slider_are_explained_by_their_own_keys() {
    let mut fixture = Fixture::new(|ui| {
        let smallest = TileZoom::LADDER[0];
        let _ = ThumbnailSlider::new("Thumbnail size", Bind::given(smallest), TileZoom::Ladder).automation_key("size").show(ui);
    });
    set_explainer(fixture.ctx(), Some(Explainer::new(5.0, by_state)));
    fixture.settle();
    for (label, text) in [("Smaller Thumbnails", "size.smaller needs a clip"), ("Larger Thumbnails", "size.larger works")] {
        let at = fixture.by_label(label).expect("the step button").center();
        hover(&mut fixture, at);
        wait(&mut fixture, 5.5);
        assert!(shown(&fixture, text).is_some(), "{label}: {:?}", fixture.texts().iter().map(|run| &run.text).collect::<Vec<_>>());
    }
}

/// The overflow button of a strip of items is keyed under the strip, as a tab strip's is.
#[trial]
fn the_overflow_button_of_a_strip_of_items_is_explained_by_its_own_key() {
    let mut fixture = Fixture::new(|ui| {
        let items = [EditCommands::Undo, EditCommands::Redo, EditCommands::Cut, EditCommands::Copy, EditCommands::Paste];
        let items = items.into_iter().enumerate().map(|(at, command)| BarItem::new(command).section(at as u16)).collect();
        let _ = BarItems::new(items).automation_key("tools").show(ui);
    });
    set_explainer(fixture.ctx(), Some(Explainer::new(5.0, by_state)));
    fixture.room(egui::vec2(100.0, 80.0)).settle();
    let more = fixture.by_label("More").expect("the premise: some items moved into More").center();
    hover(&mut fixture, more);
    wait(&mut fixture, 5.5);
    assert!(shown(&fixture, "tools.more works").is_some());
}

/// A setting that went wrong neither shows a box at once nor asks for a frame at no time at all.
#[trial]
fn a_wait_out_of_range_is_brought_into_it() {
    let wait = |seconds: f64| Explainer::new(seconds, |_| None).wait();
    let longest = wait(f64::INFINITY);
    assert!(longest.is_finite() && longest > wait(10.0), "{longest}");
    assert!((wait(f64::MAX) - longest).abs() < f64::EPSILON && (wait(f64::NAN) - longest).abs() < f64::EPSILON);
    assert!(wait(-1.0).abs() < f64::EPSILON && wait(f64::NEG_INFINITY).abs() < f64::EPSILON);
}
