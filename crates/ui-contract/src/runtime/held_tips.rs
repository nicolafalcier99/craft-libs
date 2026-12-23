//! The tooltips the pointer holds in each viewport.
//!
//! The box of a component only the keyboard is on makes way for the one the pointer is on, so each box tells here whether
//! the pointer holds it. `contract::tooltip` writes and reads the record while components show; the end of the pass drops
//! what is gone, and a replay compares it as an input.

use crate::runtime::egui::{pass, repaint};
use crate::runtime::frame::{self, PerViewport};
use crate::runtime::{focus, memory};

/// A component whose box shows, or waits to, because the pointer is on it.
#[derive(Clone, Debug, PartialEq)]
struct HeldTip {
    /// The component, or the raw response.
    owner: egui::Id,
    /// The box: a component may show one of its own and one at the pointer (`contract::tooltip::at_pointer`).
    id: egui::Id,
    /// It shows an explanation.
    grown: bool,
}

/// The boxes the pointer holds in one viewport. An entry stays while its component is shown and until a run of it says
/// otherwise, so a view that replays keeps it. A window that closes runs no pass that would drop its entries: they go
/// with the viewport's record.
#[derive(Default)]
pub(crate) struct HeldTips(Vec<HeldTip>);

/// The boxes the pointer holds in the running viewport, by component, and whether each has grown.
pub(crate) fn held_by_pointer(ctx: &egui::Context) -> Vec<(egui::Id, bool)> {
    PerViewport::<HeldTips>::with_existing(ctx, pass::current_viewport(ctx), |held| held.0.iter().map(|tip| (tip.owner, tip.grown)).collect())
        .unwrap_or_default()
}

/// Records that the pointer holds the box `id` of `owner`, `grown` or not, or with `None` that it does not.
pub(crate) fn hold(ctx: &egui::Context, (owner, id): (egui::Id, egui::Id), grown: Option<bool>) {
    let viewport = pass::current_viewport(ctx);
    let changed = match grown {
        Some(grown) => PerViewport::<HeldTips>::with(ctx, viewport, |held| match held.0.iter_mut().find(|tip| tip.id == id) {
            Some(tip) => std::mem::replace(&mut tip.grown, grown) != grown,
            None => {
                held.0.push(HeldTip { owner, id, grown });
                true
            }
        }),
        None => PerViewport::<HeldTips>::with_existing(ctx, viewport, |held| {
            let at = held.0.iter().position(|tip| tip.id == id);
            at.map(|at| held.0.swap_remove(at)).is_some()
        })
        .unwrap_or(false),
    };
    if changed {
        tell_keyboards(ctx, viewport);
    }
}

/// The pointer holds no box of the component `id`, which is shown without its box this pass.
pub(crate) fn let_go(ctx: &egui::Context, id: egui::Id) {
    hold(ctx, (id, id), None);
}

/// Asks for one more pass, in which the component the keyboard is on sees that the boxes the pointer holds changed: it may
/// have run already in this one. Nothing to ask while no focus ring shows.
fn tell_keyboards(ctx: &egui::Context, viewport: egui::ViewportId) {
    if focus::rings_show(ctx, viewport) {
        repaint::request_next_frame(ctx, viewport);
    }
}

/// The end hook: a box whose component this pass did not show is held no more.
pub(crate) fn end_pass(ctx: &egui::Context) {
    let held = held_by_pointer(ctx);
    if held.is_empty() {
        return;
    }
    let (viewport, pass) = (pass::current_viewport(ctx), frame::facts(ctx).pass_nr);
    let gone: Vec<egui::Id> = held.into_iter().map(|(owner, _)| owner).filter(|owner| memory::owner_pass(ctx, *owner) != Some(pass)).collect();
    if !gone.is_empty() {
        PerViewport::<HeldTips>::with_existing(ctx, viewport, |held| held.0.retain(|tip| !gone.contains(&tip.owner)));
        tell_keyboards(ctx, viewport);
    }
}
