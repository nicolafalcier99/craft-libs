//! What the held keys Shift, Alt and Cmd do on the lane's clips. A host may give each key another job; every job is a
//! flag, so two held keys combine.

use craft_keymap::Mods;

/// A key's job in a drag of a clip's end with the Selection tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EndDrag {
    /// The same trim as with no key.
    Same,
    /// The clip keeps its start and no other clip moves.
    InPlace,
    /// Later clips follow the end.
    Ripple,
    /// Only the picture or only the sound of a link.
    OneSide,
}

/// A key's job in a drag of a clip's body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum BodyDrag {
    /// The same move as with no key.
    Move,
    /// To another track, keeping the time.
    TrackOnly,
    /// A copy goes; the clip stays.
    Copy,
    /// The clips at the drop make room.
    Insert,
}

/// A key's job in a click on a clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ClipClick {
    /// The clip alone, as with no key.
    Select,
    /// Adds the clip to the selection, or takes it out.
    Toggle,
    /// Only the picture or only the sound of a link.
    OneSide,
    /// [`Toggle`](Self::Toggle) and [`OneSide`](Self::OneSide) at once.
    ToggleOneSide,
}

/// The job of each held key on the lane's clips, in the order Shift, Alt, Cmd.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct GestureKeys {
    /// Dragging a clip's end with the Selection tool. [`EndDrag::OneSide`] holds for the Ripple and Rate Stretch tools
    /// too; Cmd with Shift rolls whatever is set.
    pub end: [EndDrag; 3],
    /// Dragging a clip's body.
    pub body: [BodyDrag; 3],
    /// Clicking a clip.
    pub click: [ClipClick; 3],
    /// Keys with which the Razor cuts every track.
    pub razor_all_tracks: [bool; 3],
    /// Keys with which the Zoom tool zooms out.
    pub zoom_out: [bool; 3],
}

impl Default for GestureKeys {
    fn default() -> Self {
        GestureKeys {
            end: [EndDrag::Same, EndDrag::OneSide, EndDrag::Ripple],
            body: [BodyDrag::TrackOnly, BodyDrag::Copy, BodyDrag::Insert],
            click: [ClipClick::Toggle, ClipClick::OneSide, ClipClick::ToggleOneSide],
            razor_all_tracks: [true, false, false],
            zoom_out: [false, true, false],
        }
    }
}

/// Which of Shift, Alt and Cmd `mods` holds.
fn held(mods: Mods) -> [bool; 3] {
    [mods.shift, mods.alt, mods.cmd]
}

impl GestureKeys {
    /// These keys with `end` for a drag of a clip's end.
    pub fn with_end(mut self, end: [EndDrag; 3]) -> Self {
        self.end = end;
        self
    }

    /// These keys with `body` for a drag of a clip's body.
    pub fn with_body(mut self, body: [BodyDrag; 3]) -> Self {
        self.body = body;
        self
    }

    /// These keys with `click` for a click on a clip.
    pub fn with_click(mut self, click: [ClipClick; 3]) -> Self {
        self.click = click;
        self
    }

    /// These keys with `keys` making the Razor cut every track.
    pub fn with_razor_all_tracks(mut self, keys: [bool; 3]) -> Self {
        self.razor_all_tracks = keys;
        self
    }

    /// These keys with `keys` making the Zoom tool zoom out.
    pub fn with_zoom_out(mut self, keys: [bool; 3]) -> Self {
        self.zoom_out = keys;
        self
    }

    /// Whether a key held in `mods` has `job` at a clip's end.
    pub fn end_has(&self, mods: Mods, job: EndDrag) -> bool {
        any(&self.end, mods, |set| *set == job)
    }

    /// Whether a key held in `mods` has `job` on a clip's body.
    pub fn body_has(&self, mods: Mods, job: BodyDrag) -> bool {
        any(&self.body, mods, |set| *set == job)
    }

    /// Whether a click with `mods` adds or takes out, and whether it leaves the linked partners out.
    pub fn click_does(&self, mods: Mods) -> (bool, bool) {
        let toggle = any(&self.click, mods, |set| matches!(set, ClipClick::Toggle | ClipClick::ToggleOneSide));
        let one_side = any(&self.click, mods, |set| matches!(set, ClipClick::OneSide | ClipClick::ToggleOneSide));
        (toggle, one_side)
    }

    /// Whether a drag of an unselected clip with `mods` leaves the selection as it is: a key whose click only adds or
    /// takes out is held.
    pub fn keeps_selection(&self, mods: Mods) -> bool {
        any(&self.click, mods, |set| *set == ClipClick::Toggle)
    }

    /// Whether a Razor press with `mods` cuts every track.
    pub fn razor_cuts_all(&self, mods: Mods) -> bool {
        any(&self.razor_all_tracks, mods, |set| *set)
    }

    /// Whether a Zoom click with `mods` zooms out.
    pub fn zooms_out(&self, mods: Mods) -> bool {
        any(&self.zoom_out, mods, |set| *set)
    }
}

fn any<T>(jobs: &[T; 3], mods: Mods, is: impl Fn(&T) -> bool) -> bool {
    jobs.iter().zip(held(mods)).any(|(job, held)| held && is(job))
}
