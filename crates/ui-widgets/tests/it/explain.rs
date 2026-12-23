//! An app's explanation of a control (`contract::explain`) joins its tooltip box after a longer rest.

use craft_ui::buttons::Button;
use craft_ui::choice::Segmented;
use craft_ui::contract::Show as _;
use craft_ui::contract::explain::{Explainer, set_explainer};
use craft_ui::contract::{Bind, Entry, Props as _};
use craft_ui::testing::{Fixture, pointer, trial};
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
    wait(&mut fixture, 6.0);
    assert!(shown(&fixture, SPLIT).is_some(), "the keyboard gets the box");
    let tree = fixture.tree();
    let button = tree.keys().into_iter().find(|key| tree.key_of(*key) == Some("split")).expect("the focused button's node");
    let description = tree.description_of(button).expect("the node has a description");
    assert!(description.contains(SPLIT), "the screen reader hears the explanation: {description}");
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
    wait(&mut fixture, 5.0);
    let (_, big) = shown(&fixture, SPLIT).expect("the explanation");
    assert!(small.max.y <= button.min.y && big.max.y <= button.min.y, "above both times: {button:?} {small:?} {big:?}");
    assert!((big.max.y - small.max.y).abs() < 1.5, "it grows away from the button: {small:?} then {big:?}");
}
