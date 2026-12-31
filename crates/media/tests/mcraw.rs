//! The MCRAW reader against files the writer makes, in both packings, against damaged ones, and against a real
//! recording where one is at hand (`CRAFT_RAW_SAMPLES`).

use craft_media::mcraw::{Error, File, Writer, WriterFrame, sniff};

const CAMERA: &str = r#"{"sensorArrangment":"gbrg","whiteLevel":1023.0,"blackLevel":[64.0,64.0,64.0,64.0],
"colorIlluminant1":"d65","colorIlluminant2":"standarda","colorMatrix1":[1,0,0,0,1,0,0,0,1],"colorMatrix2":[0,0,0,0,0,0,0,0,0],
"extraData":{"audioSampleRate":48000,"audioChannels":2}}"#;

/// A picture that is smooth in places, noisy in others and reaches 16 bits in one corner.
fn picture(width: u32, height: u32, seed: u32) -> Vec<u16> {
    (0..width * height)
        .map(|i| {
            let (x, y) = (i % width, i / width);
            if x < 3 && y < 3 {
                u16::MAX - i as u16
            } else if y % 7 == 0 {
                (i.wrapping_mul(2_654_435_761).wrapping_add(seed) >> 19) as u16
            } else {
                (64 + x + y * 2 + seed) as u16
            }
        })
        .collect()
}

const SECOND: i64 = 1_000_000_000;
/// An arbitrary start of the recording clock.
const START: i64 = 5_000 * SECOND;

fn made(width: u32, height: u32, legacy: bool, frames: u32) -> Vec<u8> {
    let mut w = Writer::new(CAMERA);
    for n in 0..frames {
        let samples = picture(width, height, n);
        let time_nanos = START + i64::from(n) * SECOND / 30;
        w.frame(&WriterFrame { time_nanos, width, height, samples: &samples, as_shot_neutral: [0.5, 1.0, 0.625], legacy });
    }
    // 100 ms of sound from 0.2 s on, its recorded times uneven, then a piece after a gap of half a second
    let piece: Vec<i16> = (0..2400).map(|i| i as i16).collect();
    w.audio(&piece, START + SECOND / 5);
    w.audio(&piece, START + SECOND / 5 + 35_000_000);
    w.audio(&piece, START + SECOND);
    w.finish()
}

#[test]
fn both_packings_give_the_pictures_back() {
    for legacy in [false, true] {
        // a width and a height that are no whole number of blocks
        for (width, height) in [(64, 4), (130, 10), (96, 7)] {
            let file = made(width, height, legacy, 3);
            assert!(sniff(&file));
            let opened = File::open(&file).expect("opens");
            assert_eq!(opened.frame_count(), 3, "{legacy}");
            assert_eq!(opened.camera().cfa, "gbrg");
            assert!(opened.camera().color_matrix[0].is_some() && opened.camera().color_matrix[1].is_none(), "all zeros is no matrix");
            for n in [0, 2] {
                let (info, samples) = opened.frame(&file, n).unwrap_or_else(|e| panic!("legacy {legacy} {width}x{height}: {e}"));
                assert_eq!((info.width, info.height), (width, height));
                assert_eq!(info.as_shot_neutral, Some([0.5, 1.0, 0.625]));
                assert_eq!(samples, picture(width, height, n as u32), "legacy {legacy} {width}x{height} frame {n}");
            }
            assert!(opened.frame_time(0) == Some(0) && opened.frame_time(2) > opened.frame_time(1), "times run from the first frame");
        }
    }
}

#[test]
fn sound_is_placed_by_its_recorded_times_and_stays_continuous() {
    let file = made(64, 4, false, 2);
    let opened = File::open(&file).expect("opens");
    let audio = opened.audio().expect("sound");
    assert_eq!((audio.sample_rate, audio.channels, audio.chunks.len()), (48_000, 2, 3));
    let [a, b, c] = [audio.chunks[0], audio.chunks[1], audio.chunks[2]];
    assert_eq!(a.start, 9600, "0.2 s after the first picture");
    assert_eq!(b.start, a.start + i64::from(a.frames), "an uneven clock does not tear continuous sound");
    assert_eq!(c.start, 48_000, "a gap stays a gap");
    assert_eq!(opened.audio_samples(&file, 1).expect("samples").get(..3), Some(&[0, 1, 2][..]));
}

#[test]
fn what_is_not_a_readable_file_says_so() {
    assert!(matches!(File::open(&b"RIFF....".to_vec()), Err(Error::NotMcraw)));
    let file = made(64, 4, false, 2);
    // a recording that was cut short has no frame table
    let cut = file[..file.len() - 30].to_vec();
    assert!(matches!(File::open(&cut), Err(Error::Malformed(_))));
}

/// Seeded damage: any byte changed, any length. Nothing may panic, and what opens reads or refuses its frames.
#[test]
fn damaged_files_never_panic() {
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut next = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below.max(1) as u64) as usize
    };
    for legacy in [false, true] {
        let file = made(130, 10, legacy, 2);
        for round in 0..3000 {
            let mut damaged = file.clone();
            for _ in 0..1 + next(4) {
                let at = next(damaged.len());
                damaged[at] = match next(3) {
                    0 => 0xff,
                    1 => 0,
                    _ => next(256) as u8,
                };
            }
            if round % 3 == 0 {
                damaged.truncate(next(damaged.len()));
            }
            let Ok(opened) = File::open(&damaged) else { continue };
            for n in 0..opened.frame_count().min(3) {
                let _ = opened.frame(&damaged, n);
            }
            for n in 0..opened.audio().map_or(0, |a| a.chunks.len().min(4)) {
                let _ = opened.audio_samples(&damaged, n);
            }
        }
    }
}

/// The real recording, where the folder of samples is given: frames at the start, the middle and the end unpack to
/// pictures that are neither empty nor past the clip level, and it has its sound.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_real_recording_decodes() {
    let Some(folder) = std::env::var_os("CRAFT_RAW_SAMPLES") else { return };
    let folder = std::path::Path::new(&folder).join("mcraw");
    let files: Vec<_> = std::fs::read_dir(&folder).expect("the mcraw samples").filter_map(|e| Some(e.ok()?.path())).collect();
    assert!(!files.is_empty());
    for path in files.iter().filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("mcraw"))) {
        let source = craft_media::FileReader::open(path).expect("open the sample");
        let file = File::open(&source).expect("reads the sample");
        let count = file.frame_count();
        for n in [0, count / 2, count - 1] {
            let (info, samples) = file.frame(&source, n).expect("decodes");
            assert_eq!(samples.len(), (info.width * info.height) as usize);
            let white = info.white.unwrap_or(file.camera().white);
            let over = samples.iter().filter(|&&s| f32::from(s) > white).count();
            let mean = samples.iter().map(|&s| u64::from(s)).sum::<u64>() / samples.len() as u64;
            let black = u64::from(info.black.unwrap_or(file.camera().black)[0] as u16);
            println!("frame {n} of {count}: {}x{}, mean {mean}, over white {over}", info.width, info.height);
            assert!(over == 0 && mean > black && (mean as f32) < white);
            let shading = info.shading.expect("its lens shading map");
            assert!(info.sensor.0 >= info.width && shading.gains.iter().all(|g| g.len() == (shading.columns * shading.rows) as usize));
        }
        assert!(file.audio().is_some_and(|a| !a.chunks.is_empty()), "sound");
    }
}

/// One 8 x 8 frame in a file whose camera says `camera` more and whose frame says `frame` more.
fn described(camera: &str, frame: &str) -> File {
    File::open(&clip(camera, frame)).expect("opens")
}

fn clip(camera: &str, frame: &str) -> Vec<u8> {
    let head = format!("{}{camera}}}", CAMERA.strip_suffix('}').expect("an object"));
    let mut w = Writer::new(&head);
    let samples = picture(8, 8, 0);
    let one = WriterFrame { time_nanos: START, width: 8, height: 8, samples: &samples, as_shot_neutral: [1.0; 3], legacy: false };
    w.frame_with(&one, frame);
    w.finish()
}

fn info(camera: &str, frame: &str) -> craft_media::mcraw::FrameInfo {
    described(camera, frame).frame_info(&clip(camera, frame), 0).expect("a frame")
}

fn channel_map(channels: [f32; 4]) -> String {
    let one = |g: f32| format!("[{g},{g},{g},{g},{g},{g}]");
    format!(
        r#""lensShadingMapWidth":3,"lensShadingMapHeight":2,"lensShadingMap":[{},{},{},{}]"#,
        one(channels[0]),
        one(channels[1]),
        one(channels[2]),
        one(channels[3])
    )
}

#[test]
fn a_frame_says_how_it_was_held_and_where_it_was_cut_from() {
    let i = info("", r#""orientation":0,"originalWidth":16,"originalHeight":16,"isBinned":true"#);
    assert_eq!((i.orientation, i.sensor, i.binned), (Some(0), (16, 16), true));
    let i = info("", "");
    assert_eq!((i.orientation, i.sensor, i.binned), (None, (8, 8), false));
    // a code that is not one of the four, and a side smaller than the picture, say nothing
    let i = info("", r#""orientation":5,"originalWidth":0,"originalHeight":12"#);
    assert_eq!((i.orientation, i.sensor), (None, (8, 12)));
}

#[test]
fn a_camera_says_how_its_sensor_is_mounted() {
    let mounted = |more: &str| {
        let f = described(more, "");
        (f.camera().sensor_orientation, f.camera().front_facing)
    };
    assert_eq!(mounted(""), (None, false));
    assert_eq!(mounted(r#","sensorOrientation":270,"lensFacing":0"#), (Some(270), true));
    assert_eq!(mounted(r#","sensorOrientation":90,"lensFacing":1"#), (Some(90), false));
    assert_eq!(mounted(r#","sensorOrientation":45"#), (None, false));
}

#[test]
fn a_frame_carries_its_lens_shading_map() {
    let i = info("", &channel_map([4.0, 3.0, 2.5, 2.0]));
    let m = i.shading.expect("a map");
    assert_eq!((m.columns, m.rows), (3, 2));
    assert_eq!(m.gains.each_ref().map(|g| (g.len(), g[0])), [(6, 4.0), (6, 3.0), (6, 2.5), (6, 2.0)]);
    assert!(info("", "").shading.is_none());
}

#[test]
fn a_map_that_cannot_be_is_left_out_and_the_frame_still_reads() {
    let good = channel_map([2.0; 4]);
    let bad = [
        channel_map([0.0, 2.0, 2.0, 2.0]),
        channel_map([2.0, -3.0, 2.0, 2.0]),
        channel_map([2.0, 2.0, 1e9, 2.0]),
        channel_map([2.0, 2.0, 2.0, 0.5]),
        good.replace(r#""lensShadingMapWidth":3"#, r#""lensShadingMapWidth":4"#),
        good.replace(r#""lensShadingMapWidth":3"#, r#""lensShadingMapWidth":1"#),
        good.replace(r#""lensShadingMapHeight":2"#, r#""lensShadingMapHeight":4000000000"#),
        good.replace("[2,2,2,2,2,2]", "[2,2,2,2,2,null]"),
        good.replace("[2,2,2,2,2,2]", r#""2""#),
        r#""lensShadingMapWidth":3,"lensShadingMapHeight":2,"lensShadingMap":[[2,2,2,2,2,2]]"#.to_string(),
    ];
    for frame in bad {
        let bytes = clip("", &frame);
        let file = File::open(&bytes).expect("opens");
        let (i, samples) = file.frame(&bytes, 0).expect("the picture reads");
        assert!(i.shading.is_none(), "{frame}");
        assert_eq!(samples.len(), 64);
    }
}

fn one_frame(camera: &str, members: &str) -> Vec<u8> {
    let mut w = Writer::new(camera);
    let samples = picture(64, 4, 0);
    w.frame_with(
        &WriterFrame { time_nanos: START, width: 64, height: 4, samples: &samples, as_shot_neutral: [0.5, 1.0, 0.625], legacy: false },
        members,
    );
    w.finish()
}

fn map(values: &str, points: usize) -> String {
    let list = format!("[{}]", vec![values; points].join(","));
    format!(
        r#""originalWidth":80,"originalHeight":6,"lensShadingMapWidth":3,"lensShadingMapHeight":2,"lensShadingMap":[{list},{list},{list},{list}]"#
    )
}

#[test]
fn a_lens_shading_map_is_handed_out_only_when_it_is_whole_and_wanted() {
    let read = |file: Vec<u8>| File::open(&file).expect("opens").frame_info(&file, 0).expect("described");
    let info = read(one_frame(CAMERA, &map("2.5", 6)));
    let shading = info.shading.expect("a map");
    assert_eq!((shading.columns, shading.rows, shading.gains[3].len(), info.sensor), (3, 2, 6, (80, 6)));
    for damaged in [map("2.5", 5), map("0.2", 6), map("40", 6), map("\"2\"", 6), map("null", 6)] {
        assert!(read(one_frame(CAMERA, &damaged)).shading.is_none(), "{damaged}");
    }
    assert!(read(one_frame(CAMERA, "")).shading.is_none());
    let off = CAMERA.replacen('{', r#"{"deviceSpecificProfile":{"disableShadingMap":true},"#, 1);
    assert!(read(one_frame(&off, &map("2.5", 6))).shading.is_none(), "the file switches it off");
}

/// The offset of every sound piece's item, in the order written.
fn sound_pieces(file: &[u8]) -> Vec<usize> {
    let mut at = 8;
    let mut found = Vec::new();
    while at + 8 <= file.len() {
        let number = |i: usize| u32::from_le_bytes([file[i], file[i + 1], file[i + 2], file[i + 3]]);
        let (kind, size) = (number(at), number(at + 4) as usize);
        if kind == 5 {
            found.push(at);
        }
        if kind == 4 {
            break;
        }
        at += 8 + size;
    }
    found
}

#[test]
fn a_piece_of_sound_that_does_not_read_is_silent_and_the_rest_stays_in_step() {
    use craft_media::mcraw::LostSound;
    let file = made(64, 4, false, 2);
    let pieces = sound_pieces(&file);
    let whole = File::open(&file).expect("opens");
    assert_eq!(whole.lost_sound(), None);
    let starts: Vec<i64> = whole.audio().expect("sound").chunks.iter().map(|c| c.start).collect();
    // a bad header: the second piece's item says it is something else
    let mut damaged = file.clone();
    damaged[pieces[1]] = 9;
    let opened = File::open(&damaged).expect("opens");
    let left: Vec<i64> = opened.audio().expect("the rest").chunks.iter().map(|c| c.start).collect();
    assert_eq!(opened.lost_sound(), Some(LostSound::Pieces(1)));
    assert_eq!(left, [starts[0], starts[2]]);
    // from the end of the piece before to the start of the next: a gap in the recording cannot be told from it
    assert_eq!(opened.audio().expect("the rest").lost, [(starts[0] + 1200, starts[2])]);
    assert!(whole.audio().expect("sound").lost.is_empty());
    // the last one: as long as the piece before it
    let mut damaged = file.clone();
    damaged[pieces[2]] = 9;
    let opened = File::open(&damaged).expect("opens");
    let end = starts[1] + 1200;
    assert_eq!(opened.audio().expect("the rest").lost, [(end, end + 1200)]);
    // a bad offset: the table's first entry points outside the file
    let entry = file.windows(8).rposition(|w| w == (pieces[0] as u64).to_le_bytes()).expect("the table's entry");
    let mut damaged = file.clone();
    damaged[entry..entry + 8].copy_from_slice(&u64::MAX.to_le_bytes());
    let opened = File::open(&damaged).expect("opens");
    assert_eq!(opened.lost_sound(), Some(LostSound::Pieces(1)));
    let first = opened.audio().expect("the rest").chunks[0].start;
    assert!(first > starts[0] && first < starts[2], "placed by its own time: {first}");
    assert_eq!(opened.audio().expect("the rest").lost, [(0, first)]);
    // a table that cannot be: nothing of the sound can be used, and it is said
    let count = entry - 16;
    let mut damaged = file.clone();
    damaged[count..count + 8].copy_from_slice(&u64::MAX.to_le_bytes());
    let opened = File::open(&damaged).expect("pictures still open");
    assert!(opened.audio().is_none());
    assert_eq!(opened.lost_sound(), Some(LostSound::All));
}
