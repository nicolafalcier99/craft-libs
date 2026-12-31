//! Motion blur of a clip's own Motion: the shutter is open around the frame's time for a share of the frame, and the
//! picture is the mean of the places its keyframes take it to while it is. Transform's shutter is its own
//! ([`crate::vfx::distort`]).

use filmcraft_geom::{Affine, Vec2};
use filmcraft_project::TrackItem;
use filmcraft_project::effect::SHUTTER_ANGLE;
use filmcraft_time::{FrameRate, Tick};

use crate::image::Image;
use crate::transitions::{MAX_BLUR_SAMPLES, peak_travel, samples_for, smear};

/// A move of fewer output pixels than this, over a whole shutter at the speed of its fastest part, is drawn sharp.
const VISIBLE: f32 = 0.5;

/// Whether `item`'s Motion draws a shutter: it is switched on, open and over keyframes that move.
pub(crate) fn blurs(item: &TrackItem) -> bool {
    item.effect("motion").is_some_and(|m| m.motion_blurs())
}

/// `layer`, the clip's picture, blurred at timeline time `t` on a canvas of `w` × `h`. `place` is where the layer's
/// pixels go on the canvas at an effect time.
///
/// Each sample's time is taken on the timeline and turned into the clip's effect time, so speed, reverse and frame
/// holds count. A held keyframe's jump is no move: the shutter stays on the side of it the frame's own time is on.
pub(crate) fn draw(item: &TrackItem, rate: FrameRate, t: Tick, layer: &Image, (w, h): (usize, usize), place: impl Fn(Tick) -> Affine + Sync) -> Image {
    let now = item.effect_time_at(t);
    let motion = item.effect("motion");
    let angle = motion.and_then(|m| m.params.get(SHUTTER_ANGLE)).map_or(180.0, |p| p.f64_at(now));
    let angle = if angle.is_finite() { angle.clamp(0.0, 360.0) } else { 0.0 };
    let open = angle / 360.0 * rate.frame_duration().0 as f64;
    let (mut first, mut last) = (Tick(i64::MIN), Tick(i64::MAX));
    for jump in motion.into_iter().flat_map(|m| m.jumps()) {
        // the value of a keyframe holds from its own time on
        if jump <= now {
            first = first.max(jump);
        } else {
            last = last.min(Tick(jump.0 - 1));
        }
    }
    // `k`: a share of the shutter's time, −0.5 (open) to 0.5 (close)
    let at = |k: f64| place(item.effect_time_at(Tick(t.0.saturating_add((k * open).round() as i64))).clamp(first, last));
    let corners = [(0.0, 0.0), (layer.w as f64, 0.0), (0.0, layer.h as f64), (layer.w as f64, layer.h as f64)];
    let travel = peak_travel(|share| {
        let m = at(f64::from(share) - 0.5);
        Some(
            corners
                .iter()
                .map(|&(x, y)| {
                    let p = m.apply(Vec2::new(x, y));
                    (p.x as f32, p.y as f32)
                })
                .collect(),
        )
    })
    .unwrap_or(0.0);
    if travel < VISIBLE {
        return layer.transformed(w, h, &at(0.0));
    }
    let samples = samples_for(travel);
    // Capped samples can land over a pixel apart: each few are spread over the way the picture goes from one to the
    // next at their time.
    let half = 0.5 / samples.saturating_sub(1).max(1) as f64;
    let spread = |part: &Image, k: f64| {
        let (before, after) = (at((k - half).max(-0.5)), at((k + half).min(0.5)));
        let step = after.then_apply(&before.inverse()?);
        Some(smear(part, |x, y| {
            let p = Vec2::new(f64::from(x), f64::from(y));
            let gap = step.apply(p) - p;
            (gap.x as f32, gap.y as f32)
        }))
    };
    let mut canvas = Image::new(w, h);
    let capped = samples >= MAX_BLUR_SAMPLES;
    crate::vfx::distort::motion_blurred(&mut canvas, samples, capped.then_some(&spread as &crate::vfx::distort::Spread), |sample, k| {
        *sample = layer.transformed(w, h, &at(k));
    });
    canvas
}

#[cfg(test)]
#[path = "motion_blur_tests.rs"]
mod tests;
