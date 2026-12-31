//! The keys after a clip was handled with the mouse in the Timeline.

use egui::{Key, Modifiers, pos2};
use serde_json::json;

use crate::support::{Drive, Launch, builder, demo_session, driver};

driver!(Driver);

impl Driver {
    fn rect_of(&mut self, id: &str) -> [f32; 4] {
        self.element(id).unwrap_or_else(|| panic!("no element {id}"))
    }
    fn centre(&mut self, id: &str) -> egui::Pos2 {
        let r = self.rect_of(id);
        pos2(r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)
    }
    fn mouse_click(&mut self, at: egui::Pos2) {
        self.harness.input_mut().events.push(egui::Event::PointerMoved(at));
        self.frames(1);
        for pressed in [true, false] {
            self.harness.input_mut().events.push(button(at, pressed, Modifiers::NONE));
            self.frames(1);
        }
        self.frames(4);
    }
    fn press_key(&mut self, key: Key) {
        for pressed in [true, false] {
            self.harness.input_mut().events.push(egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE });
            self.frames(1);
        }
        self.frames(3);
    }
    /// The demo with the playhead inside its first clips, in a window wide enough to drag them.
    fn inside_the_demo() -> Self {
        let mut session = demo_session();
        let time = session.active_sequence().unwrap().settings.frame_rate.tick_of(48).0;
        session.execute("playhead.set", json!({"time": time})).unwrap();
        let mut d = Driver::open(session, builder().with_size(egui::vec2(1600.0, 980.0)));
        d.frames(4);
        d
    }
    fn playhead(&self) -> i64 {
        self.harness.state().session.playhead().0
    }
}

fn button(pos: egui::Pos2, pressed: bool, modifiers: Modifiers) -> egui::Event {
    egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers }
}

/// The first clip on V1.
fn first_v1_clip(d: &Driver) -> u64 {
    d.harness.state().session.active_sequence().unwrap().video_tracks[0].items[0].id.0
}

/// Every way of handling a clip with the mouse hands the keys back: the arrows step the playhead afterwards, whether or
/// not the gesture changed which clips are selected.
#[test]
fn the_arrows_step_the_playhead_after_a_clip_is_handled() {
    let mut stuck = Vec::new();
    for (case, selected, held, near_end, by, escape) in [
        ("an unselected clip dragged", false, Modifiers::NONE, false, 60.0, false),
        ("a selected clip dragged", true, Modifiers::NONE, false, 60.0, false),
        ("a selected clip dragged with Option", true, Modifiers::ALT, false, 60.0, false),
        ("a selected clip's drag called off", true, Modifiers::NONE, false, 60.0, true),
        ("a selected clip clicked again", true, Modifiers::NONE, false, 0.0, false),
        ("an unselected clip trimmed", false, Modifiers::NONE, true, -40.0, false),
        ("a selected clip trimmed", true, Modifiers::NONE, true, -40.0, false),
    ] {
        let mut d = Driver::inside_the_demo();
        d.harness.state_mut().session.execute("sequence.snap", json!({"on": false})).unwrap();
        let frame = d.harness.state().session.active_sequence().unwrap().settings.frame_rate.frame_duration().0;
        let key = format!("timeline.clip.{}", first_v1_clip(&d));
        if selected {
            let at = d.centre(&key);
            d.mouse_click(at);
            // past the time a second press counts as a double-click
            d.frames(40);
        }
        let rect = d.rect_of(&key);
        let from = pos2(rect[0] + if near_end { rect[2] - 3.0 } else { rect[2] / 2.0 }, rect[1] + rect[3] / 2.0);
        let clips = |d: &Driver| {
            let q = d.harness.state().session.active_sequence().unwrap();
            q.video_tracks[0].items.iter().map(|i| (i.id.0, i.start.0, i.duration.0)).collect::<Vec<_>>()
        };
        let before = clips(&d);
        let send = |d: &mut Driver, event| {
            d.harness.input_mut().events.push(event);
            d.frames(1);
        };
        send(&mut d, egui::Event::ModifiersChanged(held));
        send(&mut d, egui::Event::PointerMoved(from));
        send(&mut d, button(from, true, held));
        let to = from + egui::vec2(by, 0.0);
        for k in 1..=12 {
            send(&mut d, egui::Event::PointerMoved(from.lerp(to, k as f32 / 12.0)));
        }
        if escape {
            d.press_key(Key::Escape);
        }
        send(&mut d, button(to, false, held));
        send(&mut d, egui::Event::ModifiersChanged(Modifiers::NONE));
        d.frames(4);
        assert_eq!(clips(&d) != before, by != 0.0 && !escape, "premise, {case}: the gesture edits the track");
        let playhead = d.playhead();
        d.press_key(Key::ArrowRight);
        if d.playhead() != playhead + frame {
            stuck.push((case, d.playhead() - playhead, d.harness.ctx.memory(|m| m.focused())));
        }
    }
    assert!(stuck.is_empty(), "the arrow does not step the playhead one frame after: {stuck:#?}");
}
