//! `rate_pair`: what a clip of one rate and speed does in a sequence of another.

use craft_time::{FrameRate, OneIn, RateKind, RatePair, Ratio, TICKS_PER_SECOND, rate_pair};

fn ratio(num: i64, den: i64) -> Ratio {
    Ratio { num, den }
}

fn pair(clip: FrameRate, speed: f64, sequence: FrameRate) -> RatePair {
    rate_pair(clip, speed, sequence).expect("valid rates and speed")
}

fn fps(n: i64) -> FrameRate {
    FrameRate::new(n, 1)
}

const NTSC_24: FrameRate = FrameRate::FPS_23_976;
const NTSC_30: FrameRate = FrameRate::FPS_29_97;
const NTSC_60: FrameRate = FrameRate::FPS_59_94;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Sort {
    Even,
    Steps,
    Holds,
    Near,
    Loses,
    Repeats,
}

fn sort(kind: RateKind) -> Sort {
    match kind {
        RateKind::Even => Sort::Even,
        RateKind::WholeSteps => Sort::Steps,
        RateKind::WholeRepeats => Sort::Holds,
        RateKind::NearEven { .. } => Sort::Near,
        RateKind::Loses => Sort::Loses,
        RateKind::Repeats => Sort::Repeats,
    }
}

/// The pairs of clip rate and sequence rate an editor meets, with the step (clip frames per sequence frame) of each.
#[test]
fn every_common_pair_has_its_exact_step_and_kind() {
    let table = [
        (fps(30), fps(25), (6, 5), Sort::Loses),
        (NTSC_30, fps(25), (1200, 1001), Sort::Loses),
        (fps(60), fps(25), (12, 5), Sort::Loses),
        (NTSC_60, fps(25), (2400, 1001), Sort::Loses),
        (fps(50), fps(25), (2, 1), Sort::Steps),
        (fps(100), fps(25), (4, 1), Sort::Steps),
        (fps(120), fps(25), (24, 5), Sort::Loses),
        (fps(24), fps(25), (24, 25), Sort::Repeats),
        (NTSC_24, fps(25), (960, 1001), Sort::Repeats),
        (fps(25), fps(24), (25, 24), Sort::Loses),
        (fps(25), fps(30), (5, 6), Sort::Repeats),
        (fps(24), fps(30), (4, 5), Sort::Repeats),
        (fps(30), fps(24), (5, 4), Sort::Loses),
        (fps(60), fps(30), (2, 1), Sort::Steps),
        (NTSC_60, fps(30), (2000, 1001), Sort::Near),
        (fps(15), fps(25), (3, 5), Sort::Repeats),
        (fps(20), fps(25), (4, 5), Sort::Repeats),
        (fps(15), fps(30), (1, 2), Sort::Holds),
        (fps(20), fps(30), (2, 3), Sort::Repeats),
        (NTSC_30, fps(30), (1000, 1001), Sort::Near),
        // the same rate, and the NTSC rates against their own kind
        (fps(25), fps(25), (1, 1), Sort::Even),
        (NTSC_30, NTSC_30, (1, 1), Sort::Even),
        (NTSC_60, NTSC_30, (2, 1), Sort::Steps),
        (NTSC_24, NTSC_30, (4, 5), Sort::Repeats),
        (NTSC_24, fps(24), (1000, 1001), Sort::Near),
        (fps(30), NTSC_30, (1001, 1000), Sort::Near),
    ];
    for (clip, sequence, (num, den), wanted) in table {
        let p = pair(clip, 1.0, sequence);
        assert_eq!(p.step, ratio(num, den), "{clip} in {sequence}");
        assert_eq!(sort(p.kind()), wanted, "{clip} in {sequence}");
    }
}

#[test]
fn the_speed_of_the_clip_is_part_of_the_step() {
    // 5/6 as the engine stores it: every frame of a 30 clip once in 25
    assert_eq!(pair(fps(30), 5.0 / 6.0, fps(25)).kind(), RateKind::Even);
    assert_eq!(pair(fps(60), 5.0 / 12.0, fps(25)).kind(), RateKind::Even);
    // a typed 83.33 % stays that number: close to even, not even
    let typed = pair(fps(30), 0.8333, fps(25));
    assert_eq!(typed.step, ratio(24999, 25000));
    assert_eq!(sort(typed.kind()), Sort::Near);
    // a speed makes an even clip uneven
    let slowed = pair(fps(25), 0.8, fps(25));
    assert_eq!((slowed.step, slowed.kind()), (ratio(4, 5), RateKind::Repeats));
    assert_eq!(slowed.one_in(), Some(OneIn { n: 4, exact: true }));
    // a clip played backwards steps the same
    assert_eq!(pair(fps(30), -1.0, fps(25)), pair(fps(30), 1.0, fps(25)));
}

#[test]
fn near_even_says_how_long_between_two_faults() {
    let seconds = |p: RatePair| match p.kind() {
        RateKind::NearEven { seconds_between_faults } => seconds_between_faults,
        other => panic!("{other:?}"),
    };
    // 29.97 in 30: a picture stands once more every 1001/30 seconds
    assert_eq!(seconds(pair(NTSC_30, 1.0, fps(30))), ratio(1001, 30));
    // 59.94 in 30: one step of one in place of two, every 1001/60 seconds
    assert_eq!(seconds(pair(NTSC_60, 1.0, fps(30))), ratio(1001, 60));
    // 14.985 in 30: each picture stands twice; an odd third time every 1001/30 seconds
    assert_eq!(seconds(pair(FrameRate::new(15000, 1001), 1.0, fps(30))), ratio(1001, 30));
    // the control: 30 in 25 is not near anything even
    assert_eq!(sort(pair(fps(30), 1.0, fps(25)).kind()), Sort::Loses);
}

#[test]
fn runs_are_the_two_steps_or_the_two_holds() {
    assert_eq!(pair(fps(30), 1.0, fps(25)).runs(), Some((1, 2)));
    assert_eq!(pair(fps(60), 1.0, fps(25)).runs(), Some((2, 3)));
    assert_eq!(pair(fps(120), 1.0, fps(25)).runs(), Some((4, 5)));
    assert_eq!(pair(fps(24), 1.0, fps(25)).runs(), Some((1, 2)));
    assert_eq!(pair(fps(25), 1.0, fps(60)).runs(), Some((2, 3)));
    for (clip, sequence) in [(25, 25), (50, 25), (15, 30)] {
        assert_eq!(pair(fps(clip), 1.0, fps(sequence)).runs(), None, "{clip} in {sequence} has one step only");
    }
}

#[test]
fn lost_and_repeated_frames_are_counted_per_second() {
    let both = |p: RatePair| (p.lost_per_second(), p.repeated_per_second());
    assert_eq!(both(pair(fps(30), 1.0, fps(25))), (ratio(5, 1), ratio(0, 1)));
    assert_eq!(both(pair(fps(24), 1.0, fps(25))), (ratio(0, 1), ratio(1, 1)));
    assert_eq!(both(pair(NTSC_24, 1.0, fps(25))), (ratio(0, 1), ratio(1025, 1001)));
    assert_eq!(both(pair(fps(25), 1.0, fps(25))), (ratio(0, 1), ratio(0, 1)));
}

#[test]
fn one_frame_in_n_only_where_that_is_true() {
    let one_in = |clip: FrameRate, sequence: i64| pair(clip, 1.0, fps(sequence)).one_in();
    assert_eq!(one_in(fps(30), 25), Some(OneIn { n: 6, exact: true }));
    assert_eq!(one_in(NTSC_30, 25), Some(OneIn { n: 6, exact: false }), "about one in six");
    assert_eq!(one_in(fps(24), 25), Some(OneIn { n: 24, exact: true }));
    // no clean N
    assert_eq!(one_in(fps(48), 25), None);
    assert_eq!(one_in(fps(50), 30), None);
    assert_eq!(one_in(NTSC_24, 25), None);
    assert_eq!(one_in(fps(15), 25), None);
    assert_eq!(one_in(fps(25), 25), None);
    // the shares those sentences are made of
    assert_eq!(pair(fps(48), 1.0, fps(25)).share(), ratio(23, 48));
    assert_eq!(pair(fps(50), 1.0, fps(30)).share(), ratio(2, 5));
    assert_eq!(pair(fps(15), 1.0, fps(25)).share(), ratio(2, 3));
}

#[test]
fn the_speed_that_shows_every_frame_once_and_the_lateness_of_whole_frames() {
    let p = pair(fps(30), 1.0, fps(25));
    assert_eq!(p.once_speed(), ratio(5, 6));
    assert_eq!(pair(NTSC_24, 1.0, fps(25)).once_speed(), ratio(1001, 960));
    // it does not depend on the speed the clip has now, and at that speed the clip is even
    assert_eq!(pair(fps(30), 2.0, fps(25)).once_speed(), ratio(5, 6));
    let once = p.once_speed();
    assert_eq!(pair(fps(30), once.num as f64 / once.den as f64, fps(25)).kind(), RateKind::Even);
    // 30 in 25: at most 4/5 of a source frame late (about 27 ms); nothing for an even clip
    assert_eq!(p.worst_lateness().0, TICKS_PER_SECOND * 4 / (30 * 5));
    assert_eq!(pair(fps(50), 1.0, fps(25)).worst_lateness().0, 0);
}

#[test]
fn a_clip_without_a_rate_or_a_speed_has_no_step() {
    for (clip, speed, sequence) in [
        (fps(0), 1.0, fps(25)),
        (fps(25), 1.0, FrameRate { num: 25, den: 0 }),
        (fps(25), 0.0, fps(25)),
        (fps(25), f64::NAN, fps(25)),
        (fps(25), f64::INFINITY, fps(25)),
        (FrameRate { num: i64::MAX, den: 1 }, 1e6, FrameRate { num: 1, den: i64::MAX }),
    ] {
        assert_eq!(rate_pair(clip, speed, sequence), None, "{clip:?} {speed} {sequence:?}");
    }
}
