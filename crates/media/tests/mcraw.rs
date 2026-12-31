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
        }
        assert!(file.audio().is_some_and(|a| !a.chunks.is_empty()), "sound");
    }
}
