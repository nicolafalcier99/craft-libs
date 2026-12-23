//! `GraphScale`: the scale beside an inline graph (`GraphLayout::Inline`), in its property row's list cell: the graph's
//! name with the legend of its curves, and the ends of its range, which a drag scales.

use craft_behavior::{Axis, CursorIcon, Flow, Metrics, NavMove, PartKey, PressPhase, Sense};
use craft_theme::Stateful;
use craft_ui::contract::{
    Bind, BindMut, Common, Component, Cx, Edit as _, EditResponse, Focus as _, MeasureCx, Name, PaintUi, PartsCx, Pointer as _, Props as _,
    Remember as _, Role, Styled as _, WordSetCx as _,
};
use craft_ui::primitives::TextRun;
use craft_ui::runtime::env::Label;
use craft_ui::runtime::focus::KeyUse;
use craft_ui::style::{ComponentStyle, FocusLook, StyleColor, StyleCx, TextLook, TypeRole};
use egui::{Pos2, Rect, Vec2};

use super::{GraphEditorWords, GraphMode, GraphRange, VALUE_ROLE, dimension_inks};

/// The whole scale, which a drag up or down scales the graph with.
pub(crate) const SCALE: PartKey = PartKey::new("scale");
/// The least and the most a scale shows, as shares of the span that fits the curves.
const SPANS: (f64, f64) = (0.02, 100.0);
/// How many times the span doubles over a drag as long as the graph is high.
const DOUBLINGS: f64 = 2.0;
/// The part of a doubling an arrow key steps.
const KEY_STEP: f64 = 0.25;

/// `range` showing `factor` times as much, about the curves, which `fit` holds: a range that shows more than the curves
/// comes to them as it narrows, so they never leave the plot before they fill it. A speed graph keeps its lower end.
fn scaled(range: &GraphRange, fit: (f64, f64), factor: f64) -> GraphRange {
    let whole = (fit.1 - fit.0).max(f64::EPSILON);
    let from = (range.high - range.low).max(f64::EPSILON) / whole;
    let to = (from * factor).clamp(SPANS.0.min(from), SPANS.1.max(from));
    let mut next = GraphRange { auto_zoom: false, ..*range };
    if range.mode == GraphMode::Speed {
        (next.low, next.high) = (fit.0, fit.0 + whole * to);
        return next;
    }
    let middle = (fit.0 + fit.1) / 2.0;
    let off = (range.low + range.high) / 2.0 - middle;
    let share = if from > 1.0 && to < from { ((to - 1.0) / (from - 1.0)).max(0.0) } else { to / from };
    let centre = middle + off * share;
    (next.low, next.high) = (centre - whole * to / 2.0, centre + whole * to / 2.0);
    next
}

/// The look of a graph's scale: the name in the body type, the range's ends and the legend in the graph's value type.
#[derive(Clone, Debug, PartialEq, ComponentStyle)]
#[non_exhaustive]
pub struct GraphScaleStyle {
    #[style(metrics)]
    metrics: Metrics,
    #[style(text)]
    name: TextLook,
    #[style(text)]
    end: TextLook,
    /// The inks of the dimensions in order, as the graph draws its curves (`GraphInks`).
    dimensions: [StyleColor; 4],
    /// The control height, which the graph beside the scale counts its height in (`inline_plot`).
    control: f32,
    /// Between the legend's names.
    gap: f32,
    #[style(focus)]
    focus: FocusLook,
}

/// The scale an inline graph shows in its row's list cell, as high as the graph beside it: its range's high end at the
/// top and its low end at the bottom, both at the end edge, and between them, at the start, the graph's name over the
/// names of its curves, each in its curve's ink. A speed graph shows its high end alone. AccessKit: a label named by the
/// graph's name, its legend and its range.
///
/// Read-only until it is given the graph's range ([`scales`](Self::scales)): then a drag up makes the curves larger and
/// one down makes them smaller, as the arrow keys do once it has the focus, and a double-click or Home fits them.
#[derive(craft_ui::contract::Component, craft_ui::contract::Props)]
#[component(sample = GraphScale::sample)]
pub struct GraphScale<'a> {
    #[common]
    common: Common,
    /// The graph the scale stands beside: a value graph, or a speed graph, a short one.
    mode: GraphMode,
    /// The range's high end, formatted.
    high: String,
    /// The range's low end, formatted, shown at the bottom; a value graph's.
    #[prop(into)]
    low: Option<String>,
    /// The names of the curves, in dimension order.
    legend: Vec<String>,
    /// The height of the graph beside it, where the host sets one (`GraphEditor::plot_height`).
    #[prop(into, quantity = "size")]
    plot_height: Option<f32>,
    /// The graph's range, where the user may scale it.
    range: Option<Bind<'a, GraphRange>>,
    /// The range that fits the graph's curves.
    fit: (f64, f64),
}

impl<'a> GraphScale<'a> {
    /// The scale of a graph named `name` (shown: "Value", "Velocity") in `mode`, whose range runs to `high`.
    pub fn new(name: impl Into<Label>, mode: GraphMode, high: impl Into<String>) -> Self {
        GraphScale { common: Common::new(), mode, high: high.into(), low: None, legend: Vec::new(), plot_height: None, range: None, fit: (0.0, 1.0) }
            .label(name)
    }

    /// The names of the graph's curves in dimension order ("X", "Y"), shown under its name in their curves' inks.
    #[must_use]
    pub fn legend(mut self, names: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.legend = names.into_iter().map(Into::into).collect();
        self
    }

    /// Lets the user scale the graph: a change of `range` turns its auto-zoom off, and fitting it to `fit`, the
    /// [`auto_range`](super::auto_range) of its curves, turns it on again.
    #[must_use]
    pub fn scales(mut self, range: Bind<'a, GraphRange>, fit: (f64, f64)) -> Self {
        (self.range, self.fit) = (Some(range), fit);
        self
    }

    fn fitted(&self, range: &GraphRange) -> GraphRange {
        GraphRange { low: self.fit.0, high: self.fit.1, auto_zoom: true, ..*range }
    }

    fn sample() -> Self {
        GraphScale::new("Value", GraphMode::Value, "1532.0").low("168.0").legend(["X", "Y"])
    }

    fn name_run<'t>(name: &'t str, style: &GraphScaleStyle) -> TextRun<'t> {
        TextRun::new(name).role(style.name.role)
    }
}

impl Component for GraphScale<'_> {
    const ROLE: Role = Role::LABEL;
    const OVERLAYS: bool = false;
    const KEYS: KeyUse = KeyUse::SPLITTER;
    type Style = GraphScaleStyle;
    type Output = EditResponse<GraphRange>;

    fn style(cx: &StyleCx<'_>, _: GraphScaleStyleKey) -> GraphScaleStyle {
        let c = &cx.tokens.color;
        let tokens = cx.tokens;
        GraphScaleStyle {
            metrics: Metrics::new(),
            name: TextLook::new(TypeRole::Body, Stateful::new(cx.color(c.text.normal))),
            end: TextLook::new(VALUE_ROLE, Stateful::new(cx.color(c.text.muted))),
            dimensions: dimension_inks(cx),
            control: cx.control().height,
            gap: tokens.space.gap.inline,
            focus: cx.focus_look(),
        }
    }

    fn sense(&self) -> Sense {
        Sense::empty()
    }

    fn fills(&self) -> Option<Axis> {
        Some(Axis::X)
    }

    /// As high as the graph beside it, and as wide as the widest of its texts.
    fn measure(&mut self, cx: &MeasureCx<'_, Self>) -> Vec2 {
        let style = cx.style;
        let width = [
            cx.layout(&GraphScale::name_run(cx.resolved.label, style)).size().x,
            self.legend.iter().map(|name| cx.layout(&TextRun::new(name.as_str()).role(style.end.role)).size().x + style.gap).sum::<f32>() - style.gap,
            cx.layout(&TextRun::new(self.high.as_str()).role(style.end.role)).size().x,
            self.low.as_deref().map_or(0.0, |low| cx.layout(&TextRun::new(low).role(style.end.role)).size().x),
        ]
        .into_iter()
        .fold(0.0, f32::max);
        Vec2::new(width, self.plot_height.unwrap_or(style.control * super::inline_plot(self.mode).controls()))
    }

    fn bind(&mut self) -> Option<BindMut<'_, GraphRange>> {
        self.range.as_mut().map(Bind::reborrow)
    }

    fn parts(&mut self, rect: Rect, cx: &mut PartsCx<'_, Self>) {
        if self.range.is_none() {
            return;
        }
        let hint = cx.words::<GraphEditorWords>().scale.as_str().to_owned();
        cx.part(SCALE.at(0), rect)
            .sense(Sense::DRAG | Sense::CLICK | Sense::FOCUS | Sense::KEEP_FOCUS)
            .focusable()
            .cursor(CursorIcon::ResizeVertical)
            .tooltip(Label::from(hint));
    }

    fn update(&mut self, cx: &mut Cx<'_, Self>) {
        let Some(range) = cx.value().copied() else { return };
        let Some(press) = cx.part_if_declared(SCALE.at(0)).map(|part| part.press) else { return };
        if press.double_pressed() {
            cx.set(self.fitted(&range));
            return;
        }
        let per_point = DOUBLINGS / f64::from(cx.rect.height().max(1.0));
        let dragged = |from: &GraphRange, start: Pos2, pos: Pos2| scaled(from, self.fit, (f64::from(pos.y - start.y) * per_point).exp2());
        match press.phase {
            PressPhase::DragStart { start, pos, .. } => {
                *cx.press_slot::<GraphRange>() = Some(range);
                cx.begin();
                cx.propose(dragged(&range, start.origin, pos));
            }
            PressPhase::Drag { start, pos, .. } => {
                let from = *cx.press_slot::<GraphRange>().get_or_insert(range);
                cx.propose(dragged(&from, start.origin, pos));
            }
            PressPhase::Release { click: false, .. } => cx.commit(),
            _ => {}
        }
        if cx.active_part().is_some_and(|part| part.key == SCALE)
            && let Some((step, _)) = cx.intents().take_move_where(|step, _| matches!(step, NavMove::Up | NavMove::Down | NavMove::Start))
            && cx.gesture().is_none()
        {
            match step {
                NavMove::Up => cx.set(scaled(&range, self.fit, (-KEY_STEP).exp2())),
                NavMove::Down => cx.set(scaled(&range, self.fit, KEY_STEP.exp2())),
                NavMove::Start => cx.set(self.fitted(&range)),
                _ => {}
            }
        }
    }

    fn paint(&mut self, ui: &mut PaintUi<'_>, cx: &Cx<'_, Self>) {
        let style = cx.style;
        let rect = cx.content_rect;
        let flow = Flow::new(rect, cx.flow.is_rtl());
        let draw = ui.draw();
        let end_ink = cx.resolve(&style.end.color);
        let at_end = |size: Vec2, top: f32| Pos2::new(flow.take_end(size.x).0.left(), top);
        let high = draw.layout(&TextRun::new(self.high.as_str()).role(style.end.role).color(end_ink), rect.width());
        draw.galley(at_end(high.size(), rect.top()), &high);
        if let Some(low) = &self.low {
            let low = draw.layout(&TextRun::new(low.as_str()).role(style.end.role).color(end_ink), rect.width());
            draw.galley(at_end(low.size(), rect.bottom() - low.size().y), &low);
        }
        let name = draw.layout(&GraphScale::name_run(cx.resolved.label, style).color(cx.resolve(&style.name.color)), rect.width());
        let legend: Vec<_> = self
            .legend
            .iter()
            .enumerate()
            .map(|(index, text)| draw.layout(&TextRun::new(text.as_str()).role(style.end.role).color(style.dimensions[index % 4]), rect.width()))
            .collect();
        let legend_h = legend.iter().map(|name| name.size().y).fold(0.0, f32::max);
        let top = rect.center().y - (name.size().y + legend_h) / 2.0;
        draw.galley(Pos2::new(flow.take_start(name.size().x).0.left(), top), &name);
        let mut rest = flow;
        for text in &legend {
            let (cell, after) = rest.take_start(text.size().x);
            draw.galley(Pos2::new(cell.left(), top + name.size().y), text);
            rest = after.take_start(style.gap).1;
        }
    }

    fn access(&self, access: &mut craft_ui::contract::Access, cx: &Cx<'_, Self>) {
        let mut value = self.legend.join(" ");
        for end in std::iter::once(&self.high).chain(self.low.as_ref()) {
            if !value.is_empty() {
                value.push_str(", ");
            }
            value.push_str(end);
        }
        if cx.part_if_declared(SCALE.at(0)).is_some() {
            let node = access.node(SCALE.at(0), Role::SPLITTER);
            node.name = Name::Text(format!("{}, {}", cx.resolved.label, cx.words::<GraphEditorWords>().scale.as_str()));
        }
        access.value(value);
    }

    fn finish(self, cx: Cx<'_, Self>) -> EditResponse<GraphRange> {
        cx.edit_response()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::{GraphMode, GraphRange, scaled};
    use craft_ui::testing::trial;

    /// A curve a wide range shows small at its foot grows to fill the plot, and stays whole until then.
    #[trial]
    fn a_narrowing_range_comes_to_the_curves() {
        let fit = (0.0, 100.0);
        let wide = GraphRange { low: -50.0, high: 5000.0, ..GraphRange::default() };
        let mut span = wide.high - wide.low;
        for factor in [0.8, 0.3, 0.1, 0.05, 0.021] {
            let next = scaled(&wide, fit, factor);
            assert!(next.high - next.low < span, "{factor}: {next:?}");
            assert!(next.low <= fit.0 && next.high >= fit.1, "{factor}: the curves stay in sight, {next:?}");
            assert!(!next.auto_zoom);
            span = next.high - next.low;
        }
        let near = scaled(&wide, fit, 0.01);
        assert!(near.low > fit.0 && near.high < fit.1, "past the fit it zooms into the middle of them: {near:?}");
        let there = scaled(&scaled(&wide, fit, 1.6), fit, 1.0 / 1.6);
        assert!((there.low - wide.low).abs() < 60.0 && (there.high - wide.high).abs() < 60.0, "wider and back: {there:?}");
    }

    #[trial]
    fn a_speed_graph_keeps_its_foot() {
        let range = GraphRange { low: 0.0, high: 900.0, mode: GraphMode::Speed, ..GraphRange::default() };
        let next = scaled(&range, (-8.0, 100.0), 0.5);
        assert_eq!(next.low, -8.0);
        assert!(next.high < 900.0 && next.high > 100.0, "{next:?}");
    }
}
