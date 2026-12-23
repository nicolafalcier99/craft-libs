//! `contract::explain`: a longer explanation of a control, shown in its tooltip box after a longer rest.
//!
//! An app hands a context an [`Explainer`]: a lookup from a control's facts to a text, and the seconds the pointer or
//! the keyboard rests on the control before the text joins the box. The control's tooltip, where it has one, still
//! shows after the usual delay; the same box then grows, the explanation on the lines under the name. A control with no
//! tooltip shows the explanation alone. A box with rich content keeps its content and takes no explanation.
//!
//! With no explainer nothing changes. The lookup runs only while the pointer or the keyboard is on a control.

use crate::runtime::egui::memory::Service;
use egui::Context;
use std::sync::Arc;

/// What a lookup is told about the control under the pointer or the keyboard.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct Explained<'a> {
    /// The control's or the part's automation key.
    pub key: Option<&'a str>,
    /// The id of the command the control is bound to.
    pub command: Option<&'a str>,
    /// Whether the control can be used now: a lookup can say what a disabled one needs.
    pub enabled: bool,
}

impl<'a> Explained<'a> {
    /// The facts of an enabled control keyed `key`.
    pub fn key(key: &'a str) -> Self {
        Explained { key: Some(key), command: None, enabled: true }
    }

    /// Sets the bound command's id.
    #[must_use]
    pub fn command(mut self, command: Option<&'a str>) -> Self {
        self.command = command;
        self
    }

    /// Sets whether the control can be used.
    #[must_use]
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

type Lookup = dyn Fn(&Explained<'_>) -> Option<String> + Send + Sync;

/// An app's explanations and the rest before they show.
#[derive(Clone)]
pub struct Explainer {
    wait: f64,
    lookup: Arc<Lookup>,
}

impl Explainer {
    /// Explanations from `lookup`, shown after `wait` seconds of rest.
    pub fn new(wait: f64, lookup: impl Fn(&Explained<'_>) -> Option<String> + Send + Sync + 'static) -> Self {
        let wait = if wait.is_finite() { wait.max(0.0) } else { 0.0 };
        Explainer { wait, lookup: Arc::new(lookup) }
    }

    /// The seconds of rest before an explanation shows.
    pub fn wait(&self) -> f64 {
        self.wait
    }

    /// The explanation of `control`, if the app has one.
    pub fn explain(&self, control: &Explained<'_>) -> Option<String> {
        (self.lookup)(control).filter(|text| !text.is_empty())
    }
}

#[derive(Default)]
struct Current(Option<Explainer>);

/// Hands `ctx` the explanations its tooltips show, or takes them away with `None`.
pub fn set_explainer(ctx: &Context, explainer: Option<Explainer>) {
    Service::<Current>::run(ctx, |current| current.0 = explainer);
}

/// The explainer `ctx` was handed.
pub fn explainer(ctx: &Context) -> Option<Explainer> {
    Service::<Current>::run(ctx, |current| current.0.clone())
}
