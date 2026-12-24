//! The value line a clip lane hosts: level drags, keys, and how its presses rank against the clip under it.

use std::cell::RefCell;
use std::rc::Rc;

use craft_behavior::{CancelReason, Cursor, CursorBadge, CursorIcon, EditEvent, Mixed, PaintedCursor, SelectionChange};
use craft_theme::{Contrast, Mode, ThemeId};
use craft_timeline::ui::{ClipFace, ContextTarget, LineKey, LineOwner, Timeline, TimelineEdit, TimelineTool, TransitionInfo, ValueLineEdit};
use craft_timeline::{
    ClipId, ClipInfo, FrameRate, Tick, TimeFormat, TimeRange, TimeView, TimelineModel, TrackId, TrackInfo, TrackKind, ValueKey, ValueLineInfo,
};
use craft_ui::primitives::ToolIcon;
use craft_ui::testing::{Fixture, pointer, trial};
use egui::{Color32, Key, Modifiers, Pos2, Rect, Shape, pos2, vec2};

const POINTS_PER_SECOND: f64 = 40.0;
const A1: TrackId = TrackId(1);
const ALPHA: ClipId = ClipId(1);
/// The clip runs from 2 s to 6 s; its line sits at half height, with keys at 3 s and 5 s.
const CLIP_START: f64 = 2.0;
const CLIP_END: f64 = 6.0;
const LEVEL: f32 = 0.5;

fn seconds(at: f64) -> Tick {
    Tick::from_seconds_f64(at)
}

struct Model {
    view: TimeView,
    selection: Vec<ClipId>,
    keys: Vec<ValueKey>,
    points: Vec<(Tick, f32)>,
    /// The line is A1's track line instead of the clip's.
    on_track: bool,
    /// A1's height, when not the default.
    height: Option<f32>,
    locked: bool,
    /// The host gives the clip no line.
    no_line: bool,
    /// What the host says about how much time a key may cover before the keys hide; `None`: it says nothing.
    key_cover: Option<Option<f32>>,
    /// The host's words for the clip line's level, when it gives them.
    text: Option<String>,
    /// The grid A1's drags land on in place of the frames ([`TimelineModel::edit_grid`]): its audio samples.
    grid: Option<FrameRate>,
    /// The host gives Shift on the clip line's keys a meaning of its own.
    shift_taken: bool,
    /// A second clip, without a line, lies on the first over this time: a drag's preview carried it there.
    over: Option<(f64, f64)>,
    /// A third clip, without a line, listed after the second, over this time.
    next: Option<(f64, f64)>,
    /// The host moves the selected keys together.
    together: bool,
    /// The keys the clip line says its trim hides before the start and past the end.
    hidden: (u32, u32),
    /// The clip's name, where not "alpha".
    long_name: Option<String>,
    /// The transitions of the clip's track.
    transitions: Vec<TransitionInfo>,
    /// What kind of track A1 is.
    kind: TrackKind,
}

impl Model {
    /// The line through the clip's ends and its keys, flat at the level.
    fn redraw(&mut self) {
        self.keys.sort_by_key(|key| key.at);
        self.points = std::iter::once((seconds(CLIP_START), LEVEL))
            .chain(self.keys.iter().map(|key| (key.at, key.position)))
            .chain(std::iter::once((seconds(CLIP_END), LEVEL)))
            .collect();
    }
}

impl TimelineModel for Model {
    fn duration(&self) -> Tick {
        seconds(60.0)
    }

    fn format(&self) -> TimeFormat {
        TimeFormat::timecode(FrameRate::FPS_24)
    }

    fn playhead(&self) -> Tick {
        Tick::ZERO
    }

    fn view(&mut self) -> &mut TimeView {
        &mut self.view
    }

    fn tracks(&self) -> Vec<TrackInfo<'_>> {
        vec![TrackInfo {
            id: A1,
            kind: self.kind,
            name: "A1",
            height: self.height,
            depth: 0,
            label: None,
            locked: Some(self.locked),
            targeted: None,
            sync_lock: None,
            enabled: None,
            muted: None,
            solo: None,
            source_patch: None,
            actions: &[],
            detail: None,
        }]
    }

    fn clips(&self, track: TrackId, visible: TimeRange) -> Vec<ClipInfo<'_>> {
        let range = TimeRange::from_bounds(seconds(CLIP_START), seconds(CLIP_END));
        if track != A1 || !range.overlaps(&visible) {
            return Vec::new();
        }
        let clip = |id, name, range| ClipInfo { id, track: A1, range, name, label: None, enabled: true, source: None, ..Default::default() };
        let over = self.over.map(|(start, end)| clip(ClipId(2), "beta", TimeRange::from_bounds(seconds(start), seconds(end))));
        let next = self.next.map(|(start, end)| clip(ClipId(3), "gamma", TimeRange::from_bounds(seconds(start), seconds(end))));
        std::iter::once(clip(ALPHA, self.long_name.as_deref().unwrap_or("alpha"), range)).chain(over).chain(next).collect()
    }

    fn transitions(&self, track: TrackId, _: TimeRange) -> Vec<TransitionInfo> {
        if track == A1 { self.transitions.clone() } else { Vec::new() }
    }

    fn selection(&self) -> &[ClipId] {
        &self.selection
    }

    fn clip_line(&self, clip: ClipId) -> Option<ValueLineInfo<'_>> {
        (clip == ALPHA && !self.on_track && !self.no_line).then(|| {
            let line = ValueLineInfo::new(&self.points, &self.keys, "timeline.clip.1.volume").name("Volume");
            let line = match self.text.as_deref() {
                Some(text) => line.text(text),
                None => line,
            };
            let line = line.shift_locks_axis(!self.shift_taken).moves_selected(self.together).hidden_keys(self.hidden.0, self.hidden.1);
            self.key_cover.map_or(line.clone(), |cover| line.keys_hide_past(cover))
        })
    }

    fn track_line(&self, track: TrackId) -> Option<ValueLineInfo<'_>> {
        (track == A1 && self.on_track).then(|| ValueLineInfo::new(&self.points, &self.keys, "timeline.track.1.volume").name("Track volume"))
    }

    fn clip_hidden_keys(&self, clip: ClipId) -> (u32, u32) {
        if clip == ALPHA && self.no_line { self.hidden } else { (0, 0) }
    }

    fn selected_line_keys(&self) -> Vec<LineKey> {
        self.keys.iter().filter(|key| key.selected).map(|key| LineKey::new(LineOwner::Clip(ALPHA), key.at)).collect()
    }

    fn edit_grid(&self, track: TrackId) -> Option<FrameRate> {
        self.grid.filter(|_| track == A1)
    }
}

#[derive(Default)]
struct Seen {
    edits: Vec<TimelineEdit>,
    tool: TimelineTool,
    /// The face of each clip the content painter was given.
    faces: Rc<RefCell<Vec<ClipFace>>>,
    /// The row height under which the panel's rows are small.
    compact_below: f32,
    /// Every pass of a frame runs twice: the second pass gets none of the frame's input.
    twice: bool,
}

fn panel() -> (Fixture, Rc<RefCell<Model>>, Rc<RefCell<Seen>>) {
    panel_at(TimeView::new(Tick::ZERO, POINTS_PER_SECOND))
}

fn panel_at(view: TimeView) -> (Fixture, Rc<RefCell<Model>>, Rc<RefCell<Seen>>) {
    let mut model = Model {
        view,
        selection: Vec::new(),
        keys: vec![ValueKey::new(seconds(3.0), LEVEL), ValueKey::new(seconds(5.0), LEVEL)],
        points: Vec::new(),
        on_track: false,
        height: None,
        locked: false,
        no_line: false,
        key_cover: None,
        text: None,
        grid: None,
        shift_taken: false,
        over: None,
        next: None,
        together: false,
        hidden: (0, 0),
        long_name: None,
        transitions: Vec::new(),
        kind: TrackKind::Audio,
    };
    model.redraw();
    let model = Rc::new(RefCell::new(model));
    let seen = Rc::new(RefCell::new(Seen::default()));
    let (shown_model, shown_seen) = (model.clone(), seen.clone());
    let mut fixture = Fixture::new(move |ui| {
        let (mut model, mut seen) = (shown_model.borrow_mut(), shown_seen.borrow_mut());
        if seen.twice && ui.ctx().current_pass_index() == 0 {
            ui.ctx().request_discard("the frame runs twice");
        }
        let faces = seen.faces.clone();
        let out = Timeline::new("Timeline", &mut *model)
            .tool(seen.tool)
            .compact_below(seen.compact_below)
            .content(move |_, face, _, _| faces.borrow_mut().push(face.clone()))
            .show(ui);
        for edit in &out.edits {
            match edit {
                TimelineEdit::Select { change: SelectionChange::Set(clips), .. } => model.selection = clips.clone(),
                TimelineEdit::SelectLineKeys(change) => {
                    for key in &mut model.keys {
                        let this = LineKey::new(LineOwner::Clip(ALPHA), key.at);
                        key.selected = match change {
                            SelectionChange::Set(keys) => keys.contains(&this),
                            SelectionChange::Toggle(toggled) => key.selected != (*toggled == this),
                            _ => false,
                        };
                    }
                }
                TimelineEdit::Line { edit: EditEvent::Set { after, .. }, .. } => {
                    match after {
                        ValueLineEdit::AddKey { at, position, .. } => model.keys.push(ValueKey::new(*at, *position)),
                        ValueLineEdit::DeleteKey { at, .. } => model.keys.retain(|key| key.at != *at),
                        _ => {}
                    }
                    model.redraw();
                }
                _ => {}
            }
        }
        seen.edits.extend(out.edits);
    });
    fixture.room(vec2(900.0, 400.0));
    fixture.settle();
    (fixture, model, seen)
}

/// The line's edits since the last clear, each with its owner.
fn line_events(seen: &Seen) -> Vec<(LineOwner, EditEvent<ValueLineEdit>)> {
    seen.edits
        .iter()
        .filter_map(|edit| match edit {
            TimelineEdit::Line { owner, edit, .. } => Some((*owner, edit.clone())),
            _ => None,
        })
        .collect()
}

fn committed(seen: &Seen) -> Option<ValueLineEdit> {
    line_events(seen).into_iter().rev().find_map(|(_, event)| match event {
        EditEvent::Commit { after, .. } => Some(after),
        _ => None,
    })
}

fn sets(seen: &Seen) -> Vec<ValueLineEdit> {
    line_events(seen)
        .into_iter()
        .filter_map(|(_, event)| match event {
            EditEvent::Set { after, .. } => Some(after),
            _ => None,
        })
        .collect()
}

/// Where the clip and its line are: the clip's body and the line's height.
struct Place {
    clip: Rect,
    line_y: f32,
}

impl Place {
    fn of(fixture: &Fixture) -> Place {
        let clip = fixture.by_label("alpha").expect("the clip is in view").rect;
        let line = fixture.by_label("Volume").expect("the clip's line is shown").rect;
        assert!(clip.contains(line.center()), "the line lies on its clip: {line:?} in {clip:?}");
        Place { clip, line_y: line.center().y }
    }

    /// The point on the line at `at` seconds.
    fn at(&self, at: f64) -> Pos2 {
        let share = ((at - CLIP_START) / (CLIP_END - CLIP_START)) as f32;
        pos2(self.clip.left() + share * self.clip.width(), self.line_y)
    }
}

fn secondary_click(fixture: &mut Fixture, at: Pos2) {
    fixture.frame(vec![pointer::moved(at)]);
    fixture.frame(vec![pointer::secondary(at, true)]);
    fixture.frame(vec![pointer::secondary(at, false)]);
    fixture.frame(Vec::new());
}

/// The line's updates since the last clear.
fn updates(seen: &Seen) -> usize {
    line_events(seen).iter().filter(|(_, event)| matches!(event, EditEvent::Update { .. })).count()
}

/// Regression: a held level or key drag reported an update in every frame it rested, so a host that redraws on each
/// update ran every frame of a still drag twice. It reports an update when it changes, and again once the pointer moves
/// on; the release commits it.
#[trial]
fn a_resting_line_or_key_drag_reports_no_new_update_until_it_moves() {
    let (mut fixture, _, seen) = panel();
    let place = Place::of(&fixture);
    // Across, so the key moves in time, and a little up, so the level moves without reaching the band's top.
    let by = vec2(12.0, -2.0);
    // The level between the keys, then the key at 3 s.
    for from in [place.at(4.0), place.at(3.0)] {
        seen.borrow_mut().edits.clear();
        fixture.drag_hold_at(from, by);
        fixture.frame(vec![pointer::moved(from + by * 1.5)]);
        assert!(updates(&seen.borrow()) > 0, "premise: the drag runs");
        seen.borrow_mut().edits.clear();
        for _ in 0..4 {
            fixture.frame(vec![pointer::moved(from + by * 1.5)]);
        }
        assert_eq!(updates(&seen.borrow()), 0, "a resting drag reports no update");
        fixture.frame(vec![pointer::moved(from + by * 2.0)]);
        assert!(updates(&seen.borrow()) > 0, "the drag reports again once the pointer moves on");
        fixture.release_at(from + by * 2.0);
        assert!(committed(&seen.borrow()).is_some(), "the release commits the drag");
    }
}

/// A key drag whose key scrolls out of the line's band mid-drag still ends: the line hears the release though the
/// key is no longer declared, so the host's gesture closes.
#[trial]
fn a_key_drag_scrolled_out_of_view_still_ends() {
    let (mut fixture, model, seen) = panel();
    let place = Place::of(&fixture);
    let from = place.at(3.0);
    fixture.drag_hold_at(from, vec2(12.0, 0.0));
    assert!(line_events(&seen.borrow()).iter().any(|(_, event)| matches!(event, EditEvent::Begin { .. })), "premise: the key drag began");
    // The view moves on past the key: the key's glyph leaves the band, the clip and its line stay in view.
    model.borrow_mut().view = TimeView::new(seconds(4.0), POINTS_PER_SECOND);
    fixture.frame(vec![pointer::moved(from + vec2(16.0, 0.0))]);
    fixture.release_at(from + vec2(16.0, 0.0));
    fixture.settle();
    let events = line_events(&seen.borrow());
    let begun = events.iter().filter(|(_, event)| matches!(event, EditEvent::Begin { .. })).count();
    let closed = events.iter().filter(|(_, event)| matches!(event, EditEvent::Commit { .. } | EditEvent::Cancel { .. })).count();
    assert_eq!(closed, begun, "every begun drag closes: {events:?}");
}

/// Regression: a track's line spanned its whole lane, name band too, so the level a clip's line drew under the clip's
/// name stood higher on the track's line (production drew both under the name). The same level stands at one height.
#[trial]
fn a_level_stands_at_one_height_on_a_tracks_line_and_a_clips() {
    let (mut fixture, model, _) = panel();
    // Tall enough for a name band over the line, as an audio track production shows its lines on.
    model.borrow_mut().height = Some(64.0);
    fixture.settle();
    let clip = fixture.by_label("Volume").expect("the clip's line is shown").rect.center().y;
    model.borrow_mut().on_track = true;
    fixture.settle();
    let track = fixture.by_label("Track volume").expect("the track's line is shown").rect.center().y;
    assert!((track - clip).abs() <= 0.5, "the level stands at one height: track {track}, clip {clip}");
}

/// A track's line takes a click anywhere in its band while keys are being added (the lane under the clips' name band,
/// as a clip's line): the click adds one key at its own time and height, off the line and past the clip. While not
/// adding, that click adds nothing.
#[trial]
fn adding_keys_a_click_anywhere_in_a_tracks_lane_adds_a_key_there() {
    let (mut fixture, model, seen) = panel();
    model.borrow_mut().on_track = true;
    fixture.settle();
    let clip = fixture.by_label("alpha").expect("the clip is in view").rect;
    let line = fixture.by_label("Track volume").expect("the track's line is shown").rect.center().y;
    // Past the clip's end, halfway between the lane's top and the line at half height: far from the line.
    let off_line = pos2(clip.right() + 2.0 * POINTS_PER_SECOND as f32, (clip.top() + line) / 2.0);

    fixture.click_at(off_line);
    assert!(sets(&seen.borrow()).is_empty(), "while not adding, a click off the line adds no key");

    seen.borrow_mut().edits.clear();
    seen.borrow_mut().tool = TimelineTool::Pen;
    fixture.settle();
    fixture.click_at(off_line);
    let events = line_events(&seen.borrow());
    assert!(events.iter().all(|(owner, _)| *owner == LineOwner::Track(A1)), "the track's line reports: {events:?}");
    match sets(&seen.borrow()).as_slice() {
        [ValueLineEdit::AddKey { at, position, .. }] => {
            assert!(*at > seconds(CLIP_END), "the key is at the click's time, past the clip: {at:?}");
            assert!(*position > LEVEL, "the key is at the click's height, above the line: {position}");
        }
        other => panic!("one click in the lane adds one key: {other:?}"),
    }
}

/// A drag on the line moves its level between the keys around the press; a key drag moves the key in time and value
/// but stops a frame short of its neighbour; Escape ends a key drag with the edit it began from. A press on a key
/// beats the line, and a press on the clip's edge beats the line at the same point. A primary and a secondary click on
/// the line while not adding reach the clip. With the Pen tool a click on the line adds one frame-snapped key, also when
/// the frame runs a second pass; Delete removes the focused key.
#[trial]
fn value_line_drags_levels_keys_and_ranks_between_body_and_edges() {
    let (mut fixture, model, seen) = panel();
    let place = Place::of(&fixture);
    let frame = FrameRate::FPS_24.tick_of(1);

    // The level between the keys at 3 s and 5 s.
    fixture.drag_at(place.at(4.0), vec2(0.0, -10.0));
    match committed(&seen.borrow()) {
        Some(ValueLineEdit::Level { between, position, .. }) => {
            assert_eq!(between, Some((seconds(3.0), seconds(5.0))), "the level moves between the keys around the press");
            assert!(position > LEVEL, "dragging up raises the level: {position}");
        }
        other => panic!("a drag on the line commits a level: {other:?}"),
    }
    assert!(line_events(&seen.borrow()).iter().all(|(owner, _)| *owner == LineOwner::Clip(ALPHA)), "the clip's line reports");

    // The key at 3 s, pressed where it lies on the line, dragged past its neighbour at 5 s.
    seen.borrow_mut().edits.clear();
    fixture.drag_at(place.at(3.0), place.at(5.5) - place.at(3.0) + vec2(0.0, -10.0));
    match committed(&seen.borrow()) {
        Some(ValueLineEdit::MoveKey { from, to, position, .. }) => {
            assert_eq!(from, seconds(3.0), "the press on the key moved the key, not the line");
            assert!(to > from && to <= seconds(5.0) - frame, "the key stops a frame short of its neighbour: {to:?}");
            assert_eq!(FrameRate::FPS_24.snap_nearest(to), to, "the key lands on a frame");
            assert!(position > LEVEL, "the key moved up too: {position}");
        }
        other => panic!("a drag on a key commits a key move: {other:?}"),
    }

    // Escape during a key drag ends it with the edit it began from.
    seen.borrow_mut().edits.clear();
    fixture.drag_hold_at(place.at(3.0), vec2(20.0, 0.0));
    fixture.key(Key::Escape, Modifiers::NONE);
    fixture.release_at(place.at(3.0) + vec2(20.0, 0.0));
    let events = line_events(&seen.borrow());
    let restored = events.iter().find_map(|(_, event)| match event {
        EditEvent::Cancel { reason, before, .. } => Some((*reason, before.clone())),
        _ => None,
    });
    match restored {
        Some((CancelReason::Escape, Some(Mixed::Same(ValueLineEdit::MoveKey { from, to, .. })))) => {
            assert_eq!((from, to), (seconds(3.0), seconds(3.0)), "Escape restores the key where it was");
        }
        other => panic!("Escape cancels the key drag: {other:?}"),
    }
    assert!(committed(&seen.borrow()).is_none(), "the release after Escape commits nothing");

    // The clip's edge at the line's height: the trim wins over the line.
    seen.borrow_mut().edits.clear();
    fixture.drag_at(pos2(place.clip.left() + 1.0, place.line_y), vec2(20.0, 0.0));
    {
        let seen = seen.borrow();
        assert!(seen.edits.iter().any(|edit| matches!(edit, TimelineEdit::Clip(_))), "the edge press trims the clip: {:?}", seen.edits);
        assert!(line_events(&seen).is_empty(), "the line under the edge takes nothing");
    }

    // Clicks on the line while not adding are the clip's.
    seen.borrow_mut().edits.clear();
    fixture.click_at(place.at(4.0));
    let picked = seen
        .borrow()
        .edits
        .iter()
        .any(|edit| matches!(edit, TimelineEdit::Select { change: SelectionChange::Set(clips), .. } if clips == &vec![ALPHA]));
    assert!(picked, "a click on the line picks the clip under it");
    secondary_click(&mut fixture, place.at(4.0));
    let menu = seen
        .borrow()
        .edits
        .iter()
        .any(|edit| matches!(edit, TimelineEdit::ContextMenu { target: Some(ContextTarget::Clip(clip)), .. } if *clip == ALPHA));
    assert!(menu, "a secondary click on the line opens the clip's menu");
    assert!(line_events(&seen.borrow()).is_empty(), "neither click is the line's");

    // With the Pen tool a click on the line adds one key on a frame, though each frame runs twice.
    seen.borrow_mut().edits.clear();
    {
        let mut seen = seen.borrow_mut();
        seen.tool = TimelineTool::Pen;
        seen.twice = true;
    }
    fixture.settle();
    let added_at = place.at(4.0) + vec2(3.0, 0.0);
    fixture.click_at(added_at);
    seen.borrow_mut().twice = false;
    let added = sets(&seen.borrow());
    assert_eq!(added.len(), 1, "one click adds one key, whatever the passes: {added:?}");
    match added.first() {
        Some(ValueLineEdit::AddKey { at, .. }) => {
            assert!(*at > seconds(3.0) && *at < seconds(5.0), "the key is where the click was: {at:?}");
            assert_eq!(FrameRate::FPS_24.snap_nearest(*at), *at, "the added key is on a frame");
        }
        other => panic!("the click adds a key: {other:?}"),
    }
    assert_eq!(model.borrow().keys.len(), 3, "the host applied the added key");

    // Delete removes the key that holds the focus; the click that focused it changed nothing.
    seen.borrow_mut().edits.clear();
    fixture.click_at(place.at(5.0));
    assert!(line_events(&seen.borrow()).is_empty(), "a click on a key with no drag changes nothing");
    fixture.key(Key::Delete, Modifiers::NONE);
    let deleted = sets(&seen.borrow());
    assert!(
        matches!(deleted.as_slice(), [ValueLineEdit::DeleteKey { at, .. }] if *at == seconds(5.0)),
        "Delete removes the focused key: {deleted:?}"
    );
    assert!(model.borrow().keys.iter().all(|key| key.at != seconds(5.0)), "the host removed it");
}

/// The key move a drag of the key at 3 s by `by` commits with `held` down the whole way.
fn key_drag(fixture: &mut Fixture, seen: &Rc<RefCell<Seen>>, held: Modifiers, by: egui::Vec2) -> (Tick, Tick, f32) {
    seen.borrow_mut().edits.clear();
    let from = Place::of(fixture).at(3.0);
    fixture.hold(held);
    fixture.drag_hold_at(from, by);
    fixture.release_at(from + by);
    fixture.hold(Modifiers::NONE);
    fixture.settle();
    match committed(&seen.borrow()) {
        Some(ValueLineEdit::MoveKey { from, to, position, .. }) => (from, to, position),
        other => panic!("a drag on a key by {by:?} with {held:?} commits a key move: {other:?}"),
    }
}

/// With Shift held a key drag moves the key in time only or in value only, whichever way the pointer went further from
/// the press, so it can be placed precisely; without Shift a diagonal drag moves it both ways.
#[trial]
fn a_shift_key_drag_moves_the_key_in_time_or_in_value_only() {
    let (mut fixture, _, seen) = panel();
    let (from, to, position) = key_drag(&mut fixture, &seen, Modifiers::NONE, vec2(30.0, -12.0));
    assert!(to > from && position > LEVEL, "premise: a diagonal drag moves the key in time and value: {to:?} {position}");

    let (from, to, position) = key_drag(&mut fixture, &seen, Modifiers::SHIFT, vec2(30.0, -12.0));
    assert!(to > from, "mostly across: the key moves in time: {to:?}");
    assert_eq!(position, LEVEL, "mostly across: the key keeps its value");

    let (from, to, position) = key_drag(&mut fixture, &seen, Modifiers::SHIFT, vec2(12.0, -30.0));
    assert_eq!(to, from, "mostly up: the key keeps its time");
    assert!(position > LEVEL, "mostly up: the key moves in value: {position}");
}

/// Drags the key at 3 s with Shift held through `moves` (offsets from the press), one frame each, and gives the edit
/// the release commits, as (from, to, position).
fn shift_drag_through(fixture: &mut Fixture, seen: &Rc<RefCell<Seen>>, moves: &[egui::Vec2]) -> (Tick, Tick, f32) {
    let from = Place::of(fixture).at(3.0);
    seen.borrow_mut().edits.clear();
    fixture.hold(Modifiers::SHIFT);
    fixture.frame(vec![pointer::moved(from)]);
    fixture.frame(vec![pointer::press(from)]);
    for by in moves {
        fixture.frame(vec![pointer::moved(from + *by)]);
    }
    fixture.frame(Vec::new());
    fixture.release_at(from + *moves.last().expect("a move"));
    fixture.hold(Modifiers::NONE);
    fixture.settle();
    match committed(&seen.borrow()) {
        Some(ValueLineEdit::MoveKey { from, to, position, .. }) => (from, to, position),
        other => panic!("the drag commits a key move: {other:?}"),
    }
}

/// With Shift held the axis follows the way the pointer is going now: a swipe up after a swipe across takes the key to
/// value and puts its time back, without letting go of the button, and the other way round.
#[trial]
fn a_shift_key_drag_turns_to_the_axis_the_pointer_swipes_along() {
    let (mut fixture, _, seen) = panel();
    let (from, to, position) = shift_drag_through(&mut fixture, &seen, &[vec2(15.0, -1.0), vec2(30.0, -2.0), vec2(31.0, -14.0), vec2(32.0, -30.0)]);
    assert_eq!(to, from, "across, then up: the key is back at its time: {to:?}");
    assert!(position > LEVEL, "across, then up: the key moves in value: {position}");

    let (mut fixture, _, seen) = panel();
    let (from, to, position) = shift_drag_through(&mut fixture, &seen, &[vec2(1.0, -15.0), vec2(2.0, -30.0), vec2(16.0, -31.0), vec2(30.0, -32.0)]);
    assert!(to > from, "up, then across: the key moves in time: {to:?}");
    assert_eq!(position, LEVEL, "up, then across: the key is back at its value");
}

/// A hand that wobbles does not turn the drag: small moves across the way it is going keep the axis.
#[trial]
fn a_shift_key_drag_keeps_its_axis_through_a_wobble() {
    let (mut fixture, _, seen) = panel();
    let moves = [vec2(10.0, 0.0), vec2(15.0, -6.0), vec2(20.0, 5.0), vec2(25.0, -6.0), vec2(30.0, 3.0), vec2(31.0, -5.0)];
    let (from, to, position) = shift_drag_through(&mut fixture, &seen, &moves);
    assert!(to > from, "the key moved in time: {to:?}");
    assert_eq!(position, LEVEL, "the key kept its value");
}

/// Letting go of Shift during the drag frees the key to move both ways.
#[trial]
fn a_shift_key_drag_is_free_once_shift_is_let_go() {
    let (mut fixture, _, seen) = panel();
    let from = Place::of(&fixture).at(3.0);
    fixture.hold(Modifiers::SHIFT);
    fixture.drag_hold_at(from, vec2(30.0, -2.0));
    fixture.hold(Modifiers::NONE);
    let end = from + vec2(30.0, -40.0);
    fixture.frame(vec![pointer::moved(end)]);
    fixture.frame(Vec::new());
    fixture.release_at(end);
    fixture.settle();
    match committed(&seen.borrow()) {
        Some(ValueLineEdit::MoveKey { from, to, position, .. }) => assert!(to > from && position > LEVEL, "both ways: {to:?} {position}"),
        other => panic!("the drag commits a key move: {other:?}"),
    }
}

/// A host that gives Shift on a line's keys a meaning of its own turns the axis lock off for that line: a Shift drag
/// moves the key both ways, as the host's own handling expects.
#[trial]
fn a_host_can_keep_shift_on_a_lines_keys_for_itself() {
    let (mut fixture, model, seen) = panel();
    model.borrow_mut().shift_taken = true;
    fixture.settle();
    let (from, to, position) = key_drag(&mut fixture, &seen, Modifiers::SHIFT, vec2(30.0, -12.0));
    assert!(to > from && position > LEVEL, "the key moved both ways: {to:?} {position}");
}

/// Regression: an audio clip edited on samples starts or ends between two frames, and a Pen click on its line within
/// half a frame of that end rounded the key to the frame outside the line, where the host hides it: the clip turned
/// animated with no key to see or remove. The key lands on a frame inside the line.
#[trial]
fn a_pen_click_near_a_line_end_between_frames_adds_its_key_on_the_line() {
    let (mut fixture, model, seen) = panel();
    let rate = FrameRate::FPS_24;
    let frame = rate.tick_of(1);
    // Both ends between frames: 0.4 of a frame and 6.6 frames after the clip's start.
    let first = seconds(CLIP_START) + Tick(frame.0 * 2 / 5);
    let last = seconds(CLIP_START) + Tick(frame.0 * 33 / 5);
    // Zoomed in to tens of points a frame, so a click lands within a part of one.
    let points_per_second = POINTS_PER_SECOND * 40.0;
    seen.borrow_mut().tool = TimelineTool::Pen;
    // A twentieth of a frame inside each end, where the nearest frame lies outside the line.
    for inside in [first + Tick(frame.0 / 20), last - Tick(frame.0 / 20)] {
        {
            let mut model = model.borrow_mut();
            model.view = TimeView::new(seconds(CLIP_START - 0.05), points_per_second);
            model.keys.clear();
            model.points = vec![(first, LEVEL), (last, LEVEL)];
        }
        // the zoom eases in: let it finish before the click is aimed
        fixture.settle().advance(1.0).settle();
        seen.borrow_mut().edits.clear();
        let place = Place::of(&fixture);
        // where the line is drawn, from its first point to its last
        let line = fixture.by_label("Volume").expect("the clip's line is shown").rect;
        let share = ((inside - first).seconds() / (last - first).seconds()) as f32;
        let x = line.left() + share * line.width();
        fixture.click_at(pos2(x, place.line_y));
        match sets(&seen.borrow()).as_slice() {
            [ValueLineEdit::AddKey { at, .. }] => {
                assert!(*at >= first && *at <= last, "the key is on the line, {first:?} to {last:?}: {at:?}");
                assert_eq!(rate.snap_nearest(*at), *at, "the key is on a frame: {at:?}");
            }
            other => panic!("the click at {inside:?} adds one key: {other:?}"),
        }
    }
}

/// Edit Audio Between Frames: a track whose drags land on its audio samples ([`TimelineModel::edit_grid`]) gives its
/// value lines the same grid. A key dragged on a clip's line, a key the Pen adds on it and a key the Pen adds in the
/// track's own line all land on a sample between two frames, where the pointer is, not on the nearest frame.
#[trial]
fn on_a_track_edited_on_samples_keys_land_between_frames() {
    let frames = FrameRate::FPS_24;
    let samples = FrameRate::new(48_000, 1);
    let on_grids = |t: Tick| (frames.snap_nearest(t) == t, samples.snap_nearest(t) == t);
    let (mut fixture, model, seen) = panel();
    model.borrow_mut().grid = Some(samples);
    fixture.settle();
    let place = Place::of(&fixture);
    let points = |frames: f64| (frames / 24.0 * POINTS_PER_SECOND) as f32;

    // The key at 3 s, dragged twenty frames and two fifths to the right.
    let key = seconds(3.0);
    seen.borrow_mut().edits.clear();
    fixture.drag_at(place.at(3.0), vec2(points(20.4), 0.0));
    match committed(&seen.borrow()) {
        Some(ValueLineEdit::MoveKey { from, to, .. }) => {
            assert_eq!(from, key, "the press moved the key");
            assert!(to > key + frames.tick_of(19) && to < key + frames.tick_of(22), "the key went where the pointer did: {to:?}");
            assert_eq!(on_grids(to), (false, true), "the key landed on a sample between two frames: {to:?}");
        }
        other => panic!("a drag on a key commits a key move: {other:?}"),
    }

    // The Pen on the clip's line, between the keys.
    seen.borrow_mut().tool = TimelineTool::Pen;
    fixture.settle();
    seen.borrow_mut().edits.clear();
    let wanted = 4.3;
    fixture.click_at(place.at(wanted));
    match sets(&seen.borrow()).as_slice() {
        [ValueLineEdit::AddKey { at, .. }] => {
            assert!((at.seconds() - wanted).abs() < 0.05, "the key is where the click was: {at:?}, {wanted} s");
            assert_eq!(on_grids(*at), (false, true), "the Pen's key is on a sample between two frames: {at:?}");
        }
        other => panic!("the Pen's click adds one key: {other:?}"),
    }

    // The Pen in the track's own line, away from the key the host just added there.
    model.borrow_mut().on_track = true;
    fixture.settle();
    seen.borrow_mut().edits.clear();
    let line = fixture.by_label("Track volume").expect("the track's line is shown").rect.center().y;
    fixture.click_at(pos2(place.at(3.7).x, line));
    match sets(&seen.borrow()).as_slice() {
        [ValueLineEdit::AddKey { at, .. }] => {
            assert_eq!(on_grids(*at), (false, true), "the track's key is on a sample between two frames: {at:?}");
        }
        other => panic!("the Pen's click in the track's line adds one key: {other:?}"),
    }
}

/// The line position of the last level update or commit.
fn level(seen: &Seen) -> Option<f32> {
    line_events(seen).into_iter().rev().find_map(|(_, event)| match event {
        EditEvent::Update { value: ValueLineEdit::Level { position, .. }, .. }
        | EditEvent::Commit { after: ValueLineEdit::Level { position, .. }, .. } => Some(position),
        _ => None,
    })
}

/// Regression: a flat line's node was its points' bounds, 0 tall, so a press aimed at its rect (an assistive press, a
/// script) had no place to land. The node spans the band a press takes the line in: it has a height, and a press inside
/// it, near its top or near its bottom, drags the level.
#[trial]
fn a_flat_value_line_has_bounds_as_tall_as_its_hit_band() {
    let (mut fixture, _, seen) = panel();
    let place = Place::of(&fixture);
    let line = fixture.by_label("Volume").expect("the clip's line is shown").rect;
    assert!(line.height() > 0.0, "the line's node has a height: {line:?}");
    for y in [line.top() + 0.5, line.bottom() - 0.5] {
        seen.borrow_mut().edits.clear();
        let from = pos2(place.at(4.0).x, y);
        fixture.drag_hold_at(from, vec2(0.0, -3.0));
        fixture.release_at(from + vec2(0.0, -3.0));
        assert!(committed(&seen.borrow()).is_some(), "a press at {from:?}, inside the line's node {line:?}, drags its level");
    }
}

/// Regression: a line read its bare 0 to 1 position, so a Volume line at 0 dB read as "60%". The node reads the host's
/// words for the level, follows them when they change, and a line that does not stand at one level reads no words.
#[trial]
fn a_value_line_reads_the_hosts_words_for_its_level() {
    let (mut fixture, model, _) = panel();
    let read = |fixture: &Fixture| {
        let node = fixture.by_label("Volume").expect("the clip's line is shown").node;
        fixture.tree().numeric_of(node).expect("the line has a numeric value")
    };
    for words in ["-6.0 dB", "-3.0 dB"] {
        model.borrow_mut().text = Some(words.to_owned());
        fixture.settle();
        assert_eq!(read(&fixture).text.as_deref(), Some(words), "the line reads the host's words");
    }
    {
        let mut model = model.borrow_mut();
        model.keys[0].position = LEVEL / 2.0;
        model.redraw();
    }
    fixture.settle();
    let bent = read(&fixture);
    assert!(bent.value.is_none() && bent.text.is_none(), "a line at no one level reads neither a position nor words: {bent:?}");
}

#[trial]
fn a_level_drag_follows_the_pointer_from_its_first_points() {
    let (mut fixture, _, seen) = panel();
    let from = Place::of(&fixture).at(4.0);
    // Three points up: inside the distance that still counts as a click.
    let by = vec2(0.0, -3.0);
    fixture.drag_hold_at(from, by);
    let early = level(&seen.borrow()).expect("the level moves before the pointer leaves the click distance");
    assert!(early > LEVEL, "and upwards: {early}");
    fixture.frame(vec![pointer::moved(from + by * 4.0)]);
    let later = level(&seen.borrow()).expect("the drag goes on");
    assert!(((later - LEVEL) - (early - LEVEL) * 4.0).abs() < 0.001, "the level stays under the pointer, no jump: {early} then {later}");
    fixture.release_at(from + by * 4.0);
    assert!(committed(&seen.borrow()).is_some(), "the release commits");
}

#[trial]
fn a_short_level_drag_commits_and_a_still_or_sideways_press_changes_nothing() {
    let (mut fixture, _, seen) = panel();
    let from = Place::of(&fixture).at(4.0);
    fixture.drag_hold_at(from, vec2(0.0, -3.0));
    fixture.release_at(from + vec2(0.0, -3.0));
    assert!(committed(&seen.borrow()).is_some(), "three points up is a change that stays");
    for by in [vec2(0.0, 0.0), vec2(3.0, 0.0)] {
        seen.borrow_mut().edits.clear();
        fixture.drag_hold_at(from, by);
        fixture.release_at(from + by);
        assert!(line_events(&seen.borrow()).is_empty(), "moved by {by:?}: the level is not touched");
    }
}

/// A level drag shorter than the click distance is still a click for the clip under the line, but with Shift held, where
/// that click would toggle the clip in the selection, only a press that moved no level is one.
#[trial]
fn a_short_level_drag_with_shift_leaves_the_selection_alone() {
    let (mut fixture, _, seen) = panel();
    let from = Place::of(&fixture).at(4.0);
    for (held, by, picks) in [(Modifiers::NONE, -3.0, true), (Modifiers::SHIFT, -3.0, false), (Modifiers::SHIFT, 0.0, true)] {
        seen.borrow_mut().edits.clear();
        fixture.hold(held);
        fixture.drag_hold_at(from, vec2(0.0, by));
        fixture.release_at(from + vec2(0.0, by));
        fixture.hold(Modifiers::NONE);
        fixture.settle();
        let picked = seen.borrow().edits.iter().any(|edit| matches!(edit, TimelineEdit::Select { .. }));
        assert_eq!(picked, picks, "{held:?}, moved by {by}");
    }
}

/// A level drag that runs when the tool changes to one that adds keys still ends as a level drag.
#[trial]
fn a_level_drag_ends_as_one_when_the_tool_changes_during_it() {
    let (mut fixture, _, seen) = panel();
    let from = Place::of(&fixture).at(4.0);
    fixture.drag_hold_at(from, vec2(0.0, -3.0));
    assert!(level(&seen.borrow()).is_some(), "premise: the drag runs");
    seen.borrow_mut().tool = TimelineTool::Pen;
    fixture.release_at(from + vec2(0.0, -3.0));
    assert!(committed(&seen.borrow()).is_some(), "the level is committed");
    assert!(sets(&seen.borrow()).is_empty(), "and no key is added");
}

/// A tool that works no lines (Hand) ends a level drag that runs when it is picked: the level goes back, and a later
/// click on the line doesn't go on with it.
#[trial]
fn a_level_drag_is_cancelled_when_the_tool_changes_to_one_that_works_no_lines() {
    for by in [vec2(0.0, -3.0), vec2(0.0, -12.0)] {
        let (mut fixture, _, seen) = panel();
        let from = Place::of(&fixture).at(4.0);
        fixture.drag_hold_at(from, by);
        assert!(level(&seen.borrow()).is_some(), "premise: the drag by {by:?} runs");
        seen.borrow_mut().edits.clear();
        seen.borrow_mut().tool = TimelineTool::Hand;
        fixture.settle();
        fixture.release_at(from + by);
        let cancels = line_events(&seen.borrow()).iter().filter(|(_, event)| matches!(event, EditEvent::Cancel { .. })).count();
        assert_eq!(cancels, 1, "the drag by {by:?} is cancelled once");
        assert!(committed(&seen.borrow()).is_none(), "and commits nothing");
        seen.borrow_mut().edits.clear();
        seen.borrow_mut().tool = TimelineTool::Selection;
        fixture.settle();
        fixture.click_at(from);
        assert!(line_events(&seen.borrow()).is_empty(), "a still click after the drag by {by:?} changes no level");
    }
}

/// The press whose drag a change of tool cancelled does nothing more, also when a tool that works the lines is back
/// before its release; the next press drags as ever.
#[trial]
fn a_press_whose_level_drag_was_cancelled_changes_nothing_when_the_tool_comes_back() {
    for back in [TimelineTool::Selection, TimelineTool::Pen] {
        for by in [vec2(0.0, -3.0), vec2(0.0, -12.0)] {
            let (mut fixture, _, seen) = panel();
            let from = Place::of(&fixture).at(4.0);
            fixture.drag_hold_at(from, by);
            seen.borrow_mut().tool = TimelineTool::Hand;
            fixture.settle();
            seen.borrow_mut().edits.clear();
            seen.borrow_mut().tool = back;
            fixture.settle();
            fixture.frame(vec![pointer::moved(from + by * 1.2)]);
            fixture.release_at(from + by * 1.2);
            assert!(seen.borrow().edits.is_empty(), "{back:?}, {by:?}: {:?}", seen.borrow().edits);
            seen.borrow_mut().tool = TimelineTool::Selection;
            fixture.settle();
            fixture.drag_hold_at(from, by);
            fixture.release_at(from + by);
            assert!(committed(&seen.borrow()).is_some(), "{back:?}, {by:?}: the next press drags the level");
        }
    }
}

#[trial]
fn a_level_drag_is_cancelled_when_its_track_locks() {
    for by in [vec2(0.0, -3.0), vec2(0.0, -12.0)] {
        let (mut fixture, model, seen) = panel();
        let from = Place::of(&fixture).at(4.0);
        fixture.drag_hold_at(from, by);
        assert!(level(&seen.borrow()).is_some(), "premise: the drag by {by:?} runs");
        seen.borrow_mut().edits.clear();
        model.borrow_mut().locked = true;
        fixture.settle();
        fixture.release_at(from + by);
        let cancels = line_events(&seen.borrow()).iter().filter(|(_, event)| matches!(event, EditEvent::Cancel { .. })).count();
        assert_eq!(cancels, 1, "the drag by {by:?} is cancelled once");
        assert!(committed(&seen.borrow()).is_none(), "and commits nothing");
        seen.borrow_mut().edits.clear();
        model.borrow_mut().locked = false;
        fixture.settle();
        fixture.click_at(from);
        assert!(line_events(&seen.borrow()).is_empty(), "a still click after the drag by {by:?} changes no level");
    }
}

#[trial]
fn a_level_drag_is_cancelled_when_its_line_goes_away() {
    for by in [vec2(0.0, -3.0), vec2(0.0, -12.0)] {
        let (mut fixture, model, seen) = panel();
        let from = Place::of(&fixture).at(4.0);
        fixture.drag_hold_at(from, by);
        assert!(level(&seen.borrow()).is_some(), "premise: the drag by {by:?} runs");
        seen.borrow_mut().edits.clear();
        model.borrow_mut().no_line = true;
        fixture.settle();
        fixture.release_at(from + by);
        let cancels = line_events(&seen.borrow()).iter().filter(|(_, event)| matches!(event, EditEvent::Cancel { .. })).count();
        assert_eq!(cancels, 1, "the drag by {by:?} is cancelled once");
        assert!(committed(&seen.borrow()).is_none(), "and commits nothing");
        seen.borrow_mut().edits.clear();
        model.borrow_mut().no_line = false;
        fixture.settle();
        fixture.click_at(from);
        assert!(line_events(&seen.borrow()).is_empty(), "a still click after the drag by {by:?} changes no level");
    }
}

/// Zoomed far out, a key's glyph covers seconds of time: keys stand on one another and over clips narrower than they
/// are. Past a zoom the line then shows without its keys, and they are back when the view zooms in. The line itself
/// stays, and the rule is the zoom's: a line with few keys hides them at that zoom as one with many does.
#[trial]
fn the_keys_of_a_line_hide_when_zoomed_far_out_and_come_back() {
    let (mut fixture, model, _) = panel();
    let keys_shown = |fixture: &Fixture, count: usize| {
        let tree = fixture.tree();
        (0..count).filter(|n| !tree.find_key(&format!("timeline.clip.1.volume.kf.{n}")).is_empty()).count()
    };
    let line_shown = |fixture: &Fixture| !fixture.tree().find_key("timeline.clip.1.volume").is_empty();
    let zoom = |fixture: &mut Fixture, points_per_second: f64| {
        model.borrow_mut().view = TimeView::new(Tick::ZERO, points_per_second);
        fixture.settle();
    };
    // five keys, half a second apart
    {
        let mut model = model.borrow_mut();
        model.keys = (0..5).map(|n| ValueKey::new(seconds(3.0 + 0.5 * f64::from(n)), LEVEL)).collect();
        model.redraw();
    }
    fixture.settle();
    assert_eq!(keys_shown(&fixture, 5), 5, "premise: with room between them every key shows");
    zoom(&mut fixture, POINTS_PER_SECOND / 20.0);
    assert!(line_shown(&fixture), "premise: zoomed out the clip still shows its line");
    assert_eq!(keys_shown(&fixture, 5), 0, "zoomed far out no key is shown");
    zoom(&mut fixture, POINTS_PER_SECOND);
    assert_eq!(keys_shown(&fixture, 5), 5, "zoomed back in they are shown again");
    // two keys only: the zoom hides them as it hides many
    {
        let mut model = model.borrow_mut();
        model.keys.truncate(2);
        model.redraw();
    }
    fixture.settle();
    assert_eq!(keys_shown(&fixture, 2), 2, "premise: the two keys show at the working zoom");
    zoom(&mut fixture, POINTS_PER_SECOND / 20.0);
    assert_eq!(keys_shown(&fixture, 2), 0, "zoomed far out the two keys hide too");
}

/// The host says how far out the keys of a line stay. A line told to let one key cover less time loses its keys sooner
/// on the way out than one the host says nothing about, a line told to let a key cover more keeps them longer, and a
/// line told never to hide them shows them at every zoom.
#[trial]
fn the_host_sets_how_far_out_the_keys_of_a_line_stay() {
    let (mut fixture, model, _) = panel();
    const STEPS: i32 = 10;
    // how many halvings of the zoom the two keys stay through
    let mut steps_shown = |cover: Option<Option<f32>>| {
        model.borrow_mut().key_cover = cover;
        let mut shown = 0;
        for step in 0..STEPS {
            model.borrow_mut().view = TimeView::new(Tick::ZERO, POINTS_PER_SECOND / f64::from(2_i32.pow(step.unsigned_abs())));
            fixture.settle();
            let tree = fixture.tree();
            assert!(!tree.find_key("timeline.clip.1.volume").is_empty(), "premise: the line shows at step {step}");
            if (0..2).any(|n| tree.find_key(&format!("timeline.clip.1.volume.kf.{n}")).is_empty()) {
                break;
            }
            shown += 1;
        }
        shown
    };
    let unsaid = steps_shown(None);
    assert!(unsaid > 0 && unsaid < STEPS, "premise: unsaid, the keys show zoomed in and hide on the way out ({unsaid} steps)");
    let sooner = steps_shown(Some(Some(0.25)));
    let later = steps_shown(Some(Some(4.0)));
    let never = steps_shown(Some(None));
    assert!(sooner < unsaid, "a key that may cover less time hides sooner: {sooner} steps, unsaid {unsaid}");
    assert!(later > unsaid, "a key that may cover more time stays longer: {later} steps, unsaid {unsaid}");
    assert_eq!(never, STEPS, "a line told never to hide its keys shows them at every zoom");
}

/// Why a lost level drag ends tells the host what to do with what the drag changed. A track that locks or a line that
/// goes away is the document changing under the drag (a command ran, the clip was deleted): the host must not take that
/// change back with the drag's own edits, so the cancel says the document moved. A change of tool is the user's own
/// and leaves the document alone: its cancel is one the host reverts.
#[trial]
fn a_level_drag_lost_to_a_lock_or_a_gone_line_ends_as_the_document_having_moved() {
    #[derive(Debug, Clone, Copy)]
    enum Lost {
        Locked,
        LineGone,
        Tool,
    }
    for (lost, moved) in [(Lost::Locked, true), (Lost::LineGone, true), (Lost::Tool, false)] {
        let (mut fixture, model, seen) = panel();
        let from = Place::of(&fixture).at(4.0);
        let by = vec2(0.0, -12.0);
        fixture.drag_hold_at(from, by);
        assert!(level(&seen.borrow()).is_some(), "{lost:?}: premise, the drag runs");
        seen.borrow_mut().edits.clear();
        match lost {
            Lost::Locked => model.borrow_mut().locked = true,
            Lost::LineGone => model.borrow_mut().no_line = true,
            Lost::Tool => seen.borrow_mut().tool = TimelineTool::Hand,
        }
        fixture.settle();
        fixture.release_at(from + by);
        let reasons: Vec<CancelReason> = line_events(&seen.borrow())
            .iter()
            .filter_map(|(_, event)| match event {
                EditEvent::Cancel { reason, .. } => Some(*reason),
                _ => None,
            })
            .collect();
        assert_eq!(reasons.len(), 1, "{lost:?}: the drag is cancelled once");
        assert_eq!(reasons[0].document_moved(), moved, "{lost:?}: {:?}", reasons[0]);
    }
}

/// A lane on its own whose host takes its tool away (`tool(None)`, editing off) during a level drag.
#[trial]
fn a_level_drag_is_cancelled_when_the_lane_stops_editing() {
    use craft_timeline::ui::{ClipLane, TimelineView};
    use craft_ui::contract::{Bind, Show as _, ShowContainer as _};

    for by in [vec2(0.0, -3.0), vec2(0.0, -12.0)] {
        let tool = Rc::new(RefCell::new(Some(TimelineTool::Selection)));
        let seen = Rc::new(RefCell::new(Vec::new()));
        let (shown_tool, shown_seen) = (tool.clone(), seen.clone());
        let mut fixture = Fixture::new(move |ui| {
            let range = TimeRange::from_bounds(seconds(CLIP_START), seconds(CLIP_END));
            let clip = ClipInfo { id: ALPHA, track: A1, range, name: "alpha", label: None, enabled: true, source: None, ..Default::default() };
            let points = [(seconds(CLIP_START), LEVEL), (seconds(CLIP_END), LEVEL)];
            let line = |_: ClipId| Some(ValueLineInfo::new(&points, &[], "timeline.clip.1.volume").name("Volume"));
            let view = Bind::given(TimeView::new(Tick::ZERO, POINTS_PER_SECOND));
            TimelineView::new("Timeline", view, TimeFormat::timecode(FrameRate::FPS_24), seconds(10.0)).strip().show(ui, |ui, _| {
                let out = ClipLane::new(std::slice::from_ref(&clip)).tool(*shown_tool.borrow()).lines(&line, None).show(ui);
                shown_seen.borrow_mut().extend(out.events.line.map(|(_, edit)| edit));
            });
        });
        fixture.room(vec2(900.0, 160.0)).settle();
        let from = Place::of(&fixture).at(4.0);
        fixture.drag_hold_at(from, by);
        assert!(matches!(seen.borrow()[..], [EditEvent::Begin { .. }, ..]), "premise: the drag by {by:?} runs: {:?}", seen.borrow());
        seen.borrow_mut().clear();
        *tool.borrow_mut() = None;
        fixture.settle();
        fixture.release_at(from + by);
        assert!(matches!(seen.borrow()[..], [EditEvent::Cancel { .. }]), "the drag by {by:?} is cancelled once: {:?}", seen.borrow());
        seen.borrow_mut().clear();
        *tool.borrow_mut() = Some(TimelineTool::Selection);
        fixture.settle();
        fixture.click_at(from);
        assert!(seen.borrow().is_empty(), "a still click after the drag by {by:?} changes no level: {:?}", seen.borrow());
    }
}

/// Presses the line at `at` seconds and keeps the pointer still for `frames` frames of the fixture's clock.
fn press_line(fixture: &mut Fixture, at: f64, frames: usize) -> egui::Pos2 {
    let from = Place::of(fixture).at(at);
    fixture.frame(vec![pointer::moved(from)]);
    fixture.frame(vec![pointer::press(from)]);
    for _ in 0..frames {
        fixture.frame(Vec::new());
    }
    from
}

fn added(seen: &Seen) -> Vec<(Tick, f32)> {
    line_events(seen)
        .into_iter()
        .filter_map(|(_, event)| match event {
            EditEvent::Set { after: ValueLineEdit::AddKey { at, position }, .. } => Some((at, position)),
            _ => None,
        })
        .collect()
}

/// Option (Alt) and a click on the line add one key there; the release changes nothing more and selects nothing under
/// the line. Without Option the same click adds none.
#[trial]
fn an_option_click_on_the_line_adds_a_key() {
    let (mut fixture, _, seen) = panel();
    let from = press_line(&mut fixture, 4.0, 1);
    fixture.release_at(from);
    fixture.settle();
    assert!(added(&seen.borrow()).is_empty(), "a plain click adds no key");
    seen.borrow_mut().edits.clear();
    fixture.hold(Modifiers::ALT);
    let from = press_line(&mut fixture, 4.0, 1);
    fixture.release_at(from);
    fixture.hold(Modifiers::NONE);
    fixture.settle();
    assert_eq!(added(&seen.borrow()), vec![(seconds(4.0), LEVEL)], "one key, where the line was clicked");
    assert_eq!(line_events(&seen.borrow()).len(), 1, "nothing but the added key");
    assert!(!seen.borrow().edits.iter().any(|edit| matches!(edit, TimelineEdit::Select { .. })), "and nothing is selected");
}

/// The key an Option press adds follows the pointer while the button stays down.
#[trial]
fn the_key_an_option_press_adds_can_be_dragged_in_the_same_press() {
    let (mut fixture, _, seen) = panel();
    fixture.hold(Modifiers::ALT);
    let from = press_line(&mut fixture, 4.0, 1);
    assert_eq!(added(&seen.borrow()).len(), 1, "premise: the press added a key");
    let end = from + vec2(20.0, -20.0);
    fixture.frame(vec![pointer::moved(from + vec2(10.0, -10.0))]);
    fixture.frame(vec![pointer::moved(end)]);
    fixture.frame(Vec::new());
    fixture.release_at(end);
    fixture.hold(Modifiers::NONE);
    fixture.settle();
    match committed(&seen.borrow()) {
        Some(ValueLineEdit::MoveKey { from, to, position }) => {
            assert_eq!(from, seconds(4.0), "the key that was added");
            assert!(to > from && position > LEVEL, "moved later and up: {to:?} {position}");
        }
        other => panic!("the drag commits a key move: {other:?}"),
    }
}

/// Holding the button still on the line, with no Option, adds nothing.
#[trial]
fn a_press_held_still_on_the_line_adds_no_key() {
    let (mut fixture, _, seen) = panel();
    let from = press_line(&mut fixture, 4.0, 90);
    fixture.release_at(from);
    fixture.settle();
    assert!(added(&seen.borrow()).is_empty(), "no key");
}

/// A slow, precise drag of the line moves its level and adds no key, though it stays close to where it pressed.
#[trial]
fn a_slow_level_drag_adds_no_key() {
    let (mut fixture, _, seen) = panel();
    let from = press_line(&mut fixture, 4.0, 0);
    let mut at = from;
    for _ in 0..8 {
        at.y -= 0.5;
        fixture.frame(vec![pointer::moved(at)]);
        for _ in 0..15 {
            fixture.frame(Vec::new());
        }
    }
    fixture.release_at(at);
    fixture.settle();
    assert!(added(&seen.borrow()).is_empty(), "no key");
    assert!(matches!(committed(&seen.borrow()), Some(ValueLineEdit::Level { .. })), "the level moved");
}

/// The painted shapes in order, one by one.
fn painted(shapes: &[Shape]) -> Vec<Shape> {
    let each = |shape: &Shape| match shape {
        Shape::Vec(children) => painted(children),
        shape => vec![shape.clone()],
    };
    shapes.iter().flat_map(each).collect()
}

/// A clip over another hides that one's line with it, as a clip dragged over it does: the line is painted before the clip
/// on top is.
#[trial]
fn a_clip_over_another_hides_its_line() {
    let (mut fixture, model, _) = panel();
    let line = Place::of(&fixture).line_y;
    model.borrow_mut().over = Some((3.5, 4.5));
    fixture.settle();
    let over = fixture.by_label("beta").expect("the clip on top is in view").rect;
    let shapes = painted(&fixture.frame_shapes());
    let crosses = |shape: &Shape| {
        let rect = shape.visual_bounding_rect();
        rect.height() < over.height() / 4.0 && rect.y_range().contains(line) && rect.x_range().contains(over.center().x)
    };
    let on_top = shapes
        .iter()
        .rposition(|shape| matches!(shape, Shape::Rect(face) if face.fill != Color32::TRANSPARENT && face.rect.contains_rect(over.shrink(1.0))));
    let under = shapes.iter().rposition(crosses);
    assert!(under.is_some(), "premise: the line runs under the clip");
    assert!(under < on_top, "the line is painted before the clip that lies on it: {under:?} {on_top:?}");
}

/// A key at a clip's end shows whole over a clip that only starts there.
#[trial]
fn a_key_at_a_clips_end_shows_over_the_next_clip() {
    let (mut fixture, model, _) = panel();
    model.borrow_mut().keys.push(ValueKey::new(seconds(CLIP_END), LEVEL));
    model.borrow_mut().redraw();
    model.borrow_mut().over = Some((CLIP_END, CLIP_END + 2.0));
    fixture.settle();
    let next = fixture.by_label("beta").expect("the next clip is in view").rect;
    let shapes = painted(&fixture.frame_shapes());
    let face = shapes
        .iter()
        .rposition(|shape| matches!(shape, Shape::Rect(face) if face.fill != Color32::TRANSPARENT && face.rect.contains_rect(next.shrink(1.0))));
    let key = shapes.iter().rposition(|shape| {
        let rect = shape.visual_bounding_rect();
        let (width, middle) = (rect.width(), (rect.center().x - next.left()).abs());
        middle < 1.0 && width > 4.0 && width < next.width() / 2.0
    });
    assert!(key.is_some() && face.is_some(), "premise: the key and the next clip are painted: {key:?} {face:?}");
    assert!(key > face, "the key is painted after the clip it reaches over: {key:?} {face:?}");
}

/// A key at a clip's end shows whole over a clip that starts there, also when a clip listed between them lies on the
/// first clip, which paints that clip's line before it.
#[trial]
fn a_key_at_a_covered_clips_end_shows_over_the_next_clip() {
    let (mut fixture, model, _) = panel();
    model.borrow_mut().keys.push(ValueKey::new(seconds(CLIP_END), LEVEL));
    model.borrow_mut().redraw();
    model.borrow_mut().over = Some((3.5, 4.5));
    model.borrow_mut().next = Some((CLIP_END, CLIP_END + 2.0));
    fixture.settle();
    let next = fixture.by_label("gamma").expect("the next clip is in view").rect;
    let shapes = painted(&fixture.frame_shapes());
    let face = shapes
        .iter()
        .rposition(|shape| matches!(shape, Shape::Rect(face) if face.fill != Color32::TRANSPARENT && face.rect.contains_rect(next.shrink(1.0))));
    let key = shapes.iter().rposition(|shape| {
        let rect = shape.visual_bounding_rect();
        let (width, middle) = (rect.width(), (rect.center().x - next.left()).abs());
        middle < 1.0 && width > 4.0 && width < next.width() / 2.0
    });
    assert!(key.is_some() && face.is_some(), "premise: the key and the next clip are painted: {key:?} {face:?}");
    assert!(key > face, "the key is painted after the clip it reaches over: {key:?} {face:?}");
}

#[trial]
fn an_option_click_on_a_clip_line_adds_one_key_without_selecting_the_clip() {
    let (mut fixture, model, seen) = panel();
    let place = Place::of(&fixture);
    seen.borrow_mut().twice = true;
    fixture.hold(Modifiers::ALT).click_at(place.at(4.0) + vec2(3.0, 0.0));
    let edits = sets(&seen.borrow());
    match edits.as_slice() {
        [ValueLineEdit::AddKey { at, position, .. }] => {
            assert!(*at > seconds(3.0) && *at < seconds(5.0));
            assert_eq!(FrameRate::FPS_24.snap_nearest(*at), *at);
            assert!((*position - LEVEL).abs() < 0.001);
        }
        other => panic!("an Option click adds one key: {other:?}"),
    }
    assert!(model.borrow().selection.is_empty());
    assert_eq!(model.borrow().keys.len(), 3);
}

/// A click with Cmd (Ctrl) held on a clip's line is the clip's, as beside the line: it does what the host's keys say a
/// Cmd click does, and adds no key.
#[trial]
fn a_cmd_click_on_a_clip_line_goes_to_the_clip() {
    let (mut fixture, model, seen) = panel();
    let place = Place::of(&fixture);
    fixture.hold(Modifiers::COMMAND).click_at(place.at(4.0));
    assert!(sets(&seen.borrow()).is_empty(), "no key: {:?}", sets(&seen.borrow()));
    assert_eq!(model.borrow().keys.len(), 2);
    let toggled =
        seen.borrow().edits.iter().any(|edit| matches!(edit, TimelineEdit::Select { change: SelectionChange::Toggle(clip), .. } if *clip == ALPHA));
    assert!(toggled, "the clip is added to the selection or taken out: {:?}", seen.borrow().edits);
}

/// A drag with Option (Alt) held is the key's that its press adds
/// (`the_key_an_option_press_adds_can_be_dragged_in_the_same_press`).
#[trial]
fn a_drag_with_cmd_on_a_clip_line_still_moves_the_level() {
    let (mut fixture, model, seen) = panel();
    let place = Place::of(&fixture);
    fixture.hold(Modifiers::COMMAND).drag_at(place.at(4.0), vec2(0.0, -10.0));
    assert!(matches!(committed(&seen.borrow()), Some(ValueLineEdit::Level { position, .. }) if position > LEVEL));
    assert_eq!(model.borrow().keys.len(), 2);
}

#[trial]
fn a_click_beside_a_key_does_not_add_a_second_key_on_the_same_frame() {
    let (mut fixture, _, seen) = panel_at(TimeView::new(seconds(2.9), 2400.0));
    let key = fixture.by_label("Volume 00:00:03:00").expect("first key in view").rect.center();
    // At 24 fps a frame spans 100 points. Miss the key handle but snap back to its frame.
    fixture.hold(Modifiers::ALT).click_at(key + vec2(24.0, 0.0));
    assert!(sets(&seen.borrow()).is_empty(), "occupied frame: {:?}", sets(&seen.borrow()));
    fixture.hold(Modifiers::ALT).click_at(key + vec2(100.0, 0.0));
    let edits = sets(&seen.borrow());
    assert!(matches!(edits.as_slice(), [ValueLineEdit::AddKey { at, .. }] if *at == seconds(3.0) + FrameRate::FPS_24.tick_of(1)), "{edits:?}");
}

#[trial]
fn a_pen_click_beside_a_track_key_does_not_add_a_second_key_on_the_same_frame() {
    let (mut fixture, model, seen) = panel_at(TimeView::new(seconds(6.9), 2400.0));
    // Past the clip, where the track's band takes the click.
    model.borrow_mut().keys.push(ValueKey::new(seconds(7.0), LEVEL));
    model.borrow_mut().redraw();
    model.borrow_mut().on_track = true;
    seen.borrow_mut().tool = TimelineTool::Pen;
    fixture.settle();
    let key = fixture.by_label("Track volume 00:00:07:00").expect("the track key in view").rect.center();
    // At 24 fps a frame spans 100 points. Miss the key handle and the line but snap back to the key's frame.
    fixture.click_at(key + vec2(24.0, -8.0));
    assert!(sets(&seen.borrow()).is_empty(), "occupied frame: {:?}", sets(&seen.borrow()));
    fixture.click_at(key + vec2(100.0, -8.0));
    let edits = sets(&seen.borrow());
    assert!(matches!(edits.as_slice(), [ValueLineEdit::AddKey { at, .. }] if *at == seconds(7.0) + FrameRate::FPS_24.tick_of(1)), "{edits:?}");
    assert_eq!(model.borrow().keys.len(), 4);
}

/// Whether the keys show is the zoom's alone: at the least zoom that shows them, where one glyph is about as wide as
/// the time a key may cover, panning the view does not hide them.
#[trial]
fn panning_at_the_edge_zoom_does_not_hide_the_keys() {
    let (mut fixture, model, _) = panel();
    model.borrow_mut().key_cover = Some(Some(1.0));
    let key_shown_at = |fixture: &mut Fixture, start: Tick, points_per_second: f64| {
        model.borrow_mut().view = TimeView::new(start, points_per_second);
        fixture.settle();
        !fixture.tree().find_key("timeline.clip.1.volume.kf.0").is_empty()
    };
    let edge = (1..=64).map(f64::from).find(|&zoom| key_shown_at(&mut fixture, Tick::ZERO, zoom));
    let edge = edge.expect("premise: zoomed in far enough, the key shows");
    assert!(edge > 1.0, "premise: zoomed out far enough, the key hides");
    for step in 0..200 {
        let start = Tick::from_seconds_f64(0.01 * f64::from(step));
        assert!(key_shown_at(&mut fixture, start, edge), "the key hides at {edge} points a second with the view panned to {start:?}");
    }
}

/// The times (seconds) of the keys the host has selected.
fn selected(model: &Rc<RefCell<Model>>) -> Vec<f64> {
    model.borrow().keys.iter().filter(|key| key.selected).map(|key| key.at.seconds()).collect()
}

/// A click on a key selects it alone, a click with Shift or Cmd adds a key or takes it out, and none of them selects the
/// clip under the line or moves the key.
#[trial]
fn clicks_select_keys_and_shift_or_cmd_add_and_take_out() {
    let (mut fixture, model, seen) = panel();
    let place = Place::of(&fixture);
    for (held, at, want) in [
        (Modifiers::NONE, 3.0, vec![3.0]),
        (Modifiers::SHIFT, 5.0, vec![3.0, 5.0]),
        (Modifiers::SHIFT, 3.0, vec![5.0]),
        (Modifiers::COMMAND, 3.0, vec![3.0, 5.0]),
        (Modifiers::NONE, 5.0, vec![5.0]),
    ] {
        fixture.hold(held);
        fixture.click_at(place.at(at));
        fixture.hold(Modifiers::NONE);
        fixture.settle();
        assert_eq!(selected(&model), want, "a click at {at} s with {held:?}");
    }
    assert!(model.borrow().selection.is_empty(), "the clip under the keys is not selected");
    assert!(line_events(&seen.borrow()).is_empty(), "no click moves a key");
}

/// The Pen tool's box, drawn from the clip's body, takes the keys it covers and moves no clip; with Shift it adds to the
/// keys that were selected. A box beside the keys' height takes none, and Escape brings the selection back.
#[trial]
fn a_pen_box_from_a_clip_selects_the_keys_it_covers() {
    let (mut fixture, model, seen) = panel();
    model.borrow_mut().height = Some(100.0);
    seen.borrow_mut().tool = TimelineTool::Pen;
    fixture.settle();
    let place = Place::of(&fixture);
    let top = place.line_y - 14.0;
    let sweep = |fixture: &mut Fixture, held: Modifiers, from: Pos2, to: Pos2| {
        fixture.hold(held);
        fixture.drag_hold_at(from, to - from);
        fixture.frame(vec![pointer::moved(to)]);
        fixture.release_at(to);
        fixture.hold(Modifiers::NONE);
        fixture.settle();
    };
    let below = |at: f64| place.at(at) + vec2(0.0, 14.0);
    let above = |at: f64| pos2(place.at(at).x, top);
    sweep(&mut fixture, Modifiers::NONE, above(2.5), below(3.5));
    assert_eq!(selected(&model), vec![3.0], "the key the box covers");
    sweep(&mut fixture, Modifiers::SHIFT, above(4.5), below(5.5));
    assert_eq!(selected(&model), vec![3.0, 5.0], "Shift adds");
    sweep(&mut fixture, Modifiers::NONE, above(2.5), below(5.5));
    assert_eq!(selected(&model), vec![3.0, 5.0], "both at once");
    fixture.drag_hold_at(above(2.5), below(3.5) - above(2.5));
    assert_eq!(selected(&model), vec![3.0], "premise: the box selects as it goes");
    fixture.key(Key::Escape, Modifiers::NONE);
    fixture.settle();
    assert_eq!(selected(&model), vec![3.0, 5.0], "Escape brings the selection back");
    fixture.release_at(below(3.5));
    fixture.settle();
    sweep(&mut fixture, Modifiers::NONE, above(2.5), above(5.5) + vec2(0.0, 3.0));
    assert!(selected(&model).is_empty(), "a box over the clip but above the keys takes none");
    let moved = seen.borrow().edits.iter().any(|edit| matches!(edit, TimelineEdit::Clip(_) | TimelineEdit::Line { .. }));
    assert!(!moved, "no box moves a clip, adds a key or changes the level");
}

/// A drag of a key that is not selected takes it alone, before it moves. A selected key dragged where the host moves the
/// selection together keeps the selection and is not stopped by its neighbours, which may be moving with it; the host's
/// say is needed for that.
#[trial]
fn a_drag_of_a_selected_key_is_the_selections() {
    for together in [false, true] {
        let (mut fixture, model, seen) = panel();
        model.borrow_mut().together = together;
        fixture.settle();
        let place = Place::of(&fixture);
        fixture.click_at(place.at(5.0));
        fixture.settle();
        let past = vec2(2.5 * POINTS_PER_SECOND as f32, 0.0);
        let (_, to, _) = key_drag(&mut fixture, &seen, Modifiers::NONE, past);
        assert_eq!(selected(&model), vec![3.0], "the dragged key was taken alone");
        let picked = seen.borrow().edits.iter().position(|edit| matches!(edit, TimelineEdit::SelectLineKeys(_)));
        let begun = seen.borrow().edits.iter().position(|edit| matches!(edit, TimelineEdit::Line { .. }));
        assert!(picked.is_some() && picked < begun, "selected before it moves: {picked:?}, {begun:?}");
        assert!(to < seconds(5.0), "a key dragged alone stops before its neighbour: {to:?}");

        for key in &mut model.borrow_mut().keys {
            key.selected = true;
        }
        fixture.settle();
        let (_, to, _) = key_drag(&mut fixture, &seen, Modifiers::NONE, past);
        assert_eq!(selected(&model), vec![3.0, 5.0], "a drag of a selected key keeps the selection");
        assert_eq!(to > seconds(5.0), together, "past its neighbour only where the host moves both: {to:?}");
    }
}

/// The pointer the last pass settled on with the pointer resting on `at`.
fn pointer_at(fixture: &mut Fixture, at: Pos2) -> Option<Cursor> {
    fixture.frame(vec![pointer::moved(at)]);
    fixture.frame(Vec::new());
    craft_ui::runtime::cursor::current(fixture.ctx())
}

/// The pen's pointer as a monitor's Pen shows it: the nib's tip on the pointer.
fn pen(badge: Option<CursorBadge>) -> Option<Cursor> {
    Some(Cursor::Painted(PaintedCursor::tool(ToolIcon::Pen.icon(), vec2(0.0, 24.0), badge)))
}

/// Regression: the Pen showed a plain crosshair over the Timeline's lines and the arrow over its clips, unlike the
/// Pen of a monitor. It shows the pen's nib, with a plus where a click adds a key.
#[trial]
fn the_pen_shows_its_nib_over_the_lines_and_lanes() {
    let (mut fixture, model, seen) = panel();
    let place = Place::of(&fixture);
    let body = pos2(place.at(4.0).x, place.clip.bottom() - 2.0);
    let lane = pos2(place.clip.right() + 40.0, place.line_y);
    seen.borrow_mut().tool = TimelineTool::Pen;
    fixture.settle();
    assert_eq!(pointer_at(&mut fixture, place.at(4.0)), pen(Some(CursorBadge::Add)), "on the line a click adds a key");
    assert_eq!(pointer_at(&mut fixture, place.at(3.0)), Some(Cursor::System(CursorIcon::Move)), "a key is moved");
    assert_eq!(pointer_at(&mut fixture, body), pen(None), "over the clip a drag boxes keys");
    assert_eq!(pointer_at(&mut fixture, lane), pen(None), "and over the lane");
    fixture.drag_hold_at(lane, vec2(-60.0, 8.0));
    assert_eq!(craft_ui::runtime::cursor::current(fixture.ctx()), pen(None), "the box keeps the pen");
    fixture.release_at(lane + vec2(-60.0, 8.0));
    model.borrow_mut().on_track = true;
    fixture.settle();
    assert_eq!(pointer_at(&mut fixture, body), pen(Some(CursorBadge::Add)), "a click anywhere in a track line's band adds a key");
}

/// The Selection tool drags the level up and down; with Option held a click adds a key, and the pointer says so as the
/// Pen's does. A locked track takes no pen.
#[trial]
fn option_shows_the_adding_pen_and_a_locked_track_none() {
    let (mut fixture, model, seen) = panel();
    let place = Place::of(&fixture);
    let on_line = place.at(4.0);
    assert_eq!(pointer_at(&mut fixture, on_line), Some(Cursor::System(CursorIcon::ResizeVertical)));
    fixture.frame(vec![egui::Event::ModifiersChanged(Modifiers::ALT)]);
    fixture.settle();
    assert_eq!(pointer_at(&mut fixture, on_line), pen(Some(CursorBadge::Add)));
    fixture.frame(vec![egui::Event::ModifiersChanged(Modifiers::NONE)]);
    seen.borrow_mut().tool = TimelineTool::Pen;
    model.borrow_mut().locked = true;
    fixture.settle();
    assert!(!matches!(pointer_at(&mut fixture, on_line), Some(Cursor::Painted(_))), "a locked track takes no key");
}

/// What a frame paints of the marks of hidden keys: the black boxes from left to right, and every text.
fn painted_marks(fixture: &mut Fixture) -> (Vec<Rect>, Vec<String>) {
    fn walk(shape: &Shape, boxes: &mut Vec<Rect>, texts: &mut Vec<String>) {
        match shape {
            Shape::Vec(children) => children.iter().for_each(|child| walk(child, boxes, texts)),
            Shape::Rect(face) if face.fill == Color32::BLACK && face.rect.width() > 2.5 => boxes.push(face.rect),
            Shape::Text(text) => texts.push(text.galley.text().to_owned()),
            _ => {}
        }
    }
    let (mut boxes, mut texts) = (Vec::new(), Vec::new());
    let mut painted = fixture.frame(Vec::new()).take_paint().expect("a painted frame");
    painted.shapes.iter().for_each(|clipped| walk(&clipped.shape, &mut boxes, &mut texts));
    painted.textures_delta.clear();
    boxes.sort_by(|a, b| a.left().total_cmp(&b.left()));
    (boxes, texts)
}

/// The hidden-keys marks sit at the clip's own ends, inside it, the name clears the left one, and neither changes what
/// takes a press.
#[trial]
fn hidden_keys_mark_the_clips_corners_without_taking_its_presses() {
    let (mut fixture, model, seen) = panel();
    let name = |fixture: &Fixture, text: &str| fixture.texts().iter().find(|run| run.text == text).map(|run| run.rect.left());
    fixture.record_paint();
    // Tall enough for a name band over the line.
    model.borrow_mut().height = Some(60.0);
    fixture.settle();
    let clip = fixture.by_label("alpha").expect("the clip is in view").rect;
    let at = name(&fixture, "alpha").expect("the clip's name");
    assert!(painted_marks(&mut fixture).0.is_empty(), "nothing is hidden, nothing is drawn");

    model.borrow_mut().hidden = (2, 13);
    fixture.settle();
    assert_eq!(fixture.by_label("alpha").expect("the clip").rect, clip, "the clip's hit area is as it was");
    let boxes = painted_marks(&mut fixture).0;
    assert_eq!(boxes.len(), 2, "one box at each end: {boxes:?}");
    assert!(boxes.iter().all(|boxed| clip.expand(0.5).contains_rect(*boxed)), "inside the clip: {boxes:?} in {clip:?}");
    let texts = painted_marks(&mut fixture).1;
    assert!(texts.iter().any(|text| text == "2") && texts.iter().any(|text| text == "+9"), "each box holds its count: {texts:?}");
    let moved = name(&fixture, "alpha").expect("the clip's name");
    assert!((moved - at - boxes[0].width()).abs() < 1.0, "the name moves right by the left box: {at} to {moved}");
    let node = fixture.by_label("alpha").expect("the clip").node;
    let described = fixture.tree().description_of(node);
    assert_eq!(described, Some("Keyframes hidden before the start: 2, Keyframes hidden after the end: 13"));

    // A press on the box still picks the clip.
    fixture.click_at(boxes[1].center());
    assert!(seen.borrow().edits.iter().any(|edit| matches!(edit, TimelineEdit::Select { .. })), "{:?}", seen.borrow().edits);
}

/// A clip that shows no line (a picture clip) takes its counts from the model, is marked in the same way, and says
/// them.
#[trial]
fn a_clip_without_a_line_is_marked_with_the_models_counts() {
    let (mut fixture, model, _) = panel();
    fixture.record_paint();
    {
        let mut model = model.borrow_mut();
        (model.no_line, model.hidden) = (true, (3, 0));
    }
    for height in [60.0, 40.0] {
        model.borrow_mut().height = Some(height);
        fixture.settle();
        let (boxes, texts) = painted_marks(&mut fixture);
        assert!(boxes.len() == 1 && boxes[0].width() > 30.0, "one full box at the start, height {height}: {boxes:?}");
        let clip = fixture.by_label("alpha").expect("the clip").rect;
        assert!((boxes[0].left() - clip.left()).abs() < 0.5, "at the start: {boxes:?} in {clip:?}");
        assert!(texts.iter().any(|text| text == "3"), "{texts:?}");
        let node = fixture.by_label("alpha").expect("the clip").node;
        assert_eq!(fixture.tree().description_of(node), Some("Keyframes hidden before the start: 3"));
    }
}

/// A row lower than the limit shows its clips' fill and name alone, the name centred in the clip: no line, no keys, no
/// box. One point higher everything is there.
#[trial]
fn a_small_row_shows_only_the_clip_and_its_name() {
    let (mut fixture, model, seen) = panel();
    fixture.record_paint();
    seen.borrow_mut().compact_below = 37.0;
    model.borrow_mut().hidden = (1, 1);
    for height in [37.0, 36.0, 24.0] {
        model.borrow_mut().height = Some(height);
        fixture.settle();
        seen.borrow().faces.borrow_mut().clear();
        let clip = fixture.by_label("alpha").expect("the clip").rect;
        let name = fixture.texts().iter().find(|run| run.text == "alpha").expect("the clip's name").rect;
        let boxes = painted_marks(&mut fixture).0;
        let small = height < 37.0;
        assert_eq!(fixture.tree().find_key("timeline.clip.1.volume").is_empty(), small, "the line at height {height}");
        assert_eq!(boxes.len(), if small { 0 } else { 2 }, "the boxes at height {height}: {boxes:?}");
        let face = seen.borrow().faces.borrow().last().expect("the content painter ran").clone();
        assert_eq!(face.compact, small, "what the host is told at height {height}");
        if small {
            assert!((name.center().y - clip.center().y).abs() <= 1.5, "height {height}: name {name:?} in {clip:?}");
            for (what, rect) in [("name band", face.name_band), ("clear band", face.clear_band), ("picture", face.picture)] {
                let whole = (rect.min - clip.min).length() < 0.5 && (rect.max - clip.max).length() < 0.5;
                assert!(whole, "height {height}: the {what} is the whole clip: {rect:?}, {clip:?}");
            }
        }
    }
}

/// On a small row what is not painted takes no pointer: a press where the line and a key would stand picks the clip,
/// and the Pen adds no key there.
#[trial]
fn a_small_rows_hidden_line_takes_no_pointer() {
    let (mut fixture, model, seen) = panel();
    model.borrow_mut().height = Some(36.0);
    fixture.settle();
    // Where the line and a key of it stand while the row shows them.
    let place = Place::of(&fixture);
    let (key, level) = (place.at(3.0), place.at(4.0));
    seen.borrow_mut().compact_below = 37.0;
    for tool in [TimelineTool::Selection, TimelineTool::Pen] {
        seen.borrow_mut().tool = tool;
        seen.borrow_mut().edits.clear();
        model.borrow_mut().selection.clear();
        fixture.settle();
        for at in [key, level] {
            fixture.click_at(at);
            fixture.settle();
        }
        fixture.drag_hold_at(level, vec2(0.0, -6.0));
        fixture.release_at(level + vec2(0.0, -6.0));
        fixture.settle();
        assert!(line_events(&seen.borrow()).is_empty(), "{tool:?}: {:?}", line_events(&seen.borrow()));
        if tool == TimelineTool::Selection {
            assert!(seen.borrow().edits.iter().any(|edit| matches!(edit, TimelineEdit::Select { .. })), "the press picks the clip");
        }
    }
}

/// A Pen box swept over a small row takes none of the keys the row does not show. A caption row lower than the limit
/// is not small: it shows its line, and the box takes its key.
#[trial]
fn a_pen_box_on_a_small_row_selects_no_hidden_key() {
    let (mut fixture, model, seen) = panel();
    model.borrow_mut().height = Some(36.0);
    seen.borrow_mut().tool = TimelineTool::Pen;
    fixture.settle();
    let clip = fixture.by_label("alpha").expect("the clip").rect;
    let x = |at: f64| clip.left() + (at - CLIP_START) as f32 * POINTS_PER_SECOND as f32;
    let (from, to) = (pos2(x(2.5), clip.top() + 2.0), pos2(x(3.5), clip.bottom() - 2.0));
    let (audio, caption) = (TrackKind::Audio, TrackKind::Caption);
    for (kind, compact_below, want) in [(audio, 0.0, vec![3.0]), (audio, 37.0, Vec::new()), (caption, 0.0, vec![3.0]), (caption, 37.0, vec![3.0])] {
        model.borrow_mut().kind = kind;
        seen.borrow_mut().compact_below = compact_below;
        for key in &mut model.borrow_mut().keys {
            key.selected = false;
        }
        fixture.settle();
        fixture.drag_hold_at(from, to - from);
        fixture.frame(vec![pointer::moved(to)]);
        fixture.release_at(to);
        fixture.settle();
        assert_eq!(selected(&model), want, "a box on a {kind:?} row, rows small below {compact_below}");
    }
}

/// Every dark filled rect painted: a small row's lines down its clips' starts, where no clip hides a key.
fn dark_rects(fixture: &mut Fixture) -> Vec<Rect> {
    fn walk(shape: &Shape, found: &mut Vec<Rect>) {
        match shape {
            Shape::Vec(children) => children.iter().for_each(|child| walk(child, found)),
            Shape::Rect(face) if face.fill == Color32::BLACK => found.push(face.rect),
            _ => {}
        }
    }
    let mut found = Vec::new();
    let mut painted = fixture.frame(Vec::new()).take_paint().expect("a painted frame");
    painted.shapes.iter().for_each(|clipped| walk(&clipped.shape, &mut found));
    painted.textures_delta.clear();
    found
}

/// On a small row a dark line stands at the start of a clip that touches another, over the row's height; a row exactly at the
/// limit has none.
#[trial]
fn a_small_row_divides_touching_clips_with_a_dark_line() {
    let (mut fixture, model, seen) = panel();
    fixture.record_paint();
    seen.borrow_mut().compact_below = 37.0;
    model.borrow_mut().next = Some((CLIP_END, 8.0));
    for height in [36.0, 37.0] {
        model.borrow_mut().height = Some(height);
        fixture.settle();
        let next = fixture.by_label("gamma").expect("the second clip").rect;
        let lines = dark_rects(&mut fixture);
        let at_start = lines.iter().filter(|line| (line.left() - next.left()).abs() <= 1.0).collect::<Vec<_>>();
        if height < 37.0 {
            assert!(
                matches!(at_start.as_slice(), [line] if line.left() > next.left() - 0.5 && line.width() > 0.5 && line.width() < next.width() / 10.0
                    && (line.height() - next.height()).abs() < 0.5),
                "one narrow dark line inside {next:?}: {lines:?}"
            );
        } else {
            assert!(lines.is_empty(), "a taller row keeps its hairline: {lines:?}");
        }
    }
}

/// Touching clips too narrow for the dark line keep their fill: neither their own line nor a neighbour's covers them.
#[trial]
fn narrow_clips_on_a_small_row_are_not_covered_by_the_dark_lines() {
    let (mut fixture, model, seen) = panel();
    fixture.record_paint();
    seen.borrow_mut().compact_below = 37.0;
    model.borrow_mut().height = Some(36.0);
    // Two points wide each, at 40 points a second: two of them in a run, then one before a wide clip.
    let first = (CLIP_END, CLIP_END + 0.05);
    for (next, narrow) in [((first.1, first.1 + 0.05), ["beta", "gamma"].as_slice()), ((first.1, 8.0), ["beta"].as_slice())] {
        (model.borrow_mut().over, model.borrow_mut().next) = (Some(first), Some(next));
        fixture.settle();
        let lines = dark_rects(&mut fixture);
        for label in narrow {
            let clip = fixture.by_label(label).expect("the narrow clip").rect;
            assert!((clip.width() - 2.0).abs() < 0.1, "premise: {clip:?}");
            let over = lines.iter().filter(|line| line.right() > clip.left() + 0.01 && line.left() < clip.right() - 0.01).collect::<Vec<_>>();
            assert!(over.is_empty(), "{label} {clip:?} is under {over:?}");
        }
    }
}

/// A caption row lower than the limit keeps its look: its name where it was, and no dark line between neighbours.
#[trial]
fn a_low_caption_row_keeps_its_look() {
    let (mut fixture, model, seen) = panel();
    fixture.record_paint();
    {
        let mut model = model.borrow_mut();
        (model.kind, model.height, model.next) = (TrackKind::Caption, Some(24.0), Some((CLIP_END, 8.0)));
    }
    let mut looks = Vec::new();
    for compact_below in [0.0, 37.0] {
        seen.borrow_mut().compact_below = compact_below;
        fixture.settle();
        seen.borrow().faces.borrow_mut().clear();
        let name = fixture.texts().iter().find(|run| run.text == "alpha").expect("the name").rect;
        let lines = dark_rects(&mut fixture);
        let face = seen.borrow().faces.borrow().last().expect("the content painter ran").clone();
        looks.push((name, lines, face.compact, face.name_band, face.picture));
    }
    assert_eq!(looks[0], looks[1], "the limit changes nothing on a caption row");
}

/// A long name ends before the box at the clip's end, and a host's content painter is told where the boxes begin.
#[trial]
fn the_name_and_the_hosts_badge_end_before_the_box_at_the_end() {
    let (mut fixture, model, seen) = panel();
    fixture.record_paint();
    let long = "a name that runs on far past the end of its clip ".repeat(8);
    {
        let mut model = model.borrow_mut();
        (model.height, model.hidden, model.long_name) = (Some(60.0), (0, 2), Some(long));
    }
    fixture.settle();
    seen.borrow().faces.borrow_mut().clear();
    let boxes = painted_marks(&mut fixture).0;
    assert_eq!(boxes.len(), 1, "{boxes:?}");
    let name = fixture.texts().iter().find(|run| run.text.starts_with("a name")).expect("the name").rect;
    assert!(name.right() <= boxes[0].left(), "name {name:?}, box {boxes:?}");
    let seen = seen.borrow();
    let faces = seen.faces.borrow();
    let face = faces.last().expect("the content painter ran");
    let (band, clear) = (face.name_band, face.clear_band);
    assert!((clear.right() - boxes[0].left()).abs() < 0.5 && clear.right() < band.right(), "{clear:?} of {band:?}, box {boxes:?}");
}

/// A panel whose rows are small below 37 points, `height` high, with a transition from `start` to `end` seconds over the
/// clip's start.
fn with_transition(height: f32, start: f64, end: f64) -> (Fixture, Rc<RefCell<Model>>, Rc<RefCell<Seen>>) {
    let (mut fixture, model, seen) = panel();
    fixture.record_paint();
    seen.borrow_mut().compact_below = 37.0;
    {
        let mut model = model.borrow_mut();
        model.height = Some(height);
        let span = TimeRange::from_bounds(seconds(start), seconds(end));
        model.transitions = vec![TransitionInfo::new(1, span, seconds(CLIP_START)).name("Dissolve")];
    }
    fixture.settle();
    (fixture, model, seen)
}

/// The white bars painted on the bottom edge of `clip`.
fn bars(fixture: &mut Fixture, clip: Rect) -> Vec<Rect> {
    fn walk(shape: &Shape, found: &mut Vec<Rect>) {
        match shape {
            Shape::Vec(children) => children.iter().for_each(|child| walk(child, found)),
            Shape::Rect(face) if face.fill == Color32::WHITE => found.push(face.rect),
            _ => {}
        }
    }
    let mut found = Vec::new();
    let mut painted = fixture.frame(Vec::new()).take_paint().expect("a painted frame");
    painted.shapes.iter().for_each(|clipped| walk(&clipped.shape, &mut found));
    painted.textures_delta.clear();
    found.retain(|bar| (bar.bottom() - clip.bottom()).abs() < 1.5);
    found
}

/// On a small row a transition is a bar along the bottom of the clips over its own width, clear of the name; a row
/// exactly at the limit draws it as before.
#[trial]
fn a_small_rows_transition_is_a_bar_at_the_bottom() {
    for height in [24.0, 36.0] {
        let (mut fixture, _, _) = with_transition(height, 1.0, 3.0);
        let clip = fixture.by_label("alpha").expect("the clip").rect;
        let found = bars(&mut fixture, clip);
        assert!(found.len() == 1 && found[0].height() > 1.0 && found[0].height() < clip.height() / 4.0, "one low bar at {height}: {found:?}");
        assert!((found[0].width() - 2.0 * POINTS_PER_SECOND as f32).abs() < 1.0, "its true width: {found:?}");
        let name = fixture.texts().iter().find(|run| run.text == "alpha").expect("the name").rect;
        assert!(name.bottom() <= found[0].top() - 1.0, "name {name:?}, bar {found:?}");
    }
    let (mut fixture, _, _) = with_transition(37.0, 1.0, 3.0);
    let clip = fixture.by_label("alpha").expect("the clip").rect;
    assert!(bars(&mut fixture, clip).is_empty(), "a taller row draws no bar");
    assert!(fixture.texts().iter().any(|run| run.text == "Dissolve"), "a taller row draws the transition's box, with its name");
}

/// The bar of a copied transition marks where the drop will land, so it is in the drop line; a selected one is not a
/// drop place and is in the accent.
#[trial]
fn a_small_rows_copy_ghost_is_in_the_drop_line_and_a_selection_is_not() {
    let (accent, drop) = (Color32::from_rgb(0x2a, 0x63, 0xd4), Color32::from_rgb(0x4c, 0x93, 0xf5));
    for (copy, selected, expected, other) in [(true, false, drop, accent), (true, true, drop, accent), (false, true, accent, drop)] {
        let (mut fixture, model, _) = with_transition(30.0, 1.0, 3.0);
        fixture.theme(Mode::Dark, Contrast::Standard).theme_id(ThemeId::parse("craft.charcoal").expect("a theme id"));
        {
            let mut model = model.borrow_mut();
            let info = model.transitions[0].clone().copy(copy).selected(selected);
            model.transitions = vec![info];
        }
        fixture.settle();
        let clip = fixture.by_label("alpha").expect("the clip").rect;
        let on_the_bar: Vec<Color32> = fixture
            .frame_shapes()
            .iter()
            .filter_map(|shape| match shape {
                Shape::Rect(face) if (face.rect.bottom() - clip.bottom()).abs() < 1.5 => Some(face.fill),
                _ => None,
            })
            .collect();
        assert!(on_the_bar.contains(&expected) && !on_the_bar.contains(&other), "copy {copy}, selected {selected}: {on_the_bar:?}");
    }
}

/// A transition too short to see keeps a bar wide enough to see.
#[trial]
fn a_very_short_transition_keeps_a_bar() {
    let (start, end) = (1.0, 1.005);
    let (mut fixture, _, _) = with_transition(36.0, start, end);
    let clip = fixture.by_label("alpha").expect("the clip").rect;
    let found = bars(&mut fixture, clip);
    let span = ((end - start) * POINTS_PER_SECOND) as f32;
    assert!(found.len() == 1 && found[0].width() > 1.0 && found[0].width() > span, "wider than its {span} points: {found:?}");
}

/// The lowest 10 points of a small row are the transition's, over its width; above them the clip answers as if there
/// were none. The bar is higher while the pointer is on it, on the cut too and through a roll drag; the selected one is
/// higher as well, in another colour, with a post at each end.
#[trial]
fn a_small_rows_transition_takes_presses_in_its_lowest_points() {
    let (mut fixture, model, seen) = with_transition(36.0, 1.0, 3.0);
    let clip = fixture.by_label("alpha").expect("the clip").rect;
    let bar = bars(&mut fixture, clip)[0];
    // Inside the clip and the transition, clear of the clip's edge and the transition's own ends.
    let inside = clip.left() + bar.right().min(clip.right()).mul_add(0.5, -clip.left() * 0.5);
    let picked = |seen: &Seen| seen.edits.iter().any(|edit| matches!(edit, TimelineEdit::SelectTransitions(_)));
    fixture.click_at(pos2(inside, clip.bottom() - 14.0));
    fixture.settle();
    assert!(!picked(&seen.borrow()), "above the zone: {:?}", seen.borrow().edits);
    assert!(seen.borrow().edits.iter().any(|edit| matches!(edit, TimelineEdit::Select { .. })), "the clip is picked: {:?}", seen.borrow().edits);
    seen.borrow_mut().edits.clear();
    fixture.click_at(pos2(inside, clip.bottom() - 7.0));
    fixture.settle();
    assert!(picked(&seen.borrow()), "in the zone: {:?}", seen.borrow().edits);

    seen.borrow_mut().edits.clear();
    let end = pos2(bar.right() - 2.0, clip.bottom() - 7.0);
    fixture.drag_hold_at(end, vec2(30.0, 0.0));
    fixture.release_at(end + vec2(30.0, 0.0));
    fixture.settle();
    assert!(seen.borrow().edits.iter().any(|edit| matches!(edit, TimelineEdit::Transition(_))), "{:?}", seen.borrow().edits);

    fixture.frame(vec![pointer::moved(pos2(inside, clip.bottom() - 6.0))]);
    fixture.settle();
    let hovered = bars(&mut fixture, clip);
    let raised = |bars: &[Rect]| bars.iter().any(|b| b.height() > bar.height() + 1.0 && b.width() > 10.0);
    assert!(raised(&hovered), "hovered: {hovered:?}");
    assert!(!hovered.iter().any(|b| b.width() < 10.0), "no posts while only hovered: {hovered:?}");
    // The cut is at the clip's start.
    let cut = pos2(clip.left(), clip.bottom() - 6.0);
    fixture.frame(vec![pointer::moved(cut)]);
    fixture.settle();
    let on_cut = bars(&mut fixture, clip);
    assert!(raised(&on_cut), "the pointer on the cut: {on_cut:?}");
    model.borrow_mut().transitions[0].roll = TimeRange::from_bounds(seconds(1.0), seconds(3.0));
    fixture.settle();
    seen.borrow_mut().edits.clear();
    fixture.drag_hold_at(cut, vec2(30.0, 0.0));
    let rolled = seen.borrow().edits.iter().any(|edit| matches!(edit, TimelineEdit::Transition(_)));
    assert!(rolled, "premise: the cut is being rolled: {:?}", seen.borrow().edits);
    let rolling = bars(&mut fixture, clip);
    assert!(raised(&rolling), "during a roll drag: {rolling:?}");
    fixture.release_at(cut + vec2(30.0, 0.0));
    fixture.frame(vec![pointer::moved(pos2(clip.right() + 50.0, clip.top()))]);
    fixture.settle();
    let resting = bars(&mut fixture, clip);
    assert!(!resting.is_empty() && !raised(&resting), "the pointer gone: {resting:?}");
    model.borrow_mut().transitions[0].selected = true;
    fixture.settle();
    let selected = painted_bars_of_any_colour(&mut fixture, clip);
    let post = |b: &&Rect| b.width() < 10.0 && b.height() > bar.height() * 2.0;
    assert_eq!(selected.iter().filter(post).count(), 2, "a post at each end: {selected:?}");
    assert!(raised(&selected), "the selected bar is higher: {selected:?}");
    let white = bars(&mut fixture, clip);
    assert!(white.is_empty(), "the selected bar is not the resting one's white: {white:?}");
}

/// Every filled rect standing on the bottom edge of `clip`, of any colour but the dark edge.
fn painted_bars_of_any_colour(fixture: &mut Fixture, clip: Rect) -> Vec<Rect> {
    fn walk(shape: &Shape, found: &mut Vec<Rect>) {
        match shape {
            Shape::Vec(children) => children.iter().for_each(|child| walk(child, found)),
            Shape::Rect(face) if face.fill != Color32::BLACK && face.fill != Color32::TRANSPARENT && face.rect.height() < 12.0 => {
                found.push(face.rect);
            }
            _ => {}
        }
    }
    let mut found = Vec::new();
    let mut painted = fixture.frame(Vec::new()).take_paint().expect("a painted frame");
    painted.shapes.iter().for_each(|clipped| walk(&clipped.shape, &mut found));
    painted.textures_delta.clear();
    found.retain(|bar| (bar.bottom() - clip.bottom()).abs() < 1.5);
    found
}
