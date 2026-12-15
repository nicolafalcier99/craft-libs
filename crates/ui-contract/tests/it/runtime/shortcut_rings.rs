//! A key press that runs a command is no keyboard navigation: it leaves the focus ring as it was. A person who clicks
//! a control and then presses a shortcut (Space to play in a video editor) sees no ring come up on the control they
//! clicked; a person who walks the window by keyboard keeps theirs. A key that runs no command still shows the ring.

use craft_behavior::Sense;
use craft_ui::contract::Show as _;
use craft_ui::runtime::commands::{AppCatalog, Binding, CommandDef, CommandInput, Scope};
use craft_ui::runtime::focus::{FocusTarget, request};
use craft_ui::runtime::frame::take_output;
use craft_ui::testing::focus::{focus_visible, is_focused};
use craft_ui::testing::input::key_press;
use craft_ui::testing::pointer::click;
use craft_ui::testing::{Frames, trial};
use craft_ui_test_kit::contract::{Probe, Seen};
use egui::{Event, Id, Key, Modifiers, Ui, Vec2};
use std::cell::RefCell;

/// The app's command on F7.
const PLAY: &str = "ringTrial.play";

/// How focus came to the control before the key.
#[derive(Clone, Copy)]
enum Arrival {
    /// A click on it: the ring is hidden.
    Click,
    /// A focus request and a key that runs nothing: the ring shows.
    Keys,
}

/// The control takes the focus as `arrival` says, then `key` is pressed and released: the commands the press fired,
/// and whether the control's ring shows afterwards.
fn ring_after(arrival: Arrival, key: Key) -> (Vec<String>, bool) {
    let Ok(binding) = Binding::parse("F7") else { return (vec!["the trial's chord does not parse".to_owned()], false) };
    let Ok(catalog) = AppCatalog::new(vec![CommandDef::new(PLAY, "Play", Scope::app()).with_default(binding)], 1) else {
        return (vec!["the trial's catalog is refused".to_owned()], false);
    };
    let seen = RefCell::new(Seen::default());
    let mut show = |ui: &mut Ui| {
        Probe::new(&seen).size(Vec2::new(120.0, 60.0)).sense(Sense::CLICK | Sense::FOCUS | Sense::TAKE_FOCUS).show(ui);
    };
    let mut frames = Frames::new();
    frames.commands(CommandInput::new().catalog(catalog));
    frames.idle(4, &mut show);
    let id: Id = seen.borrow().id.expect("the control showed");
    let release = |key| Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE };
    match arrival {
        Arrival::Click => {
            let at = seen.borrow().rect.center();
            click(&mut frames, at, &mut show);
        }
        Arrival::Keys => {
            request(&frames.ctx, FocusTarget::Id(id));
            frames.idle(2, &mut show);
            frames.frame(vec![key_press(Key::F9, Modifiers::NONE)], &mut show);
            frames.frame(vec![release(Key::F9)], &mut show);
        }
    }
    frames.idle(2, &mut show);
    assert!(is_focused(&frames.ctx, id), "the control has the focus");
    take_output(&frames.ctx);
    frames.frame(vec![key_press(key, Modifiers::NONE)], &mut show);
    let fired = take_output(&frames.ctx).fired.into_iter().map(|fired| fired.command.id).collect();
    frames.frame(vec![release(key)], &mut show);
    frames.idle(2, &mut show);
    (fired, focus_visible(&frames.ctx, id))
}

/// A click hides the ring, and a shortcut pressed after it leaves it hidden.
#[trial]
fn a_shortcut_after_a_click_shows_no_ring() {
    assert_eq!(ring_after(Arrival::Click, Key::F7), (vec![PLAY.to_owned()], false), "the shortcut ran and no ring came up");
}

/// A key that runs no command is keyboard use: the ring shows, as before.
#[trial]
fn a_key_that_runs_nothing_shows_the_ring() {
    assert_eq!(ring_after(Arrival::Click, Key::F8), (Vec::new(), true), "a key no command took shows the ring");
}

/// A shortcut hides nothing: a ring that shows stays.
#[trial]
fn a_shortcut_keeps_a_ring_that_shows() {
    assert_eq!(ring_after(Arrival::Keys, Key::F7), (vec![PLAY.to_owned()], true), "the ring of a keyboard user stays through a shortcut");
}
