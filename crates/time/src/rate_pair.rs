//! What a clip of one frame rate and speed does in a sequence of another, in whole numbers.

use crate::{FrameRate, TICKS_PER_SECOND, Tick};

/// A fraction in lowest terms, with `den` above 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Ratio {
    pub num: i64,
    pub den: i64,
}

/// How a [`RatePair`]'s clip frames fit the sequence's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RateKind {
    /// One clip frame for each sequence frame.
    Even,
    /// Every second, third, ... clip frame is shown: the step is a whole number above 1.
    WholeSteps,
    /// Every clip frame is shown twice, three times, ...: the step is one whole part of a frame.
    WholeRepeats,
    /// Within 0.2 % of one of the three above, with the time from one frame that breaks the pattern to the next.
    NearEven { seconds_between_faults: Ratio },
    /// Clip frames are left out, unevenly.
    Loses,
    /// Clip frames are held, unevenly.
    Repeats,
}

/// "One frame in `n`" (see [`RatePair::one_in`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OneIn {
    pub n: i64,
    /// Whether the share is exactly 1/`n`, and not only close to it.
    pub exact: bool,
}

/// A clip's frame rate and speed against the rate of the sequence it plays in; made by [`rate_pair`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RatePair {
    /// Clip frames gone by for each sequence frame: clip rate x speed / sequence rate.
    pub step: Ratio,
    clip: FrameRate,
    sequence: FrameRate,
}

/// The speed is stored as a plain number: its fraction is the one with the smallest denominator this close to it.
const SPEED_UNITS: i128 = 1_000_000_000_000;
/// 1e-9 in [`SPEED_UNITS`].
const SPEED_TOLERANCE: i128 = 1_000;
/// Faster than this (100 000 000 %) has no meaning here, and keeps the arithmetic small.
const MAX_SPEED: f64 = 1e6;

/// What a clip of `clip_rate` playing at `speed` (1.0 is normal; the sign, which says backwards, does not matter) does
/// in a sequence of `sequence_rate`. `None` when a rate is not positive, the speed is 0 or not a number, or the
/// fraction does not fit in whole numbers.
pub fn rate_pair(clip_rate: FrameRate, speed: f64, sequence_rate: FrameRate) -> Option<RatePair> {
    let valid = |rate: FrameRate| rate.num > 0 && rate.den > 0;
    let speed = speed.abs();
    if !valid(clip_rate) || !valid(sequence_rate) || !speed.is_finite() || speed > MAX_SPEED {
        return None;
    }
    let units = (speed * SPEED_UNITS as f64).round() as i128;
    if units <= SPEED_TOLERANCE {
        return None;
    }
    let (speed_num, speed_den) = simplest((units - SPEED_TOLERANCE, SPEED_UNITS), (units + SPEED_TOLERANCE, SPEED_UNITS));
    let num = i128::from(clip_rate.num).checked_mul(speed_num)?.checked_mul(i128::from(sequence_rate.den))?;
    let den = i128::from(clip_rate.den).checked_mul(speed_den)?.checked_mul(i128::from(sequence_rate.num))?;
    Some(RatePair { step: reduced(num, den)?, clip: clip_rate, sequence: sequence_rate })
}

impl RatePair {
    pub fn kind(self) -> RateKind {
        let (p, q) = self.parts();
        // the even pattern nearest to the step: a whole number of steps, or one whole part of a frame
        let (num, den) = if p >= q { (rounded(p, q), 1) } else { (1, rounded(q, p)) };
        // |step - num/den| in units of 1/(q x den)
        let off = (p * den - num * q).abs();
        if off == 0 {
            return match (num, den) {
                (1, 1) => RateKind::Even,
                (_, 1) => RateKind::WholeSteps,
                _ => RateKind::WholeRepeats,
            };
        }
        // within 0.2 % of num/den
        if off.saturating_mul(500) <= num * q
            && let Some(seconds_between_faults) = self.seconds_between_faults(num, den, off)
        {
            return RateKind::NearEven { seconds_between_faults };
        }
        if p > q { RateKind::Loses } else { RateKind::Repeats }
    }

    /// A fault is one frame off the pattern `num/den`: it comes each time the difference has added up to one step of
    /// the pattern, or to one frame where the step is longer.
    fn seconds_between_faults(self, num: i128, den: i128, off: i128) -> Option<Ratio> {
        let (_, q) = self.parts();
        let pattern = num.min(den);
        let seconds = pattern.checked_mul(q)?.checked_mul(i128::from(self.sequence.den))?;
        let per = off.checked_mul(i128::from(self.sequence.num))?;
        reduced(seconds, per)
    }

    /// For [`RateKind::Loses`] the two step sizes (30 in 25: 1 and 2); for [`RateKind::Repeats`] for how many sequence
    /// frames a picture stands (24 in 25: 1 or 2).
    pub fn runs(self) -> Option<(i64, i64)> {
        let (p, q) = self.parts();
        let low = match self.kind() {
            RateKind::Loses if p % q != 0 => p / q,
            RateKind::Repeats => q / p,
            _ => return None,
        };
        Some((whole(low), whole(low + 1)))
    }

    /// Clip frames that no sequence frame shows, per second.
    pub fn lost_per_second(self) -> Ratio {
        let (p, q) = self.parts();
        self.per_second((p - q).max(0))
    }

    /// Sequence frames that show the picture before them again, per second.
    pub fn repeated_per_second(self) -> Ratio {
        let (p, q) = self.parts();
        self.per_second((q - p).max(0))
    }

    /// `frames` / q of a frame for each sequence frame, as a count per second.
    fn per_second(self, frames: i128) -> Ratio {
        let (_, q) = self.parts();
        let num = frames.saturating_mul(i128::from(self.sequence.num));
        let den = q.saturating_mul(i128::from(self.sequence.den));
        reduced(num, den).unwrap_or(Ratio { num: 0, den: 1 })
    }

    /// The share of the clip's frames that are left out, or that are shown one more time (above 1 where each frame
    /// stands for more than two sequence frames).
    pub fn share(self) -> Ratio {
        let (p, q) = self.parts();
        reduced((p - q).abs(), p).unwrap_or(Ratio { num: 0, den: 1 })
    }

    /// `n` for "one frame in n is left out" (or shown twice), when [`Self::share`] is within 1 % of 1/n and n is at
    /// least 2.
    pub fn one_in(self) -> Option<OneIn> {
        let share = self.share();
        let (num, den) = (i128::from(share.num), i128::from(share.den));
        if num == 0 {
            return None;
        }
        let n = rounded(den, num);
        // |share x n - 1| <= 1 %
        (n >= 2 && (num * n - den).abs() * 100 <= den).then(|| OneIn { n: whole(n), exact: num * n == den })
    }

    /// The speed at which every clip frame is shown once: sequence rate / clip rate.
    pub fn once_speed(self) -> Ratio {
        let num = i128::from(self.sequence.num) * i128::from(self.clip.den);
        let den = i128::from(self.sequence.den) * i128::from(self.clip.num);
        reduced(num, den).unwrap_or(Ratio { num: 1, den: 1 })
    }

    /// How late, at worst, the picture is that shows whole frames (the last one that has started), in the clip's own
    /// time.
    pub fn worst_lateness(self) -> Tick {
        let (_, q) = self.parts();
        let num = i128::from(TICKS_PER_SECOND).saturating_mul(i128::from(self.clip.den)).saturating_mul(q - 1);
        let den = i128::from(self.clip.num).saturating_mul(q);
        Tick(num.checked_div(den).map_or(0, whole))
    }

    fn parts(self) -> (i128, i128) {
        (i128::from(self.step.num), i128::from(self.step.den))
    }
}

/// `num / den`, both above 0, to the nearest whole number (halves up).
fn rounded(num: i128, den: i128) -> i128 {
    (num + den / 2) / den
}

fn whole(value: i128) -> i64 {
    value.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
}

/// `num / den` in lowest terms, for `num` from 0 and `den` above 0.
fn reduced(num: i128, den: i128) -> Option<Ratio> {
    if num < 0 || den <= 0 {
        return None;
    }
    let (mut a, mut b) = (num, den);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    Some(Ratio { num: i64::try_from(num / a).ok()?, den: i64::try_from(den / a).ok()? })
}

/// The fraction with the smallest denominator from `low` to `high`, each `(num, den)` with both above 0.
fn simplest(low: (i128, i128), high: (i128, i128)) -> (i128, i128) {
    let whole = low.0 / low.1;
    let rest = low.0 % low.1;
    if rest == 0 {
        return (whole, 1);
    }
    if (whole + 1) * high.1 <= high.0 {
        return (whole + 1, 1);
    }
    // both lie between `whole` and `whole + 1`: the same question about one over the rest
    let (num, den) = simplest((high.1, high.0 - whole * high.1), (low.1, rest));
    (whole * num + den, num)
}
