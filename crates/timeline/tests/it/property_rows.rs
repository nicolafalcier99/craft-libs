//! The property rows: gestures that cross rows, a row's label, a disabled row and a detail row.

use std::cell::RefCell;
use std::rc::Rc;

use craft_behavior::{ColumnKey, EditEvent, Selection, SelectionModel};
use craft_timeline::ui::property_rows::{LANE, LIST};
use craft_timeline::ui::{
    Cell, GraphCurve, GraphEditor, GraphKey, GraphLayout, GraphRange, KeyframeId, KeyframeInterpolation, KeyframeMark, PropertyRowInfo, PropertyRows,
    RowEvent, RowKey, RowKind,
};
use craft_timeline::{FrameRate, Tick, TimeFormat, TimeRange, TimeView, format_time};
use craft_ui::contract::{Bind, CollectionEvent, Outcome as _, Props as _, Role, Show as _, ShowContainer as _};
use craft_ui::layout_components::Stack;
use craft_ui::menu::{Menu, MenuItem};
use craft_ui::runtime::env::Direction;
use craft_ui::testing::{Fixture, Target, pointer, trial};
use craft_ui::text::NumberField;
use egui::{Key, Modifiers, Pos2, Rect, pos2, vec2};

const POINTS_PER_SECOND: f64 = 50.0;
const LIST_WIDTH: f32 = 220.0;
const ROOM: egui::Vec2 = vec2(900.0, 420.0);

fn seconds(at: f64) -> Tick {
    Tick::from_seconds_f64(at)
}

fn format() -> TimeFormat {
    TimeFormat::timecode(FrameRate::FPS_24)
}

/// One row of a fixture: its key, name, keys as (id, seconds), the range its keys may move in and whether it is on. A
/// detail row with keys shows them on an inline graph, each with handles [`LIMB`] seconds long.
struct Spec {
    key: u64,
    label: &'static str,
    keys: Vec<(u64, f64)>,
    bounds: Option<(f64, f64)>,
    enabled: bool,
    detail: bool,
}

fn spec(key: u64, label: &'static str, keys: &[(u64, f64)]) -> Spec {
    Spec { key, label, keys: keys.to_vec(), bounds: None, enabled: true, detail: false }
}

/// How long the handles of a graph's keys are, in seconds.
const LIMB: f64 = 0.5;

/// What a fixture's rows reported.
type SeenRow = (RowKey, Rect, Vec<(ColumnKey, Rect)>);

struct Seen {
    selection: Selection<KeyframeId>,
    key_drag: Tick,
    deltas: Vec<Tick>,
    gesture: Vec<EditEvent<Tick>>,
    events: Vec<(RowKey, RowEvent)>,
    rows: Vec<SeenRow>,
    /// Each output's open context menu key; a key's menu hangs from its opener while it is reported.
    opener: Vec<Option<u64>>,
    /// The rows' time view after the last pass.
    view: TimeView,
    /// The grid the rows' key drags land on in place of the frames.
    grid: Option<FrameRate>,
    /// The room the lanes leave at their left and right edges ([`PropertyRows::lane_margins`]).
    margins: (f32, f32),
    /// The earliest time the host's view shows ([`PropertyRows::start`]).
    start: Option<Tick>,
    /// Whether the graphs' curves run level.
    level: bool,
    /// Whether the lanes keep the view they are given, as a host holds them under a press.
    still: bool,
    playhead: Tick,
    /// The view the next pass starts from, in place of the one the rows left.
    jump: Option<TimeView>,
    /// The rect of the last inline graph's response.
    graph: Rect,
    /// Whether a handle of a graph was dragged.
    limb_moved: bool,
}

impl Seen {
    fn new(selected: &[u64]) -> Self {
        let items: Vec<KeyframeId> = selected.iter().map(|id| KeyframeId::new(*id)).collect();
        Seen {
            selection: Selection::new(items.clone(), items.last().copied(), items.last().copied()),
            key_drag: Tick::ZERO,
            deltas: Vec::new(),
            gesture: Vec::new(),
            events: Vec::new(),
            rows: Vec::new(),
            opener: Vec::new(),
            view: TimeView::new(Tick::ZERO, POINTS_PER_SECOND),
            grid: None,
            margins: (0.0, 0.0),
            start: None,
            level: false,
            still: false,
            playhead: Tick::ZERO,
            jump: None,
            graph: Rect::NOTHING,
            limb_moved: false,
        }
    }

    fn cell(&self, row: u64, column: &ColumnKey) -> Rect {
        let (_, _, cells) = self.rows.iter().find(|(key, _, _)| *key == RowKey::new(row)).unwrap_or_else(|| panic!("row {row} is not shown"));
        cells.iter().find(|(key, _)| key == column).map(|(_, rect)| *rect).unwrap_or_else(|| panic!("row {row} has no {column:?} cell"))
    }

    /// Where the key at `at` seconds of `row` sits.
    fn key_at(&self, row: u64, at: f64) -> Pos2 {
        let lane = self.lane(row);
        pos2(self.view.x_of(seconds(at), lane.left()), lane.center().y)
    }

    /// Where `row`'s lane shows its time: its cell less the margins.
    fn lane(&self, row: u64) -> Rect {
        let cell = self.cell(row, &LANE);
        Rect::from_min_max(cell.min + vec2(self.margins.0, 0.0), cell.max - vec2(self.margins.1, 0.0))
    }

    fn pressed_a_row(&self) -> bool {
        self.events.iter().any(|(_, event)| *event == RowEvent::Pressed)
    }

    fn selected(&self) -> Vec<u64> {
        let mut ids: Vec<u64> = self.selection.items.iter().map(|id| id.get()).collect();
        ids.sort_unstable();
        ids
    }
}

/// The curve of a detail row's graph: through its keys, from 0 at the first to 100 at the last, or `level` at 50.
fn curve(spec: &Spec, level: bool) -> GraphCurve {
    let last = spec.keys.len().saturating_sub(1).max(1) as f64;
    let value = |n: usize| if level { 50.0 } else { 100.0 * n as f64 / last };
    let points: Vec<(Tick, f64)> = spec.keys.iter().enumerate().map(|(n, (_, at))| (seconds(*at), value(n))).collect();
    let key = |((id, at), (time, value)): (&(u64, f64), &(Tick, f64))| {
        GraphKey::new(KeyframeId::new(*id), *time, *value, KeyframeInterpolation::Bezier)
            .handles((seconds(at - LIMB), *value), (seconds(at + LIMB), *value))
    };
    let keys = spec.keys.iter().zip(&points).map(key).collect();
    GraphCurve::new(1, spec.label, points, keys)
}

/// Property rows (or a detail row) over `specs`, with `selected` keys selected; a detail row's list cell is
/// `detail_height` tall.
fn rows_in(specs: Vec<Spec>, selected: &[u64], detail_height: f32) -> (Fixture, Rc<RefCell<Seen>>) {
    rows_with(specs, selected, detail_height, Rc::new(std::cell::Cell::new(None)))
}

/// `rows_in`, with the row keyed by `off` turned off while it holds one.
fn rows_with(specs: Vec<Spec>, selected: &[u64], detail_height: f32, off: Rc<std::cell::Cell<Option<u64>>>) -> (Fixture, Rc<RefCell<Seen>>) {
    let seen = Rc::new(RefCell::new(Seen::new(selected)));
    let shown = seen.clone();
    let view = Rc::new(RefCell::new(TimeView::new(Tick::ZERO, POINTS_PER_SECOND)));
    let mut fixture = Fixture::new(move |ui| {
        let (mut seen, mut view) = (shown.borrow_mut(), view.borrow_mut());
        *view = seen.jump.take().unwrap_or(*view);
        let marks: Vec<Vec<KeyframeMark>> = specs
            .iter()
            .map(|spec| {
                spec.keys.iter().map(|(id, at)| KeyframeMark::new(KeyframeId::new(*id), seconds(*at), KeyframeInterpolation::Linear)).collect()
            })
            .collect();
        let rows: Vec<PropertyRowInfo<'_>> = specs
            .iter()
            .zip(&marks)
            .map(|(spec, keys)| {
                let kind = if spec.detail { RowKind::Detail } else { RowKind::property(Some(true), None, None, false) };
                let row = PropertyRowInfo::new(RowKey::new(spec.key), kind, spec.label.to_owned())
                    .keys(keys)
                    .enabled(spec.enabled && off.get() != Some(spec.key));
                match spec.bounds {
                    Some((start, end)) => row.bounds(TimeRange::from_bounds(seconds(start), seconds(end))),
                    None => row,
                }
            })
            .collect();
        let curves: Vec<Option<[GraphCurve; 1]>> =
            specs.iter().map(|spec| (spec.detail && !spec.keys.is_empty()).then(|| [curve(spec, seen.level)])).collect();
        let mut graphed = None;
        let selection = seen.selection.clone();
        let (grid, (left, right), playhead) = (seen.grid, seen.margins, seen.playhead);
        let shown_view = if seen.still { Bind::given(*view) } else { Bind::bound(&mut *view) };
        let start = seen.start;
        let out = PropertyRows::new("Rows", &rows, &selection, Bind::bound(&mut seen.key_drag), shown_view, format(), seconds(10.0))
            .start(start)
            .list_width(LIST_WIDTH)
            .grid(grid)
            .lane_margins(left, right)
            .playhead(playhead)
            .show(ui, |ui, key, cell| {
                if matches!(cell, Cell::DetailList) {
                    ui.allocate_space(vec2(10.0, detail_height));
                }
                let row = specs.iter().position(|spec| RowKey::new(spec.key) == key);
                if let (Cell::DetailLane, Some(curves)) = (cell, row.and_then(|row| curves[row].as_ref())) {
                    // in a body of its own, as a host stacks the graph over its grip
                    Stack::new().fill_width().show(ui, |ui, _| {
                        let graph = GraphEditor::new("Graph", Bind::given(GraphRange::default()), curves, &selection);
                        graphed = Some(graph.layout(GraphLayout::Inline).show(ui));
                    });
                }
            });
        if let Some(change) = out.keys.select.clone().or(graphed.as_ref().and_then(|graph| graph.selection.clone())) {
            seen.selection.apply(change);
        }
        if let Some(graph) = &graphed {
            seen.graph = graph.response().rect;
            seen.limb_moved |= graph.handle_moved.is_some();
        }
        seen.gesture.extend(out.keys.delta.clone());
        if let Some(&delta) = out.keys.delta.as_ref().and_then(EditEvent::value) {
            seen.deltas.push(delta);
        }
        for event in &out.items.events {
            if let CollectionEvent::Item(key, row) = event {
                seen.events.push((*key, row.clone()));
            }
        }
        seen.rows = out.items.shown.iter().map(|row| (row.key, row.rect, row.cells.clone())).collect();
        seen.view = *view;
        seen.opener.push(out.context_opener.as_ref().map(|(key, _)| key.get()));
        if let Some((_, opener)) = &out.context_opener {
            Menu::context("Keyframe", opener).show(ui, |ui, _| {
                MenuItem::new("Delete").show(ui);
            });
        }
    });
    fixture.room(ROOM);
    fixture.settle();
    (fixture, seen)
}

/// A turn of the wheel with Alt held at `over`, and the frames its zoom eases in.
fn zoom_over(fixture: &mut Fixture, over: Pos2) {
    let turn = egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::Vec2::Y * 100.0,
        phase: egui::TouchPhase::Move,
        modifiers: Modifiers::ALT,
        source: egui::MouseWheelSource::Wheel,
    };
    fixture.frame(vec![pointer::moved(over)]);
    fixture.hold(Modifiers::ALT).frame(vec![turn]).hold(Modifiers::NONE);
    for _ in 0..30 {
        fixture.advance(1.0 / 60.0).frame(Vec::new());
    }
}

/// Alt with the wheel zooms the rows' time also with the pointer over the list of names: only the full timeline panel
/// takes that wheel for its track heights, and rows have nothing else to do with it.
#[trial]
fn alt_with_the_wheel_over_the_list_of_names_zooms_the_rows_time() {
    let (mut fixture, seen) = rows_in(vec![spec(1, "Position", &[(11, 1.0)]), spec(2, "Scale", &[(21, 2.0)])], &[], 0.0);
    let turn = zoom_over;
    let before = seen.borrow().view.points_per_second;
    let over_lane = seen.borrow().cell(1, &LANE).center();
    turn(&mut fixture, over_lane);
    let in_lane = seen.borrow().view.points_per_second;
    assert_ne!(in_lane, before, "premise: over the lane the wheel zooms");
    let over_names = seen.borrow().cell(1, &LIST).center();
    turn(&mut fixture, over_names);
    let in_names = seen.borrow().view.points_per_second;
    assert_eq!(in_names > in_lane, in_lane > before, "over the names the same turn zooms the same way: {before}, {in_lane}, {in_names}");
    assert_ne!(in_names, in_lane, "over the names the wheel zooms too");
}

/// A drag that starts in the empty part of one lane and sweeps down over two more selects the keys it covers in all
/// three rows, and no key outside it.
#[trial]
fn a_marquee_over_three_rows_selects_keys_of_all_three() {
    let specs = vec![
        spec(1, "Position", &[(11, 2.0), (12, 4.0)]),
        spec(2, "Scale", &[(21, 2.0), (22, 4.0)]),
        spec(3, "Rotation", &[(31, 2.0), (32, 4.0), (33, 8.0)]),
    ];
    let (mut fixture, seen) = rows_in(specs, &[], 0.0);
    let (from, to) = {
        let seen = seen.borrow();
        (seen.key_at(1, 1.0), seen.key_at(3, 4.5))
    };
    fixture.drag_at(from, to - from);
    assert_eq!(seen.borrow().selected(), vec![11, 12, 21, 22, 31, 32], "every key inside the sweep, in every row; 33 lies outside it");
}

/// A secondary click on a key reports it with the response its menu hangs from, and every later frame reports it again
/// while that menu stays open, input or none; once Escape closes the menu nothing is reported.
#[trial]
fn a_keys_menu_opener_is_reported_each_pass_until_its_menu_closes() {
    let (mut fixture, seen) = rows_in(vec![spec(1, "Position", &[(11, 2.0)]), spec(2, "Scale", &[(21, 4.0)])], &[], 0.0);
    let at = seen.borrow().key_at(2, 4.0);
    fixture.frame(vec![pointer::moved(at)]);
    fixture.frame_held(vec![pointer::secondary(at, true)]);
    fixture.frame(vec![pointer::secondary(at, false)]);
    assert!(fixture.by_label("Delete").is_some(), "the key's menu opened");
    seen.borrow_mut().opener.clear();
    fixture.frame(Vec::new());
    fixture.frame(vec![pointer::moved(at + vec2(5.0, 0.0))]);
    let held = std::mem::take(&mut seen.borrow_mut().opener);
    assert!(!held.is_empty() && held.iter().all(|key| *key == Some(21)), "each output while the menu is open names the key: {held:?}");
    fixture.key(Key::Escape, Modifiers::NONE);
    fixture.frame(Vec::new());
    assert!(fixture.by_label("Delete").is_none(), "Escape closed the menu");
    seen.borrow_mut().opener.clear();
    fixture.frame(Vec::new());
    assert!(seen.borrow().opener.iter().all(Option::is_none), "a closed menu has no opener");
}

/// Two rows with a selected key each, and a third row's key as a snap target.
fn grouped(bounds_of_second: Option<(f64, f64)>) -> Vec<Spec> {
    let mut second = spec(2, "Scale", &[(21, 3.0)]);
    second.bounds = bounds_of_second;
    vec![spec(1, "Position", &[(11, 2.0)]), second, spec(3, "Rotation", &[(31, 5.0)])]
}

/// The delta the last drag committed.
fn committed(seen: &Rc<RefCell<Seen>>) -> Tick {
    match seen.borrow().gesture.last() {
        Some(EditEvent::Commit { after, .. }) => *after,
        other => panic!("the drag did not commit: {other:?}"),
    }
}

/// One selection across rows moves by one delta that the tightest lane's range limits; Shift snaps to a key of another
/// row within the reach and not farther, and a snap never takes the delta past the range.
#[trial]
fn a_group_drag_moves_every_row_snaps_to_another_rows_key_and_not_beyond_the_clamp() {
    let frame = FrameRate::FPS_24.tick_of(1);

    // The second row's keys stay inside 0..4 s: its key at 3 s allows one second, for every selected key.
    let (mut fixture, seen) = rows_in(grouped(Some((0.0, 4.0))), &[11, 21], 0.0);
    let from = seen.borrow().key_at(1, 2.0);
    fixture.drag_at(from, vec2(100.0, 0.0));
    let delta = committed(&seen);
    assert!(delta > Tick::ZERO && delta <= seconds(1.0), "two seconds asked, the other row's range allows one: {delta:?}");
    assert_eq!(seen.borrow().selected(), vec![11, 21], "the drag moves the selection and leaves it as it was");

    // Shift near the third row's key at 5 s snaps the first row's key to it: a delta of 3 s.
    let (mut fixture_snap, seen_snap) = rows_in(grouped(None), &[11], 0.0);
    let from = seen_snap.borrow().key_at(1, 2.0);
    fixture_snap.hold(Modifiers::SHIFT);
    fixture_snap.drag_at(from, vec2(146.0, 0.0));
    assert_eq!(committed(&seen_snap), seconds(3.0), "4 points from the other row's key: snapped to it");

    // Far from every key only the frame grid applies.
    let (mut fixture_far, seen_far) = rows_in(grouped(None), &[11], 0.0);
    let from = seen_far.borrow().key_at(1, 2.0);
    fixture_far.hold(Modifiers::SHIFT);
    fixture_far.drag_at(from, vec2(100.0, 0.0));
    let far = committed(&seen_far);
    assert!((far.0 - seconds(2.0).0).abs() <= frame.0, "a second from the nearest key: the nearest frame to 2 s, got {far:?}");

    // The snap that the range forbids does not happen: with the range of one second the delta stays inside it.
    let (mut fixture_clamped, seen_clamped) = rows_in(grouped(Some((0.0, 4.0))), &[11, 21], 0.0);
    let from = seen_clamped.borrow().key_at(1, 2.0);
    fixture_clamped.hold(Modifiers::SHIFT);
    fixture_clamped.drag_at(from, vec2(146.0, 0.0));
    let clamped = committed(&seen_clamped);
    assert!(clamped <= seconds(1.0), "a snap to 5 s would need 3 s: the range holds the delta to one: {clamped:?}");
    drop((fixture, fixture_snap, fixture_far, fixture_clamped));
}

/// A key that already lies outside its row's range (a trim left it there) is not pulled in by a drag: it stays, or
/// moves back toward the range. One before the range does not push the keys dragged with it either.
#[trial]
fn a_key_outside_its_rows_range_stays_or_moves_in() {
    let dragged = |keys: &[(u64, f64)], grabbed: usize, by: f32| {
        let mut row = spec(1, "Scale", keys);
        row.bounds = Some((2.0, 8.0));
        let selected: Vec<u64> = keys.iter().map(|(id, _)| *id).collect();
        let (mut fixture, seen) = rows_in(vec![row], &selected, 0.0);
        let from = seen.borrow().key_at(1, keys[grabbed].1);
        fixture.drag_at(from, vec2(by, 0.0));
        committed(&seen)
    };
    let (after, before) = ([(11, 10.0)], [(11, 1.0)]);
    assert_eq!(dragged(&after, 0, 50.0), Tick::ZERO, "past the end: never further out");
    assert_eq!(dragged(&after, 0, -50.0), -seconds(1.0), "past the end: toward the range by as far as the pointer went");
    assert_eq!(dragged(&before, 0, -25.0), Tick::ZERO, "before the start: never further out");
    assert_eq!(dragged(&before, 0, 25.0), seconds(0.5), "before the start: toward the range by as far as the pointer went");

    let group = [(11, 1.0), (12, 5.0)];
    assert_eq!(dragged(&group, 1, -50.0), Tick::ZERO, "the key before the start holds the group from going further out");
    assert_eq!(dragged(&group, 1, 25.0), seconds(0.5), "and does not push it in");
    assert_eq!(dragged(&group, 1, 200.0), seconds(3.0), "the key inside still stops at the end");
}

/// The room the margin trials leave at the lanes' left and right edges: unlike each other, each wider than half a key,
/// the right one with the scroll bar's room as well.
const MARGINS: (f32, f32) = (14.0, 30.0);
/// A zoom at which the lanes show a little over a second.
const CLOSE: f64 = 500.0;

/// `rows_in` with [`MARGINS`] beside the lanes, showing the time from `start` at `points_per_second`.
fn rows_beside_margins(specs: Vec<Spec>, selected: &[u64], start: Tick, points_per_second: f64) -> (Fixture, Rc<RefCell<Seen>>) {
    let (mut fixture, seen) = rows_in(specs, selected, 0.0);
    seen.borrow_mut().margins = MARGINS;
    show_from(&mut fixture, &seen, start, points_per_second);
    (fixture, seen)
}

/// `rows_beside_margins` in a right-to-left interface, where the scroll bar and its wider margin stand at the left.
fn mirrored_rows_beside_margins(specs: Vec<Spec>, selected: &[u64]) -> (Fixture, Rc<RefCell<Seen>>) {
    let (mut fixture, seen) = rows_in(specs, selected, 0.0);
    seen.borrow_mut().margins = (MARGINS.1, MARGINS.0);
    fixture.direction(Direction::Rtl).settle();
    assert!(seen.borrow().cell(1, &LANE).right() <= seen.borrow().cell(1, &LIST).left() + 0.5, "premise: the lanes stand left of the list");
    (fixture, seen)
}

/// Shows the time from `start` at `points_per_second`.
fn show_from(fixture: &mut Fixture, seen: &Rc<RefCell<Seen>>, start: Tick, points_per_second: f64) {
    seen.borrow_mut().jump = Some(TimeView::new(start, points_per_second));
    fixture.frame(Vec::new());
    for _ in 0..30 {
        fixture.advance(1.0 / 60.0).frame(Vec::new());
    }
    assert_eq!(seen.borrow().view, TimeView::new(start, points_per_second), "premise: the rows keep the view they are given");
}

/// The time `points` past the right edge of `row`'s lane.
fn time_past_the_edge(seen: &Seen, points: f32) -> f64 {
    let lane = seen.lane(1);
    seen.view.time_at(lane.right() + points, lane.left()).seconds()
}

/// Lanes with margins start and end inside their cell by those margins, and Alt with the wheel zooms about the key
/// under the pointer, so the rows and what the host lines up over them agree on where a time stands.
#[trial]
fn lane_margins_inset_the_lanes_and_the_time_the_wheel_zooms_about() {
    for mirrored in [false, true] {
        let specs = vec![spec(1, "Scale", &[(11, 0.0), (12, 6.0)])];
        let (mut fixture, seen) =
            if mirrored { mirrored_rows_beside_margins(specs, &[]) } else { rows_beside_margins(specs, &[], Tick::ZERO, POINTS_PER_SECOND) };
        let (cell, margins, first, at) = {
            let seen = seen.borrow();
            (seen.cell(1, &LANE), seen.margins, seen.key_at(1, 0.0), seen.key_at(1, 6.0))
        };
        let lane = fixture.by_role(Role::LIST_BOX).into_iter().next().expect("the lane").rect;
        assert!((lane.left() - cell.left() - margins.0).abs() < 0.5, "the lane starts the left margin inside its cell: {lane:?} in {cell:?}");
        assert!((cell.right() - lane.right() - margins.1).abs() < 0.5, "and ends the right one before its end: {lane:?} in {cell:?}");

        // The key on the first time takes a press on its outer half, which stands in the margin.
        fixture.click_at(first - vec2(6.0, 0.0));
        assert_eq!(seen.borrow().selected(), vec![11], "the first key is whole");

        zoom_over(&mut fixture, at);
        let seen = seen.borrow();
        assert!(seen.view.points_per_second > POINTS_PER_SECOND, "premise: the wheel zoomed: {:?}", seen.view);
        assert!((seen.key_at(1, 6.0).x - at.x).abs() < 0.5, "the key under the pointer stays there: {at:?} then {:?}", seen.key_at(1, 6.0));
    }
}

/// The playhead stands in view only over the lanes: a jump to a time that would show in the margin scrolls it in, and
/// its line never runs down the margin, where the scroll bar stands.
#[trial]
fn the_playhead_never_stands_in_the_lanes_margin() {
    let (mut fixture, seen) = rows_beside_margins(vec![spec(1, "Scale", &[(11, 0.0)])], &[], Tick::ZERO, CLOSE);
    let past = time_past_the_edge(&seen.borrow(), 15.0);
    seen.borrow_mut().playhead = seconds(past);
    fixture.settle();
    {
        let seen = seen.borrow();
        let (at, lane) = (seen.key_at(1, past), seen.lane(1));
        assert!(at.x >= lane.left() && at.x <= lane.right(), "the jump scrolled the playhead into the lane: {at:?} in {lane:?}");
    }

    let line_at = |fixture: &mut Fixture, x: f32| {
        fixture.frame(Vec::new());
        fixture.shape_bounds().iter().any(|shape| (shape.center().x - x).abs() < 1.0 && shape.width() < 4.0 && shape.height() > ROOM.y / 2.0)
    };
    let at = seen.borrow().key_at(1, past);
    assert!(line_at(&mut fixture, at.x), "premise: the playhead's line shows in the lane");
    // The view moves under a playhead that stays: nothing reveals it.
    show_from(&mut fixture, &seen, Tick::ZERO, CLOSE);
    let at = seen.borrow().key_at(1, past);
    assert!(at.x > seen.borrow().lane(1).right(), "premise: its time lies in the margin: {at:?}");
    assert!(!line_at(&mut fixture, at.x), "no line runs down the margin");
}

/// A drag held at the lanes' right edge scrolls the time on, also one that began in the margin.
#[trial]
fn a_drag_at_the_lanes_edge_scrolls_the_time_from_the_edge_not_the_margins_end() {
    for from_margin in [false, true] {
        let (mut fixture, seen) = rows_beside_margins(vec![spec(1, "Scale", &[(11, 0.0)])], &[], Tick::ZERO, CLOSE);
        let lane = seen.borrow().lane(1);
        let edge = lane.right_center() - vec2(1.0, 0.0);
        let from = if from_margin { lane.right_center() + vec2(MARGINS.1 / 2.0, 0.0) } else { lane.center() };
        fixture.drag_hold_at(from, edge - from);
        for _ in 0..10 {
            fixture.advance(1.0 / 60.0).frame(Vec::new());
        }
        assert!(seen.borrow().view.start > Tick::ZERO, "the time scrolled on under the held drag, begun in the margin: {from_margin}");
        fixture.release_at(edge);
    }
}

/// In a zoomed view a key just past the lanes' end does not show in the margin, so it takes no press there and no
/// marquee; one exactly on the edge is whole and takes a press on both of its sides.
#[trial]
fn a_key_past_the_lanes_edge_stays_out_of_the_margin() {
    const PAST: f32 = 4.0;
    let (mut fixture, seen) = rows_beside_margins(vec![spec(1, "Scale", &[(11, 3.0)])], &[], Tick::ZERO, CLOSE);
    let width = seen.borrow().lane(1).width();
    let start_for = |points: f32| seconds(3.0) - Tick::from_seconds_f64(f64::from(width + points) / CLOSE);
    show_from(&mut fixture, &seen, start_for(PAST), CLOSE);
    let at = seen.borrow().key_at(1, 3.0);
    assert!((at.x - seen.borrow().lane(1).right() - PAST).abs() < 0.5, "premise: the key's time lies in the margin");
    fixture.click_at(at);
    assert!(seen.borrow().selected().is_empty(), "a press there takes no key");
    let marquee = vec2(-60.0, 6.0);
    fixture.drag_at(at + vec2(8.0, -3.0), marquee);
    assert!(seen.borrow().selected().is_empty(), "nor does a marquee over it");

    show_from(&mut fixture, &seen, start_for(0.0), CLOSE);
    let at = seen.borrow().key_at(1, 3.0);
    for side in [-6.0, 6.0] {
        seen.borrow_mut().selection = Selection::default();
        fixture.click_at(at + vec2(side, 0.0));
        assert_eq!(seen.borrow().selected(), vec![11], "the key on the edge is whole: {side} points from its middle");
    }
}

/// The margins belong to the lanes: a click there lets go of the selected keys as one on the empty lane does, presses no
/// row, and a marquee begun there takes the key at the edge from its outer side.
#[trial]
fn the_lanes_margins_take_the_clicks_and_marquees_of_the_empty_lane() {
    let (mut fixture, seen) = rows_beside_margins(vec![spec(1, "Scale", &[(11, 0.0), (12, 4.0)])], &[12], Tick::ZERO, POINTS_PER_SECOND);
    let cell = seen.borrow().cell(1, &LANE);
    for x in [cell.left() + 2.0, cell.right() - 2.0] {
        seen.borrow_mut().selection = Selection::new(vec![KeyframeId::new(12)], None, None);
        fixture.click_at(pos2(x, cell.center().y));
        assert!(seen.borrow().selected().is_empty(), "a click at {x} in {cell:?} lets go of the keys");
    }
    assert!(!seen.borrow().pressed_a_row(), "and presses no row: {:?}", seen.borrow().events);

    fixture.drag_at(cell.left_top() + vec2(2.0, 2.0), vec2(20.0, cell.height() - 4.0));
    assert_eq!(seen.borrow().selected(), vec![11], "a marquee from the outer side of the first key takes it");
}

/// Beside an open graph the margins are the graph's empty plot: a click there lets go of the selected keys and presses
/// no row, and a box begun there takes the key at the edge.
#[trial]
fn the_margins_beside_a_graph_take_the_clicks_and_boxes_of_its_empty_plot() {
    let mut graph = spec(1, "Scale", &[(11, 0.0), (12, 4.0)]);
    graph.detail = true;
    let (mut fixture, seen) = rows_beside_margins(vec![graph], &[12], Tick::ZERO, POINTS_PER_SECOND);
    let cell = seen.borrow().cell(1, &LANE);
    for x in [cell.left() + 2.0, cell.right() - 2.0] {
        seen.borrow_mut().selection = Selection::new(vec![KeyframeId::new(12)], None, None);
        fixture.click_at(pos2(x, cell.center().y));
        assert!(seen.borrow().selected().is_empty(), "a click at {x} in {cell:?} lets go of the keys");
    }
    assert!(!seen.borrow().pressed_a_row(), "and presses no row: {:?}", seen.borrow().events);

    fixture.drag_at(cell.left_top() + vec2(2.0, 2.0), vec2(20.0, cell.height() - 4.0));
    assert_eq!(seen.borrow().selected(), vec![11], "a box from the outer side of the first key takes it");
}

/// The keys of an inline graph on the first and last time of the view are drawn whole and take a press on both halves,
/// while the graph's plot, its response and its node keep to the lanes' time.
#[trial]
fn a_graphs_keys_on_the_lanes_edges_are_whole() {
    let mut graph = spec(1, "Scale", &[(11, 0.0), (12, 10.0)]);
    graph.detail = true;
    let (mut fixture, seen) = rows_beside_margins(vec![graph], &[], Tick::ZERO, POINTS_PER_SECOND);
    let lane = seen.borrow().lane(1);
    show_from(&mut fixture, &seen, Tick::ZERO, f64::from(lane.width()) / 10.0);
    let plot = seen.borrow().graph;
    assert!((plot.left() - lane.left()).abs() < 0.5 && (plot.right() - lane.right()).abs() < 0.5, "the plot is the lane: {plot:?} in {lane:?}");
    let node = fixture.by_label("Graph").expect("the graph").rect;
    assert!((node.left() - lane.left()).abs() < 0.5 && (node.right() - lane.right()).abs() < 0.5, "and so is its node: {node:?} in {lane:?}");

    for (id, at, edge) in [(11, 0.0, lane.left()), (12, 10.0, lane.right())] {
        let key = fixture.by_label(&format!("Scale {}", format_time(seconds(at), &format()))).expect("the key").center();
        assert!((key.x - edge).abs() < 0.5, "premise: the key stands on the edge");
        fixture.frame(vec![pointer::moved(lane.center())]);
        let dot = |shape: &&Rect| (shape.center() - key).length() < 0.5 && shape.width() > 3.0 && shape.width() < 12.0;
        let drawn = fixture.shape_bounds().iter().find(dot).copied();
        assert!(drawn.is_some_and(|dot| (dot.width() - dot.height()).abs() < 0.5), "the dot at {key:?} is drawn whole: {drawn:?}");
        for side in [-2.5, 2.5] {
            seen.borrow_mut().selection = Selection::default();
            fixture.click_at(key + vec2(side, 0.0));
            assert_eq!(seen.borrow().selected(), vec![id], "the key at {at} s takes a press {side} points from its middle");
        }
    }
}

/// A zoomed graph draws its curve on the lanes' time alone, and a key past their edge does not show in the margin. The
/// limb of a key in view may run into it, but never takes a press on the scroll bar.
#[trial]
fn a_zoomed_graph_stays_off_the_margin_and_the_scroll_bar() {
    let mut specs: Vec<Spec> = (1..=40).map(|row| spec(row, "Opacity", &[])).collect();
    specs[0] = spec(1, "Scale", &[(11, 1.0), (12, 3.0), (13, 5.0)]);
    specs[0].detail = true;
    let (mut fixture, seen) = rows_beside_margins(specs, &[], Tick::ZERO, CLOSE);
    let (cell, lane) = (seen.borrow().cell(1, &LANE), seen.borrow().lane(1));
    let start_for = |at: f64, points: f32| seconds(at) - Tick::from_seconds_f64(f64::from(lane.width() + points) / CLOSE);

    show_from(&mut fixture, &seen, start_for(3.0, 3.0), CLOSE);
    // Its keys lie past both ends of the view, so the curve runs across it on a slope.
    let sloped = |shape: &&Rect| {
        let within = shape.top() > lane.top() + 1.0 && shape.bottom() < lane.bottom() - 1.0;
        within && shape.width() > lane.width() / 2.0 && shape.height() > 3.0
    };
    let curve: Vec<Rect> = fixture.shape_bounds().iter().filter(sloped).copied().collect();
    assert!(!curve.is_empty(), "premise: the curve shows");
    let inside = |shape: &Rect| shape.left() > lane.left() - 1.0 && shape.right() < lane.right() + 1.0;
    assert!(curve.iter().all(inside), "the curve stays on the lane's time: {curve:?} {lane:?}");
    let past = lane.right() + 3.0;
    let marks = fixture.shape_bounds().iter().filter(|shape| lane.y_range().contains(shape.center().y) && shape.width() < 12.0);
    let marks: Vec<Rect> = marks.filter(|shape| shape.right() > lane.right() + 1.0 && shape.left() < past + 4.0).copied().collect();
    assert!(marks.is_empty(), "no part of the key past the edge shows: {marks:?}");
    // the view keeps still, or the box's drag at the edge scrolls the key in
    seen.borrow_mut().still = true;
    fixture.drag_at(pos2(lane.right() + 12.0, lane.top() + 2.0), vec2(-30.0, lane.height() - 4.0));
    seen.borrow_mut().still = false;
    assert!(seen.borrow().selected().is_empty(), "nor does a box from the margin over its place take it");

    // The end of the first key's limb lies under the scroll bar.
    let bar = cell.right() - 3.0;
    show_from(&mut fixture, &seen, start_for(1.0 + LIMB, bar - lane.right()), CLOSE);
    seen.borrow_mut().selection = Selection::new(vec![KeyframeId::new(11)], None, None);
    fixture.settle();
    let limb = fixture.by_label(&format!("Scale {} outgoing handle", format_time(seconds(1.0), &format()))).expect("the limb").center();
    assert!((limb.x - bar).abs() < 1.0, "premise: the limb ends under the bar: {limb:?}");
    let dot = |shape: &&Rect| (shape.center() - limb).length() < 4.0 && shape.width() < 12.0;
    let over: Vec<Rect> = fixture.shape_bounds().iter().filter(dot).filter(|shape| shape.right() > cell.right() - 5.0).copied().collect();
    assert!(over.is_empty(), "the limb is not drawn over the bar: {over:?}");
    fixture.drag_at(limb, vec2(0.0, 40.0));
    assert!(!seen.borrow().limb_moved, "the bar takes the press");
}

/// A box over a graph takes the keys that show and no other: not one just past the plot's edge, which the graph hides.
#[trial]
fn a_box_over_a_graph_takes_only_the_keys_that_show() {
    let mut graph = spec(1, "Scale", &[(11, 2.95), (12, 3.0), (13, 5.0)]);
    graph.detail = true;
    let (mut fixture, seen) = rows_beside_margins(vec![graph], &[], Tick::ZERO, CLOSE);
    let lane = seen.borrow().lane(1);
    show_from(&mut fixture, &seen, seconds(3.0) - Tick::from_seconds_f64(f64::from(lane.width() + 4.0) / CLOSE), CLOSE);
    seen.borrow_mut().still = true;
    fixture.drag_at(pos2(lane.right() + 12.0, lane.top() + 2.0), vec2(-60.0, lane.height() - 4.0));
    assert_eq!(seen.borrow().selected(), vec![11], "the key on the plot, not the one past its edge");
}

/// A key that a trim left just past the end of its row's range shows in the margin once the view reaches that end, so it
/// can be clicked and dragged in. A key inside the range wins the press where the two overlap, one scrolled out of a
/// zoomed view stays hidden, and none takes a press on the scroll bar.
#[trial]
fn a_key_a_trim_left_just_past_the_lanes_end_can_be_dragged_in() {
    const PAST: f64 = 5.0;
    let (first, last) = (2.0, 8.0);
    let row_with = |outer: f64| {
        let mut row = spec(1, "Scale", &[(11, first - outer), (12, first), (13, last), (14, last + outer)]);
        row.bounds = Some((first, last));
        row
    };
    let width = rows_beside_margins(vec![row_with(0.05)], &[], Tick::ZERO, POINTS_PER_SECOND).1.borrow().lane(1).width();
    let fitted = f64::from(width) / (last - first);
    let outer = PAST / fitted;
    for (id, inner, at, out) in [(11, 12, first - outer, -1.0_f32), (14, 13, last + outer, 1.0)] {
        let (mut fixture, seen) = rows_beside_margins(vec![row_with(outer)], &[], seconds(first), fitted);
        let key = seen.borrow().key_at(1, at);
        fixture.click_at(key);
        assert_eq!(seen.borrow().selected(), vec![inner], "where the two overlap the key inside the range takes the press");
        let grab = key + vec2(out * 6.0, 0.0);
        fixture.click_at(grab);
        assert_eq!(seen.borrow().selected(), vec![id], "the key past the end takes a press");
        fixture.drag_at(grab, vec2(out * -50.0, 0.0));
        let moved = seconds(at) + committed(&seen);
        assert!(moved > seconds(first) && moved < seconds(last), "and is dragged in: {moved:?}");
        let top = seen.borrow().cell(1, &LANE).top() + 1.0;
        // the held drag scrolled the view at the lanes' edge
        show_from(&mut fixture, &seen, seconds(first), fitted);
        fixture.drag_at(pos2(grab.x, top), vec2(out * -40.0, 12.0));
        assert_eq!(seen.borrow().selected(), vec![id.min(inner), id.max(inner)], "a marquee from its outer side takes both");
    }

    // Zoomed in, the range's end lies past the edge too: the key is only scrolled out.
    let (mut fixture, seen) = rows_beside_margins(vec![row_with(2.0 / CLOSE)], &[], Tick::ZERO, CLOSE);
    show_from(&mut fixture, &seen, seconds(last) - Tick::from_seconds_f64(f64::from(width + 2.0) / CLOSE), CLOSE);
    let key = seen.borrow().key_at(1, last + 2.0 / CLOSE);
    assert!((key.x - seen.borrow().lane(1).right() - 4.0).abs() < 0.5, "premise: the key's time lies in the margin");
    fixture.click_at(key);
    assert!(seen.borrow().selected().is_empty(), "a scrolled-out key takes no press");
}

/// On a stretched clip the time of a key on the first or the last frame comes back from the clip's own time a tick or so
/// off: that is rounding, not a key left outside. Such a key keeps the press on its own middle beside a close neighbour.
/// One left a whole frame outside gives way to that neighbour.
#[trial]
fn a_key_a_tick_past_its_range_keeps_the_press_on_its_middle() {
    let (first, last) = (2.0, 8.0);
    let (tick, frame) = (Tick(1).seconds(), format().rate.tick_of(1).seconds());
    let row_with = |outer: f64, near: f64| {
        let mut row = spec(1, "Scale", &[(11, first - outer), (12, first + near), (13, last - near), (14, last + outer)]);
        row.bounds = Some((first, last));
        row
    };
    let width = rows_beside_margins(vec![row_with(tick, 1.0)], &[], Tick::ZERO, POINTS_PER_SECOND).1.borrow().lane(1).width();
    let zoom = f64::from(width) / (last - first);
    let near = 3.0 / zoom;
    for (outer, keeps) in [(tick, true), (frame, false)] {
        for (id, inner, at) in [(11, 12, first - outer), (14, 13, last + outer)] {
            let (mut fixture, seen) = rows_beside_margins(vec![row_with(outer, near)], &[], seconds(first), zoom);
            assert!(seconds(at) < seconds(first) || seconds(at) > seconds(last), "premise: the key is past the range");
            let key = seen.borrow().key_at(1, at);
            fixture.click_at(key);
            assert_eq!(seen.borrow().selected(), vec![if keeps { id } else { inner }], "a press on the middle of the key {outer} s outside");
        }
    }
}

/// The same on an inline graph, whose keys end with the time its host shows, here at 10 s.
#[trial]
fn a_graphs_key_a_tick_past_the_end_keeps_the_press_on_its_middle() {
    let (tick, frame) = (Tick(1).seconds(), format().rate.tick_of(1).seconds());
    let rows = |near: f64, outer: f64| {
        let mut graph = spec(1, "Scale", &[(11, 1.0), (12, 10.0 - near), (13, 10.0 + outer)]);
        graph.detail = true;
        let (fixture, seen) = rows_beside_margins(vec![graph], &[], Tick::ZERO, POINTS_PER_SECOND);
        seen.borrow_mut().level = true;
        (fixture, seen)
    };
    let zoom = f64::from(rows(1.0, tick).1.borrow().lane(1).width()) / 10.0;
    for (outer, takes) in [(tick, 13), (frame, 12)] {
        let (mut fixture, seen) = rows(1.0 / zoom, outer);
        show_from(&mut fixture, &seen, Tick::ZERO, zoom);
        let dot = fixture.by_label(&format!("Scale {}", format_time(seconds(10.0 + outer), &format()))).expect("the outer key's dot").center();
        fixture.click_at(dot);
        assert_eq!(seen.borrow().selected(), vec![takes], "a press on the middle of the graph's key {outer} s past the end");
    }
}

/// A graph's key that a trim left just past the end of the time its host shows: its dot shows in the margin and takes a
/// press there, under a key on the end itself, and once selected its handles show and can be dragged. Of a key that is
/// only scrolled out the handles alone do.
#[trial]
fn a_graphs_key_a_trim_left_just_past_the_end_keeps_its_dot_and_handles() {
    const PAST: f32 = 4.0;
    let rows = |keys: &[(u64, f64)], selected: &[u64]| {
        let mut graph = spec(1, "Scale", keys);
        graph.detail = true;
        rows_beside_margins(vec![graph], selected, Tick::ZERO, POINTS_PER_SECOND)
    };
    let lane = rows(&[(11, 1.0)], &[]).1.borrow().lane(1);
    let fitted = f64::from(lane.width()) / 10.0;
    let outer = 10.0 + f64::from(PAST) / fitted;
    let part = |fixture: &Fixture, at: f64, end: &str| fixture.by_label(&format!("Scale {}{end}", format_time(seconds(at), &format())));
    let drawn = |fixture: &mut Fixture, at: Pos2| {
        fixture.frame(vec![pointer::moved(lane.center())]);
        fixture.shape_bounds().iter().any(|shape| (shape.center() - at).length() < 0.5 && shape.width() > 3.0 && shape.width() < 12.0)
    };

    let (mut fixture, seen) = rows(&[(11, 8.0), (12, outer)], &[12]);
    show_from(&mut fixture, &seen, Tick::ZERO, fitted);
    let dot = part(&fixture, outer, "").expect("the dot of the key past the end").center();
    assert!((dot.x - lane.right() - PAST).abs() < 0.5, "premise: it stands in the margin: {dot:?}");
    assert!(drawn(&mut fixture, dot), "the dot is drawn");
    let limb = part(&fixture, outer, " incoming handle").expect("its handle").center();
    assert!(lane.contains(limb) && drawn(&mut fixture, limb), "the handle that ends on the plot is drawn: {limb:?}");
    fixture.drag_at(limb, vec2(-10.0, 0.0));
    assert!(seen.borrow().limb_moved, "and can be dragged");
    seen.borrow_mut().selection = Selection::default();
    fixture.click_at(dot + vec2(2.0, 0.0));
    assert_eq!(seen.borrow().selected(), vec![12], "the dot takes a press");
    seen.borrow_mut().selection = Selection::default();
    fixture.drag_at(pos2(lane.right() + 12.0, lane.top() + 2.0), vec2(-20.0, lane.height() - 4.0));
    assert_eq!(seen.borrow().selected(), vec![12], "and a box over it takes it");

    // Zoomed in on the key at 8 s, just past the edge.
    show_from(&mut fixture, &seen, seconds(8.0) - Tick::from_seconds_f64(f64::from(lane.width() + PAST) / CLOSE), CLOSE);
    seen.borrow_mut().selection = Selection::new(vec![KeyframeId::new(11)], None, None);
    (seen.borrow_mut().limb_moved, seen.borrow_mut().still) = (false, true);
    fixture.settle();
    assert!(part(&fixture, 8.0, "").is_none(), "a key only scrolled out shows no dot");
    let limb = part(&fixture, 8.0, " incoming handle").expect("the handle of the key scrolled out").center();
    assert!(lane.contains(limb) && drawn(&mut fixture, limb), "its handle on the plot shows: {limb:?}");
    fixture.drag_at(limb, vec2(-10.0, 0.0));
    assert!(seen.borrow().limb_moved, "and can be dragged");

    // Both at the same height, the one past the end over the outer half of the one on it.
    let (mut fixture, seen) = rows(&[(11, 1.0), (12, 10.0), (13, outer)], &[]);
    seen.borrow_mut().level = true;
    show_from(&mut fixture, &seen, Tick::ZERO, fitted);
    let end = part(&fixture, 10.0, "").expect("the key on the end").center();
    fixture.click_at(end + vec2(2.5, 0.0));
    assert_eq!(seen.borrow().selected(), vec![12], "where the two overlap the key on the end takes the press");
}

/// The rows of a clip whose sound starts before its picture and runs on after it: the host shows the picture's time, no
/// view reaches further, and the sound's keys may stand past both ends. A key just past one shows in the margin, takes a
/// press under the keys inside, stays drawn while it is dragged there and can be dragged back in.
#[trial]
fn a_key_the_hosts_view_cannot_reach_shows_beside_the_lanes_end() {
    const PAST: f64 = 5.0;
    let (first, last) = (2.0, 10.0);
    let row_with = |outer: f64| {
        let mut row = spec(1, "Volume", &[(11, first - outer), (12, first), (13, last), (14, last + outer)]);
        row.bounds = Some((first - 1.0, last + 1.0));
        row
    };
    let rows = |outer: f64| {
        let (fixture, seen) = rows_in(vec![row_with(outer)], &[], 0.0);
        (seen.borrow_mut().margins, seen.borrow_mut().start) = (MARGINS, Some(seconds(first)));
        (fixture, seen)
    };
    let drawn = |fixture: &mut Fixture, at: Pos2| {
        fixture.shape_bounds().iter().any(|shape| (shape.center() - at).length() < 1.0 && shape.width() > 3.0 && shape.width() < 20.0)
    };
    let (mut fixture, seen) = rows(0.1);
    fixture.settle();
    let width = f64::from(seen.borrow().lane(1).width());
    let fitted = width / (last - first);
    let outer = PAST / fitted;
    for (id, inner, at, out) in [(11, 12, first - outer, -1.0_f32), (14, 13, last + outer, 1.0)] {
        let (mut fixture, seen) = rows(outer);
        show_from(&mut fixture, &seen, seconds(first), fitted);
        seen.borrow_mut().still = true;
        let key = seen.borrow().key_at(1, at);
        assert!(drawn(&mut fixture, key), "the key past the end is drawn at {key:?}");
        fixture.click_at(key);
        assert_eq!(seen.borrow().selected(), vec![inner], "where the two overlap the key the view reaches takes the press");
        let grab = key + vec2(out * 6.0, 0.0);
        fixture.click_at(grab);
        assert_eq!(seen.borrow().selected(), vec![id], "the key past the end takes a press");
        let further = vec2(out * 2.0, 0.0);
        fixture.drag_hold_at(grab, further * 2.0);
        fixture.frame(vec![pointer::moved(grab + further)]).frame(Vec::new());
        let moved = seen.borrow().deltas.last().copied().expect("the drag").seconds() * f64::from(out);
        assert!(moved > 0.0, "premise: the range lets it go further out: {moved}");
        let there = key + vec2(out * (moved * fitted) as f32, 0.0);
        assert!(drawn(&mut fixture, there), "it is drawn while dragged there: {there:?}");
        fixture.release_at(grab + further);
        fixture.drag_at(grab, vec2(out * -50.0, 0.0));
        let moved = seconds(at) + committed(&seen);
        assert!(moved > seconds(first) && moved < seconds(last), "and is dragged in: {moved:?}");
    }

    // Zoomed in, with the first or the last time past the edge too, both keys are only scrolled out.
    for (at, from) in [(first - 2.0 / CLOSE, first + 2.0 / CLOSE), (last + 2.0 / CLOSE, last - (width + 2.0) / CLOSE)] {
        let (mut fixture, seen) = rows(2.0 / CLOSE);
        show_from(&mut fixture, &seen, seconds(from), CLOSE);
        let key = seen.borrow().key_at(1, at);
        fixture.click_at(key);
        assert!(seen.borrow().selected().is_empty(), "a scrolled-out key takes no press: {key:?}");
    }
}

/// The room a host leaves for half a key and the scroll bar: a key past the range's end reaches under the bar, which
/// keeps the press there.
#[trial]
fn a_key_past_the_end_takes_no_press_on_the_scroll_bar() {
    let bar = 6.0;
    let margins = (8.0, 8.0 + bar);
    let rows = |outer: f64, last: f64| {
        let mut specs: Vec<Spec> = (1..=40).map(|row| spec(row, "Scale", &[])).collect();
        specs[0] = spec(1, "Scale", &[(11, 10.0 + outer)]);
        specs[0].bounds = Some((0.0, last));
        let (mut fixture, seen) = rows_in(specs, &[], 0.0);
        seen.borrow_mut().margins = margins;
        fixture.settle();
        (fixture, seen)
    };
    let fitted = f64::from(rows(0.1, 10.0).1.borrow().lane(1).width()) / 10.0;
    // past its row's range, and inside a range that runs on past the time the lanes can show
    for last in [10.0, 12.0] {
        let (mut fixture, seen) = rows(6.0 / fitted, last);
        show_from(&mut fixture, &seen, Tick::ZERO, fitted);
        let (cell, key) = (seen.borrow().cell(1, &LANE), seen.borrow().key_at(1, 10.0 + 6.0 / fitted));
        assert!((key.x - seen.borrow().lane(1).right() - 6.0).abs() < 0.5, "premise: the key stands past the lane's end");
        fixture.click_at(pos2(cell.right() - bar / 2.0, key.y));
        assert!(seen.borrow().selected().is_empty(), "on the bar the key takes no press");
        fixture.click_at(key);
        assert_eq!(seen.borrow().selected(), vec![11], "beside it the key does, with a range to {last} s");
    }
}

/// Rows longer than their room show the scroll bar in the right margin, and it takes the presses there: a drag of its
/// thumb scrolls the rows and sweeps no marquee, while the rest of the margin stays the lanes'.
#[trial]
fn the_scroll_bar_takes_the_presses_in_the_margin_where_it_shows() {
    for mirrored in [false, true] {
        let specs = (1..=40).map(|row| spec(row, "Scale", &[(100 + row, 4.0)])).collect();
        let (mut fixture, seen) =
            if mirrored { mirrored_rows_beside_margins(specs, &[101]) } else { rows_beside_margins(specs, &[101], Tick::ZERO, POINTS_PER_SECOND) };
        let (cell, lane) = (seen.borrow().cell(1, &LANE), seen.borrow().lane(1));
        let (beside, bar) = if mirrored { (lane.left() - 10.0, cell.left() + 3.0) } else { (lane.right() + 10.0, cell.right() - 3.0) };
        fixture.click_at(pos2(beside, cell.center().y));
        assert!(seen.borrow().selected().is_empty(), "beside the bar the margin is the lane's");

        seen.borrow_mut().selection = Selection::new(vec![KeyframeId::new(101)], None, None);
        let top = seen.borrow().rows[0].1.top();
        fixture.drag_at(pos2(bar, cell.center().y), vec2(0.0, 80.0));
        fixture.settle();
        let seen = seen.borrow();
        assert!(seen.rows[0].0 != RowKey::new(1) || seen.rows[0].1.top() < top, "the thumb scrolled the rows: {:?}", seen.rows[0]);
        assert_eq!(seen.selected(), vec![101], "and swept no keys");
    }
}

/// Rows one row taller than their room, scrolled to the end with the pressed row just above it: every row is built, the
/// pressed one last, and the bar still shows and takes its presses beside the lanes.
#[trial]
fn the_scroll_bar_keeps_its_presses_when_only_the_pressed_row_is_out_of_view() {
    let count = 10;
    let specs = (1..=count).map(|row| spec(row, "Scale", &[(100 + row, 4.0)])).collect();
    let (mut fixture, seen) = rows_beside_margins(specs, &[], Tick::ZERO, POINTS_PER_SECOND);
    let row = |seen: &Seen, key: u64| seen.rows.iter().find(|(at, _, _)| *at == RowKey::new(key)).expect("a built row").1;
    let (top, foot, tall) = (row(&seen.borrow(), 1).top(), row(&seen.borrow(), count).bottom(), row(&seen.borrow(), 1).height());
    fixture.room(vec2(ROOM.x, foot - tall));
    fixture.settle();
    let name = name_of(&fixture);
    fixture.click(&name);
    assert_eq!(seen.borrow().events, vec![(RowKey::new(1), RowEvent::Pressed)], "premise: the first row was pressed");
    let turn = egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::Vec2::Y * -400.0,
        phase: egui::TouchPhase::Move,
        modifiers: Modifiers::NONE,
        source: egui::MouseWheelSource::Wheel,
    };
    fixture.frame(vec![pointer::moved(name.center())]);
    fixture.frame(vec![turn]);
    fixture.settle();
    {
        let seen = seen.borrow();
        let order: Vec<RowKey> = seen.rows.iter().map(|(key, _, _)| *key).collect();
        assert_eq!(order, (2..=count).chain([1]).map(RowKey::new).collect::<Vec<_>>(), "premise: the pressed row is built last");
        assert!((row(&seen, 2).top() - top).abs() < 0.5, "premise: it is the only one out of view: {:?}", row(&seen, 2));
    }

    seen.borrow_mut().selection = Selection::new(vec![KeyframeId::new(105)], None, None);
    let cell = seen.borrow().cell(5, &LANE);
    fixture.drag_at(pos2(cell.right() - 3.0, cell.center().y), vec2(0.0, -80.0));
    fixture.settle();
    let seen = seen.borrow();
    assert!((row(&seen, 1).top() - top).abs() < 0.5, "the thumb scrolled the rows back: {:?}", row(&seen, 1));
    assert_eq!(seen.selected(), vec![105], "and swept no keys");
}

/// Edit Audio Between Frames: rows whose keys the host edits on audio samples give the rows that grid. A drag of
/// their keys moves them by a delta that lands the grabbed key on a sample between two frames, where the pointer
/// went, not on the nearest frame. Without the grid the same drag lands on a frame.
#[trial]
fn a_drag_on_rows_with_a_sample_grid_lands_the_key_between_frames() {
    let frames = FrameRate::FPS_24;
    let samples = FrameRate::new(48_000, 1);
    let on_grids = |t: Tick| (frames.snap_nearest(t) == t, samples.snap_nearest(t) == t);
    // Forty frames and two fifths, in points.
    let by = (frames.tick_of(1).seconds() * 40.4 * POINTS_PER_SECOND) as f32;
    for grid in [None, Some(samples)] {
        let (mut fixture, seen) = rows_in(vec![spec(1, "Volume", &[(11, 2.0)])], &[11], 0.0);
        {
            let mut seen = seen.borrow_mut();
            seen.grid = grid;
        }
        fixture.settle();
        let from = seen.borrow().key_at(1, 2.0);
        fixture.drag_at(from, vec2(by, 0.0));
        let landed = seconds(2.0) + committed(&seen);
        assert!(landed > seconds(2.0), "the drag moved the key: {landed:?}");
        match grid {
            None => assert!(on_grids(landed).0, "without a grid the key lands on a frame: {landed:?}"),
            Some(_) => assert_eq!(on_grids(landed), (false, true), "on samples the key lands between two frames: {landed:?}"),
        }
    }
}

/// Escape in the middle of a drag cancels it: the proposed delta goes back to zero and the next drag runs.
#[trial]
fn a_cancelled_group_drag_leaves_no_preview_and_the_next_drag_runs() {
    let (mut fixture, seen) = rows_in(vec![spec(1, "Position", &[(11, 2.0)]), spec(2, "Scale", &[(21, 6.0)])], &[11, 21], 0.0);
    let from = seen.borrow().key_at(1, 2.0);
    fixture.drag_hold_at(from, vec2(80.0, 0.0));
    assert_ne!(seen.borrow().key_drag, Tick::ZERO, "the drag shows its delta while it runs");
    fixture.key(Key::Escape, Modifiers::NONE);
    {
        let seen = seen.borrow();
        assert_eq!(seen.key_drag, Tick::ZERO, "no row previews a dead drag");
        assert!(matches!(seen.gesture.last(), Some(EditEvent::Cancel { .. })), "the gesture ended as a cancel: {:?}", seen.gesture.last());
    }
    fixture.release_at(from + vec2(80.0, 0.0));
    let from = seen.borrow().key_at(1, 2.0);
    fixture.drag_at(from, vec2(60.0, 0.0));
    assert!(committed(&seen) > Tick::ZERO, "the next drag moved the keys");
    assert_eq!(seen.borrow().key_drag, Tick::ZERO, "and left no preview behind");
}

/// The name of the only row of a fixture: its label node.
fn name_of(fixture: &Fixture) -> Target {
    fixture.by_role(Role::LABEL).into_iter().next().expect("the row's name")
}

/// A double click on a row's name reports it; a single click reports a press only, so a host's reset does not run on a
/// click.
#[trial]
fn a_double_click_on_a_label_is_reported_and_a_single_click_is_not() {
    let (mut fixture, seen) = rows_in(vec![spec(1, "Position", &[])], &[], 0.0);
    let name = name_of(&fixture);
    fixture.click(&name);
    {
        let seen = seen.borrow();
        assert!(seen.events.iter().any(|(_, event)| *event == RowEvent::Pressed), "a click presses the row: {:?}", seen.events);
        assert!(!seen.events.iter().any(|(_, event)| *event == RowEvent::LabelDoubleClicked), "one click is no double click: {:?}", seen.events);
    }
    fixture.click(&name);
    let seen = seen.borrow();
    assert!(seen.events.iter().any(|(_, event)| *event == RowEvent::LabelDoubleClicked), "the second click is a double click: {:?}", seen.events);
}

/// An AccessKit click on a row's node, which its collection owns, presses the row as a pointer click on its name does:
/// the collection hands that click to the row as the row's own activation.
#[trial]
fn an_access_click_on_a_rows_node_presses_the_row() {
    let (mut fixture, seen) = rows_in(vec![spec(1, "Position", &[])], &[], 0.0);
    let row = fixture.by_role(Role::ROW).into_iter().next().expect("the row's node");
    fixture.access(craft_ui::testing::focus::AccessActionKind::Click, &row).settle();
    let seen = seen.borrow();
    assert!(seen.events.iter().any(|(_, event)| *event == RowEvent::Pressed), "an access click presses the row: {:?}", seen.events);
}

/// A row that is off leaves its keys out of the marquee and the snap, and its lane takes no drag.
#[trial]
fn a_disabled_row_refuses_its_cells_and_lane_and_leaves_the_group() {
    let rows = |second_on: bool| {
        let mut second = spec(2, "Scale", &[(21, 2.0), (22, 5.0)]);
        second.enabled = second_on;
        vec![spec(1, "Position", &[(11, 2.0), (12, 4.0)]), second]
    };

    // A sweep over both rows takes the keys of the row that is on.
    let (mut fixture, seen) = rows_in(rows(false), &[], 0.0);
    let (from, to) = {
        let seen = seen.borrow();
        (seen.key_at(1, 1.0), seen.key_at(2, 4.5))
    };
    fixture.drag_at(from, to - from);
    assert_eq!(seen.borrow().selected(), vec![11, 12], "the off row's keys stay out of the marquee");

    // The same drag with Shift snaps to the other row's key at 5 s only while that row is on.
    let snapped = |second_on: bool| {
        let (mut fixture, seen) = rows_in(rows(second_on), &[11], 0.0);
        let from = seen.borrow().key_at(1, 2.0);
        fixture.hold(Modifiers::SHIFT);
        fixture.drag_at(from, vec2(146.0, 0.0));
        committed(&seen)
    };
    assert_eq!(snapped(true), seconds(3.0), "a row that is on is a snap target");
    assert_ne!(snapped(false), seconds(3.0), "a row that is off is not");

    // Its own keys take no drag.
    let (mut fixture, seen) = rows_in(rows(false), &[], 0.0);
    let from = seen.borrow().key_at(2, 2.0);
    fixture.drag_at(from, vec2(50.0, 0.0));
    assert!(seen.borrow().gesture.is_empty(), "the off row's lane starts no gesture: {:?}", seen.borrow().gesture);
}

/// A detail row crosses both columns, is as tall as its content, and the rows under it follow it down.
#[trial]
fn a_detail_row_spans_both_columns_and_rows_below_follow_it() {
    const CONTENT: f32 = 90.0;
    let mut detail = spec(2, "Graph", &[]);
    detail.detail = true;
    let (_fixture, seen) = rows_in(vec![spec(1, "Position", &[(11, 2.0)]), detail, spec(3, "Scale", &[(31, 2.0)])], &[], CONTENT);
    let seen = seen.borrow();
    let rect_of = |key: u64| seen.rows.iter().find(|(row, _, _)| *row == RowKey::new(key)).map(|(_, rect, _)| *rect).expect("the row is shown");
    let (above, detail, below) = (rect_of(1), rect_of(2), rect_of(3));
    assert!(detail.height() >= CONTENT, "the detail row holds its content: {detail:?}");
    assert!(detail.height() > above.height(), "and is taller than a plain row: {detail:?} against {above:?}");
    let (list, lane) = (seen.cell(2, &LIST), seen.cell(2, &LANE));
    assert!(list.height() >= CONTENT, "the detail list cell holds its content: {list:?}");
    assert!(lane.height() >= CONTENT, "the detail lane cell spans the content height: {lane:?}");
    assert!(below.top() >= detail.bottom() - 0.5 && detail.top() >= above.bottom() - 0.5, "the rows stack: {above:?} {detail:?} {below:?}");
    assert!(below.top() - above.top() >= above.height() + CONTENT - 0.5, "the row below moved down by the detail row's height");
}

/// Under a time strip in a panel whose body is the rows' collection, the rows take the room the strip leaves, so rows
/// show below the strip.
#[trial]
fn rows_under_a_strip_in_a_collection_panel_fill_the_rest_of_the_body() {
    let shown = Rc::new(RefCell::new((Rect::NOTHING, Vec::new())));
    let seen = shown.clone();
    let mut fixture = Fixture::new(move |ui| {
        let mut drag = Tick::ZERO;
        let view = TimeView::new(Tick::ZERO, POINTS_PER_SECOND);
        let rows: Vec<PropertyRowInfo<'_>> = (1..=4)
            .map(|key| PropertyRowInfo::new(RowKey::new(key), RowKind::property(Some(false), None, None, false), format!("Row {key}")))
            .collect();
        let selection = Selection::default();
        let rect = ui.max_rect();
        craft_ui::sections::Panel::new("Effects")
            .collection_body()
            .footer(|ui, _| {
                ui.label("Footer");
            })
            .show_at(ui, rect, |ui, _| {
                let strip = craft_timeline::ui::TimelineView::new("Strip", Bind::given(view), format(), seconds(10.0))
                    .strip()
                    .header_extent(LIST_WIDTH)
                    .show(ui, |ui, _| {
                        ui.label("Ruler");
                    });
                let out = PropertyRows::new("Rows", &rows, &selection, Bind::bound(&mut drag), Bind::given(view), format(), seconds(10.0))
                    .list_width(LIST_WIDTH)
                    .show(ui, |_, _, _| {});
                *seen.borrow_mut() = (strip.response.rect, out.items.shown.iter().map(|row| row.rect).collect());
            });
    });
    fixture.room(ROOM).settle();
    let (strip, rows) = shown.borrow().clone();
    assert!(!rows.is_empty(), "rows show under the strip");
    assert!(rows.iter().all(|row| row.top() >= strip.bottom() - 0.5 && row.height() > 0.0), "each row is below the strip: {strip:?} {rows:?}");
}

/// A keyed row reports its own node by its key, and the controls keyed under it (`<row key>.twirl`) sit inside it;
/// a click on the keyed twirl reaches the host as the group's open event.
#[trial]
fn a_keyed_row_names_its_own_node_and_holds_its_keyed_parts() {
    let events = Rc::new(RefCell::new(Vec::new()));
    let seen = events.clone();
    let mut fixture = Fixture::new(move |ui| {
        let mut drag = Tick::ZERO;
        let mut view = TimeView::new(Tick::ZERO, POINTS_PER_SECOND);
        let rows = vec![
            PropertyRowInfo::new(RowKey::new(1), RowKind::group(false, Some(true), None, true), "Motion".to_owned())
                .automation_key("fx.effect.motion"),
            PropertyRowInfo::new(RowKey::new(2), RowKind::property(Some(false), None, None, true), "Scale".to_owned())
                .automation_key("fx.motion.scale"),
        ];
        let selection = Selection::default();
        let out = PropertyRows::new("Rows", &rows, &selection, Bind::bound(&mut drag), Bind::bound(&mut view), format(), seconds(10.0))
            .list_width(LIST_WIDTH)
            .show(ui, |_, _, _| {});
        for event in &out.items.events {
            if let CollectionEvent::Item(key, row) = event {
                seen.borrow_mut().push((*key, row.clone()));
            }
        }
    });
    fixture.room(ROOM).settle();
    let one = |fixture: &Fixture, key: &str| {
        let keyed = fixture.tree().find_key(key);
        let [node] = keyed.as_slice() else { panic!("{key} names one node, not {}", keyed.len()) };
        fixture.target(*node).unwrap_or_else(|| panic!("{key} is on screen"))
    };
    let row = one(&fixture, "fx.effect.motion");
    let twirl = one(&fixture, "fx.effect.motion.twirl");
    let reset = one(&fixture, "fx.motion.scale.reset");
    assert!(row.rect.contains_rect(twirl.rect), "the twirl sits inside its row: {:?} in {:?}", twirl.rect, row.rect);
    assert!(!row.rect.contains_rect(reset.rect), "another row's part is outside it");
    fixture.click(&twirl).settle();
    assert!(events.borrow().contains(&(RowKey::new(1), RowEvent::Open(true))), "the keyed twirl opens its group: {:?}", events.borrow());
}

/// The divider between the list and the lanes: the host's key names it, it stands at the list's end over the rows,
/// and a drag on it reports the list's new width, wider by the drag.
#[trial]
fn the_list_lane_divider_takes_the_hosts_key_and_resizes_the_list() {
    let widths: Rc<RefCell<Vec<f32>>> = Rc::default();
    let seen = widths.clone();
    let mut fixture = Fixture::new(move |ui| {
        let mut drag = Tick::ZERO;
        let mut view = TimeView::new(Tick::ZERO, POINTS_PER_SECOND);
        let rows = vec![
            PropertyRowInfo::new(RowKey::new(1), RowKind::property(Some(false), None, None, true), "Scale".to_owned()),
            PropertyRowInfo::new(RowKey::new(2), RowKind::property(Some(false), None, None, true), "Rotation".to_owned()),
        ];
        let selection = Selection::default();
        let out = PropertyRows::new("Rows", &rows, &selection, Bind::bound(&mut drag), Bind::bound(&mut view), format(), seconds(10.0))
            .list_width(LIST_WIDTH)
            .divider_key("fx.divider")
            .show(ui, |_, _, _| {});
        if let Some(&width) = out.list_width.as_ref().and_then(EditEvent::value) {
            seen.borrow_mut().push(width);
        }
    });
    fixture.room(ROOM).settle();
    let keyed = fixture.tree().find_key("fx.divider");
    let [node] = keyed.as_slice() else { panic!("fx.divider names one node, not {}", keyed.len()) };
    let divider = fixture.target(*node).expect("the divider is on screen");
    assert!(divider.rect.height() > 30.0, "the divider stands over the rows, not in a header strip: {:?}", divider.rect);
    fixture.drag(&divider, vec2(60.0, 0.0)).settle();
    let last = widths.borrow().last().copied().expect("the drag reports the list's width");
    assert!(last > LIST_WIDTH + 40.0, "the list widened by the drag: {last}");
}

/// A property row whose value widget the host keys with the row's key gives the key to it: the key names the value
/// widget alone, inside its row, and the row's parts still compose from it. A group row keeps the key on its own node.
#[trial]
fn a_property_rows_key_names_its_keyed_value_widget() {
    let mut fixture = Fixture::new(move |ui| {
        let mut drag = Tick::ZERO;
        let mut view = TimeView::new(Tick::ZERO, POINTS_PER_SECOND);
        let rows = vec![
            PropertyRowInfo::new(RowKey::new(1), RowKind::group(true, Some(true), None, true), "Motion".to_owned())
                .automation_key("fx.effect.motion"),
            PropertyRowInfo::new(RowKey::new(2), RowKind::property(Some(false), None, None, true), "Scale".to_owned())
                .automation_key("fx.motion.scale"),
        ];
        let selection = Selection::default();
        let _ = PropertyRows::new("Rows", &rows, &selection, Bind::bound(&mut drag), Bind::bound(&mut view), format(), seconds(10.0))
            .list_width(LIST_WIDTH)
            .show(ui, |ui, key, cell| {
                if key == RowKey::new(2) && cell == Cell::Value {
                    NumberField::new("Scale", Bind::given(Some(100.0))).automation_key("fx.motion.scale").show(ui);
                }
            });
    });
    fixture.room(ROOM).settle();
    let one = |fixture: &Fixture, key: &str| {
        let keyed = fixture.tree().find_key(key);
        let [node] = keyed.as_slice() else { panic!("{key} names one node, not {}", keyed.len()) };
        fixture.target(*node).unwrap_or_else(|| panic!("{key} is on screen"))
    };
    let value = one(&fixture, "fx.motion.scale");
    assert_ne!(fixture.tree().role_of(value.node), Some(Role::ROW), "the key names the value widget, not its row");
    let name = one(&fixture, "fx.motion.scale.name");
    let reset = one(&fixture, "fx.motion.scale.reset");
    assert!((name.rect.center().y - value.rect.center().y).abs() < name.rect.height(), "the value widget stands in its row");
    assert!(reset.rect.is_positive(), "the row's controls still compose from the key");
    let _ = one(&fixture, "fx.effect.motion");
}

/// A property row whose value is a field that fills its cell (a text field) keeps its name beside it: the field takes
/// the value column, where the number of the row above starts, not the name's room.
#[trial]
fn a_text_field_value_leaves_its_rows_name_showing() {
    let mut fixture = Fixture::new(move |ui| {
        let mut drag = Tick::ZERO;
        let mut view = TimeView::new(Tick::ZERO, POINTS_PER_SECOND);
        let rows = vec![
            PropertyRowInfo::new(RowKey::new(1), RowKind::property(Some(false), None, None, true), "Scale".to_owned())
                .automation_key("fx.text.scale"),
            PropertyRowInfo::new(RowKey::new(2), RowKind::property(Some(false), None, None, true), "Source Text".to_owned())
                .automation_key("fx.text.source"),
        ];
        let selection = Selection::default();
        let _ = PropertyRows::new("Rows", &rows, &selection, Bind::bound(&mut drag), Bind::bound(&mut view), format(), seconds(10.0))
            .list_width(LIST_WIDTH)
            .show(ui, |ui, key, cell| match (key, cell) {
                (key, Cell::Value) if key == RowKey::new(1) => {
                    NumberField::new("Scale", Bind::given(Some(100.0))).automation_key("fx.text.scale").show(ui);
                }
                (key, Cell::Value) if key == RowKey::new(2) => {
                    craft_ui::text::TextField::new("Source Text", Bind::given(String::from("Lower Third"))).automation_key("fx.text.source").show(ui);
                }
                _ => {}
            });
    });
    fixture.room(ROOM).settle();
    let one = |fixture: &Fixture, key: &str| {
        let keyed = fixture.tree().find_key(key);
        let [node] = keyed.as_slice() else { panic!("{key} names one node, not {}", keyed.len()) };
        fixture.target(*node).unwrap_or_else(|| panic!("{key} is on screen"))
    };
    let number = one(&fixture, "fx.text.scale");
    let field = one(&fixture, "fx.text.source");
    let name = one(&fixture, "fx.text.source.name");
    assert!(
        name.rect.width() > 0.0 && name.rect.right() <= field.rect.left(),
        "the name shows before the field: {:?} then {:?}",
        name.rect,
        field.rect
    );
    assert!(field.rect.left() >= number.rect.left() - 0.5, "the field starts at the value column: {:?} against {:?}", field.rect, number.rect);
    assert!(
        field.rect.width() >= number.rect.width() - 0.5,
        "the field fills its value cell as the number does: {:?} against {:?}",
        field.rect,
        number.rect
    );
}

/// Where the value and the name of a "Scale" row start, in a list `list_width` wide that also shows a row named
/// `other`.
fn scale_value_left(other: &'static str, list_width: f32) -> (f32, f32) {
    let mut fixture = Fixture::new(move |ui| {
        let mut drag = Tick::ZERO;
        let mut view = TimeView::new(Tick::ZERO, POINTS_PER_SECOND);
        let rows = vec![
            PropertyRowInfo::new(RowKey::new(1), RowKind::property(Some(false), None, None, true), "Scale".to_owned())
                .automation_key("fx.motion.scale"),
            PropertyRowInfo::new(RowKey::new(2), RowKind::property(Some(false), None, None, true), other.to_owned()),
        ];
        let selection = Selection::default();
        let _ = PropertyRows::new("Rows", &rows, &selection, Bind::bound(&mut drag), Bind::bound(&mut view), format(), seconds(10.0))
            .list_width(list_width)
            .show(ui, |ui, key, cell| {
                if key == RowKey::new(1) && matches!(cell, Cell::Value) {
                    NumberField::new("Scale", Bind::given(Some(100.0))).automation_key("fx.motion.scale").show(ui);
                }
            });
    });
    fixture.room(ROOM).settle();
    let rect = |key: &str| {
        let keyed = fixture.tree().find_key(key);
        let [node] = keyed.as_slice() else { panic!("{key} names one node, not {}", keyed.len()) };
        fixture.target(*node).unwrap_or_else(|| panic!("{key} is on screen")).rect
    };
    (rect("fx.motion.scale").left(), rect("fx.motion.scale.name").left())
}

/// The values stand in one column that the list's width sets, not the names of the rows open: opening a row with a
/// longer name (or closing it) leaves every value where it was, and a wider list moves the column with it.
#[trial]
fn the_value_column_stays_put_when_a_longer_named_row_opens() {
    let (short, short_name) = scale_value_left("Blend", LIST_WIDTH);
    let (long, long_name) = scale_value_left("Anti-flicker Filter and a much longer name", LIST_WIDTH);
    assert!((short - long).abs() < 0.5, "the value column did not move: {short} then {long}");
    assert!((short_name - long_name).abs() < 0.5, "the names did not move");
    let (wide, _) = scale_value_left("Blend", LIST_WIDTH * 2.0);
    assert!(wide > short, "a wider list moves its value column away from the names: {short} then {wide}");
}

/// A keyed property row's keys sit under the row, each keyed by the tail its host names (`<row>.keyframe.<tail>`),
/// inside the lane keyed `<row>.lane`, left to right in time order; a key without a tail is keyed by its id.
#[trial]
fn a_keyed_rows_keys_are_keyed_under_the_row_by_their_hosts_tail() {
    let mut fixture = Fixture::new(move |ui| {
        let mut drag = Tick::ZERO;
        let mut view = TimeView::new(Tick::ZERO, POINTS_PER_SECOND);
        let keys = [
            KeyframeMark::new(KeyframeId::new(7), seconds(4.0), KeyframeInterpolation::Linear).key("96000"),
            KeyframeMark::new(KeyframeId::new(8), seconds(1.0), KeyframeInterpolation::Linear).key("24000"),
            KeyframeMark::new(KeyframeId::new(9), seconds(6.0), KeyframeInterpolation::Linear),
        ];
        let rows = vec![
            PropertyRowInfo::new(RowKey::new(2), RowKind::property(Some(true), None, None, true), "Scale".to_owned())
                .keys(&keys)
                .automation_key("fx.motion.scale"),
        ];
        let selection = Selection::default();
        let _ = PropertyRows::new("Rows", &rows, &selection, Bind::bound(&mut drag), Bind::bound(&mut view), format(), seconds(10.0))
            .list_width(LIST_WIDTH)
            .show(ui, |_, _, _| {});
    });
    fixture.room(ROOM).settle();
    let one = |fixture: &Fixture, key: &str| {
        let keyed = fixture.tree().find_key(key);
        let [node] = keyed.as_slice() else { panic!("{key} names one node, not {}", keyed.len()) };
        fixture.target(*node).unwrap_or_else(|| panic!("{key} is on screen"))
    };
    let lane = one(&fixture, "fx.motion.scale.lane");
    let early = one(&fixture, "fx.motion.scale.keyframe.24000");
    let late = one(&fixture, "fx.motion.scale.keyframe.96000");
    let untailed = one(&fixture, "fx.motion.scale.keyframe.9");
    for key in [&early, &late, &untailed] {
        assert!(lane.rect.intersects(key.rect), "a key sits on its lane: {:?} on {:?}", key.rect, lane.rect);
    }
    assert!(early.rect.center().x < late.rect.center().x && late.rect.center().x < untailed.rect.center().x, "keys in time order");
    assert!(fixture.tree().find_key("fx.motion.scale.lane.keyframe.96000").is_empty(), "no key composes from the lane's own key");
}

/// A key drag whose row turns off mid-drag still ends: the gesture closes as cancelled and no preview stays behind.
#[trial]
fn a_drag_on_a_row_turned_off_mid_drag_ends_cancelled() {
    let off = Rc::new(std::cell::Cell::new(None));
    let (mut fixture, seen) = rows_with(vec![spec(1, "Position", &[(11, 2.0)]), spec(2, "Scale", &[(21, 6.0)])], &[11], 0.0, off.clone());
    let from = seen.borrow().key_at(1, 2.0);
    fixture.drag_hold_at(from, vec2(80.0, 0.0));
    assert_ne!(seen.borrow().key_drag, Tick::ZERO, "premise: the drag shows its delta while it runs");
    off.set(Some(1));
    fixture.frame(vec![pointer::moved(from + vec2(90.0, 0.0))]);
    fixture.release_at(from + vec2(90.0, 0.0));
    fixture.settle();
    let seen = seen.borrow();
    assert_eq!(seen.key_drag, Tick::ZERO, "no preview stays behind");
    let ends: Vec<_> = seen.gesture.iter().filter(|event| matches!(event, EditEvent::Commit { .. } | EditEvent::Cancel { .. })).collect();
    assert!(matches!(ends.as_slice(), [EditEvent::Cancel { .. }]), "the drag ends once, cancelled: {:?}", seen.gesture);
}

/// A group row's effect switch shows the suite's `fx` unless the app asks for the large one.
#[trial]
fn the_effect_switch_shows_the_suites_fx_unless_the_app_asks_for_the_large_one() {
    use craft_behavior::IconId;
    use craft_timeline::ui::GateGlyph;
    assert_eq!(GateGlyph::default(), GateGlyph::Standard, "the standard glyph is the default");
    assert_eq!(GateGlyph::Standard.on_icon(), IconId::new("fx"));
    assert_eq!(GateGlyph::Large.on_icon(), IconId::new("fx_large"));
}
