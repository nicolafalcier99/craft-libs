use std::sync::Arc;

use filmcraft_media::generators::GeneratorSource;
use filmcraft_media::{Generator, MediaSource};
use filmcraft_project::{Interpolation, ItemId, Label, MediaClip, MediaRef, Param, ParamValue, Project, SequenceSettings, TrackKind};
use filmcraft_time::{FrameRate, TICKS_PER_SECOND, Tick, TimeRange};

use crate::{Image, RenderOptions, SharedSource, SourceMap, render_sequence};

/// A red matte at a quarter of a 320 × 180 frame, moving across it over 24 frames.
fn moving(blur: bool, interp: Interpolation) -> (Project, ItemId, SourceMap) {
    let mut p = Project::new("blur");
    let mut map = SourceMap::default();
    let g = GeneratorSource::new(Generator::ColorMatte { color: [1.0, 0.0, 0.0, 1.0] }, 320, 180, FrameRate::FPS_24, Tick(10 * TICKS_PER_SECOND));
    let info = g.info().clone();
    let media = MediaRef::Generator(g.generator.clone());
    let red = p.add_item(
        "red",
        Label::Iris,
        filmcraft_project::ItemKind::Media(Box::new(MediaClip {
            media,
            info,
            interpret: Default::default(),
            mark_in: None,
            mark_out: None,
            markers: vec![],
            offline: false,
            proxy: None,
            proxy_made_from: None,
            identity: None,
            last_read: None,
        })),
        None,
    );
    map.0.insert(red, Arc::new(g) as SharedSource);
    let seq = p.new_sequence("s", SequenceSettings { width: 320, height: 180, frame_rate: FrameRate::FPS_24, ..Default::default() }, 1, 1, None);
    let r = FrameRate::FPS_24;
    let mut clip = p.make_track_item(red, TrackKind::Video, Tick::ZERO, TimeRange::new(Tick::ZERO, r.tick_of(48)), r).expect("clip");
    let motion = clip.effect_mut("motion").expect("motion");
    motion.params.get_mut("scale").expect("scale").value = ParamValue::Float(25.0);
    let position = motion.params.get_mut("position").expect("position");
    for (frame, x) in [(0, 40.0), (12, 280.0)] {
        position.put_keyframe(r.tick_of(frame), ParamValue::Vec2(filmcraft_geom::Vec2::new(x, 90.0)));
    }
    for key in &mut position.keyframes {
        key.interp = interp;
    }
    motion.params.insert("motion_blur".into(), Param::new(ParamValue::Bool(blur)));
    p.sequence_mut(seq).expect("sequence").video_tracks[0].items.push(clip);
    (p, seq, map)
}

fn frame(blur: bool, interp: Interpolation, at: i64) -> Image {
    let (p, seq, map) = moving(blur, interp);
    render_sequence(&p, seq, FrameRate::FPS_24.tick_of(at), RenderOptions::default(), &map)
}

/// Pixels of the middle row that are neither clear of the matte nor fully covered by it.
fn soft(img: &Image) -> usize {
    (0..img.w).filter(|&x| (0.1..0.9).contains(&img.get(x, img.h / 2)[0])).count()
}

#[test]
fn a_moving_clip_with_motion_blur_is_one_smear() {
    let (sharp, blurred) = (frame(false, Interpolation::Linear, 6), frame(true, Interpolation::Linear, 6));
    // 20 px a frame, half of it while the shutter is open: each edge of the matte ramps over about 10 px
    assert!(soft(&sharp) <= 4, "{}", soft(&sharp));
    assert!(soft(&blurred) >= 12, "{}", soft(&blurred));
}

#[test]
fn a_held_keyframe_jump_shows_one_place() {
    for at in [11, 12] {
        let blurred = frame(true, Interpolation::Hold, at);
        assert_eq!(blurred.px, frame(false, Interpolation::Hold, at).px, "frame {at}");
    }
}
