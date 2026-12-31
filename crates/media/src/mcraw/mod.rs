//! MCRAW (feature `mcraw`): the RAW video container of an Android recording app. Sensor data with per-frame white
//! balance and levels, the camera's colour matrices, and 16-bit PCM sound.
//!
//! The container layout and the two frame packings are those of the app maker's open reference decoder,
//! `motioncam-decoder`, Copyright 2023 MotionCam, licensed under the Apache License, Version 2.0 (the text is in
//! `licenses/motioncam-decoder/LICENSE.txt`). This is a new implementation in Rust, changed from that source: it
//! checks every offset, count and size the file gives before using it.
//!
//! Layout: `MOTION ` and a version byte (3), then items of `type u32, size u32, payload`. The first item is the
//! camera's JSON; each frame is a picture item followed by its JSON; the last 24 bytes point at the table of frame
//! offsets and times. Numbers are little-endian.
//!
//! The reader does not turn pictures by the recorded `orientation` and does not apply the lens shading map.

use serde_json::Value;

use crate::ByteSource;

mod unpack;
mod write;

pub use write::{Writer, WriterFrame};

/// The bytes every file starts with: the name and the container version this reader knows.
const MAGIC: &[u8; 8] = b"MOTION \x03";
const INDEX_MAGIC: u32 = 0x8A90_5612;

const BUFFER_INDEX: u32 = 0;
const BUFFER: u32 = 2;
const METADATA: u32 = 3;
const AUDIO_INDEX: u32 = 4;
const AUDIO_DATA: u32 = 5;
const AUDIO_DATA_METADATA: u32 = 6;

/// The most frames a file may list.
const MAX_FRAMES: u64 = 10_000_000;
const MAX_CHUNKS: u64 = 1_000_000;
const MAX_JSON: u32 = 16 << 20;
const MAX_AUDIO_CHUNK: u32 = 16 << 20;
/// The most items read after the last frame while looking for the sound's table.
const MAX_TAIL_ITEMS: usize = 100_000;
/// The largest side and the most pixels of a frame.
const MAX_SIDE: u32 = 16_384;
const MAX_PIXELS: u64 = 1 << 28;
/// A recorded time this far from where the samples so far end is a gap in the sound, not the clock's unevenness.
const AUDIO_GAP_NANOS: i64 = 50_000_000;

/// Why a file could not be read.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Not an MCRAW file, or a container version this reader does not know.
    #[error("not an MCRAW file of a known version")]
    NotMcraw,
    /// The file is damaged or cut short.
    #[error("damaged MCRAW file: {0}")]
    Malformed(&'static str),
    /// A way of storing the file uses that this reader does not have.
    #[error("unsupported MCRAW file: {0}")]
    Unsupported(&'static str),
    /// Reading failed.
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

type Result<T> = std::result::Result<T, Error>;

/// Whether `head` (the first bytes of a file) is an MCRAW file's.
pub fn sniff(head: &[u8]) -> bool {
    head.starts_with(MAGIC)
}

/// A 3 x 3 matrix, row by row.
pub type Matrix = [[f64; 3]; 3];

/// What the file says about the camera, for every frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Camera {
    /// The 2 x 2 colour filter, row by row: `rggb`, `bggr`, `grbg` or `gbrg`.
    pub cfa: &'static str,
    /// The black level of the four filter places, in the order of `cfa`.
    pub black: [f32; 4],
    /// The level a clipped sample has.
    pub white: f32,
    /// The DNG `LightSource` codes of the two calibrations (0: not named).
    pub illuminant: [u16; 2],
    /// XYZ to camera, one per calibration.
    pub color_matrix: [Option<Matrix>; 2],
    /// White-balanced camera to XYZ D50.
    pub forward_matrix: [Option<Matrix>; 2],
    /// The unit's own correction of the camera's colours.
    pub calibration_matrix: [Option<Matrix>; 2],
}

/// What a frame's JSON says.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameInfo {
    /// Width in samples.
    pub width: u32,
    /// Height in samples.
    pub height: u32,
    /// The camera's neutral as shot (the camera RGB of white).
    pub as_shot_neutral: Option<[f64; 3]>,
    /// This frame's black levels, where the camera says them.
    pub black: Option<[f32; 4]>,
    /// This frame's clip level, where the camera says it.
    pub white: Option<f32>,
    compression: u64,
}

/// The sound of a file.
#[derive(Clone, Debug)]
pub struct Audio {
    /// Sample frames a second.
    pub sample_rate: u32,
    /// Interleaved channels.
    pub channels: u16,
    /// The pieces the sound is stored in, in order.
    pub chunks: Vec<AudioChunk>,
}

/// One piece of sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioChunk {
    /// Where it starts, in sample frames from the first picture (negative: before it).
    pub start: i64,
    /// Its length in sample frames.
    pub frames: u32,
    offset: u64,
}

/// An opened file: the camera, the frame table and the sound table. Frames are read on demand from the same source.
#[derive(Debug)]
pub struct File {
    camera: Camera,
    /// Time in nanoseconds and offset, in the order of time.
    frames: Vec<(i64, u64)>,
    audio: Option<Audio>,
}

fn take<const N: usize>(src: &dyn ByteSource, at: u64) -> Result<[u8; N]> {
    let mut b = [0; N];
    src.read_at(at, &mut b)?;
    Ok(b)
}

/// `type, size` of the item at `at`, whose payload must lie inside the file.
fn item(src: &dyn ByteSource, at: u64) -> Result<(u32, u32)> {
    let b: [u8; 8] = take(src, at)?;
    let (kind, size) = (u32::from_le_bytes([b[0], b[1], b[2], b[3]]), u32::from_le_bytes([b[4], b[5], b[6], b[7]]));
    if at.checked_add(8 + u64::from(size)).is_none_or(|end| end > src.len()) {
        return Err(Error::Malformed("an item longer than the file"));
    }
    Ok((kind, size))
}

fn bytes(src: &dyn ByteSource, at: u64, len: u64) -> Result<Vec<u8>> {
    if at.checked_add(len).is_none_or(|end| end > src.len()) {
        return Err(Error::Malformed("data past the end of the file"));
    }
    let mut v = vec![0; usize::try_from(len).map_err(|_| Error::Malformed("data too large"))?];
    src.read_at(at, &mut v)?;
    Ok(v)
}

fn json(src: &dyn ByteSource, at: u64) -> Result<Value> {
    let (kind, size) = item(src, at)?;
    if kind != METADATA || size > MAX_JSON {
        return Err(Error::Malformed("no readable description"));
    }
    serde_json::from_slice(&bytes(src, at + 8, u64::from(size))?).map_err(|_| Error::Malformed("a description that is not JSON"))
}

fn numbers<const N: usize>(v: &Value) -> Option<[f64; N]> {
    let list = v.as_array().filter(|l| l.len() == N)?;
    let mut out = [0.0; N];
    for (slot, value) in out.iter_mut().zip(list) {
        *slot = value.as_f64().filter(|n| n.is_finite())?;
    }
    Some(out)
}

/// A matrix of nine numbers; all zeros is a file's way of having none.
fn matrix(v: &Value) -> Option<Matrix> {
    let m: [f64; 9] = numbers(v)?;
    m.iter().any(|&v| v != 0.0).then(|| [[m[0], m[1], m[2]], [m[3], m[4], m[5]], [m[6], m[7], m[8]]])
}

/// The DNG `LightSource` code of an illuminant's name.
fn illuminant(v: &Value) -> u16 {
    match v.as_str().unwrap_or_default() {
        "daylight" => 1,
        "fluorescent" => 2,
        "tungsten" => 3,
        "standarda" => 17,
        "standardb" => 18,
        "standardc" => 19,
        "d55" => 20,
        "d65" => 21,
        "d75" => 22,
        "d50" => 23,
        _ => 0,
    }
}

fn levels(v: &Value) -> Option<[f32; 4]> {
    numbers::<4>(v).map(|l| l.map(|v| v as f32))
}

fn camera(v: &Value) -> Result<Camera> {
    // the key is spelt this way in the files
    let arrangement = v.get("sensorArrangment").or_else(|| v.get("sensorArrangement")).and_then(Value::as_str);
    let cfa = ["rggb", "bggr", "grbg", "gbrg"]
        .into_iter()
        .find(|c| arrangement.is_some_and(|a| a.eq_ignore_ascii_case(c)))
        .ok_or(Error::Unsupported("this colour filter arrangement"))?;
    let white = v["whiteLevel"].as_f64().filter(|w| (1.0..=65535.0).contains(w)).ok_or(Error::Malformed("no usable clip level"))?;
    let black = levels(&v["blackLevel"]).ok_or(Error::Malformed("no usable black level"))?;
    let pair = |name: &str| [matrix(&v[format!("{name}1")]), matrix(&v[format!("{name}2")])];
    Ok(Camera {
        cfa,
        black,
        white: white as f32,
        illuminant: [illuminant(&v["colorIlluminant1"]), illuminant(&v["colorIlluminant2"])],
        color_matrix: pair("colorMatrix"),
        forward_matrix: pair("forwardMatrix"),
        calibration_matrix: pair("calibrationMatrix"),
    })
}

/// The frame table the file's last 24 bytes point at, in the order of time.
fn frame_table(src: &dyn ByteSource) -> Result<Vec<(i64, u64)>> {
    let tail = src.len().checked_sub(24).ok_or(Error::Malformed("no frame table"))?;
    let t: [u8; 24] = take(src, tail)?;
    let u32_at = |i: usize| u32::from_le_bytes([t[i], t[i + 1], t[i + 2], t[i + 3]]);
    if u32_at(0) != BUFFER_INDEX || u32_at(8) != INDEX_MAGIC {
        return Err(Error::Malformed("no frame table (a recording that was not finished has none)"));
    }
    let count = u64::from(u32_at(12));
    let at = u64::from_le_bytes([t[16], t[17], t[18], t[19], t[20], t[21], t[22], t[23]]);
    if count == 0 || count > MAX_FRAMES {
        return Err(Error::Malformed("a frame count that cannot be"));
    }
    let table = bytes(src, at, count * 16)?;
    let mut frames = Vec::with_capacity(table.len() / 16);
    for entry in table.as_chunks::<16>().0 {
        let (offset, time) = entry.split_at(8);
        let number = |b: &[u8]| b.try_into().map(i64::from_le_bytes).unwrap_or(-1);
        let offset = u64::try_from(number(offset)).ok().filter(|o| *o < src.len()).ok_or(Error::Malformed("a frame outside the file"))?;
        frames.push((number(time), offset));
    }
    frames.sort_unstable();
    frames.dedup_by_key(|f| f.0);
    Ok(frames)
}

/// Where the sound's pieces are: the table follows the last frame. `None`: the file has none.
fn sound_table(src: &dyn ByteSource, last_frame: u64) -> Result<Option<Vec<u64>>> {
    let mut at = last_frame;
    for _ in 0..MAX_TAIL_ITEMS {
        if at.checked_add(8).is_none_or(|end| end > src.len()) {
            break;
        }
        // whatever cannot be read as an item ends the walk: the frame table itself follows
        let Ok((kind, size)) = item(src, at) else { break };
        if kind == AUDIO_INDEX {
            let head: [u8; 16] = take(src, at + 8)?;
            let count = u64::from_le_bytes([head[0], head[1], head[2], head[3], head[4], head[5], head[6], head[7]]);
            if count > MAX_CHUNKS {
                return Err(Error::Malformed("a sound table that cannot be"));
            }
            let table = bytes(src, at + 24, count * 16)?;
            let offsets = table.as_chunks::<16>().0.iter().map(|e| u64::from_le_bytes([e[0], e[1], e[2], e[3], e[4], e[5], e[6], e[7]]));
            return Ok(Some(offsets.collect()));
        }
        if kind > 13 || kind == BUFFER_INDEX {
            break;
        }
        at += 8 + u64::from(size);
    }
    Ok(None)
}

/// Sample frames in `nanos` at `rate`, to the nearest.
fn samples_in(nanos: i64, rate: u32) -> i64 {
    let n = i128::from(nanos) * i128::from(rate);
    i64::try_from((n + n.signum() * 500_000_000) / 1_000_000_000).unwrap_or(i64::MAX)
}

/// The sound's pieces placed on the picture's clock, `first` being the first picture's time. Recorded times are uneven
/// by some milliseconds while the sound is continuous, so a piece follows the one before it unless its time says
/// there is a gap.
fn sound(src: &dyn ByteSource, description: &Value, offsets: &[u64], first: i64) -> Result<Option<Audio>> {
    let extra = &description["extraData"];
    let sample_rate = extra["audioSampleRate"].as_u64().filter(|r| (1..=768_000).contains(r));
    let channels = extra["audioChannels"].as_u64().filter(|c| (1..=64).contains(c));
    let (Some(sample_rate), Some(channels)) = (sample_rate, channels) else { return Ok(None) };
    let (sample_rate, channels) = (sample_rate as u32, channels as u16);
    let mut chunks = Vec::with_capacity(offsets.len());
    let mut end = 0i64;
    for &offset in offsets {
        let (kind, size) = item(src, offset)?;
        if kind != AUDIO_DATA {
            return Err(Error::Unsupported("sound that is not 16-bit PCM"));
        }
        if size > MAX_AUDIO_CHUNK {
            return Err(Error::Malformed("a piece of sound that is too large"));
        }
        let frames = size / (2 * u32::from(channels));
        let next = offset + 8 + u64::from(size);
        let time = match item(src, next) {
            Ok((AUDIO_DATA_METADATA, 8..)) => Some(i64::from_le_bytes(take(src, next + 8)?)),
            _ => None,
        };
        let start = match time.map(|t| t.saturating_sub(first)) {
            Some(t) if chunks.is_empty() || samples_in(t, sample_rate).saturating_sub(end) > samples_in(AUDIO_GAP_NANOS, sample_rate) => {
                samples_in(t, sample_rate)
            }
            _ => end,
        };
        end = start.saturating_add(i64::from(frames));
        chunks.push(AudioChunk { start, frames, offset });
    }
    Ok((!chunks.is_empty()).then_some(Audio { sample_rate, channels, chunks }))
}

impl File {
    /// Read the camera's description and the tables. No frame is read.
    pub fn open(src: &dyn ByteSource) -> Result<File> {
        if src.len() < 8 || !sniff(&take::<8>(src, 0)?) {
            return Err(Error::NotMcraw);
        }
        let description = json(src, 8)?;
        let camera = camera(&description)?;
        let frames = frame_table(src)?;
        let last = frames.iter().map(|f| f.1).max().unwrap_or(0);
        let first = frames.first().map_or(0, |f| f.0);
        // pictures still open when the sound cannot be read
        let audio = match sound_table(src, last) {
            Ok(Some(offsets)) => sound(src, &description, &offsets, first).ok().flatten(),
            _ => None,
        };
        Ok(File { camera, frames, audio })
    }

    /// The camera's description.
    pub fn camera(&self) -> &Camera {
        &self.camera
    }

    /// The sound, when the file has sound this reader reads.
    pub fn audio(&self) -> Option<&Audio> {
        self.audio.as_ref()
    }

    /// How many frames the file holds.
    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    /// Frame `i`'s time in nanoseconds from the first frame.
    pub fn frame_time(&self, i: usize) -> Option<i64> {
        let first = self.frames.first()?.0;
        self.frames.get(i).map(|f| f.0.saturating_sub(first))
    }

    /// The picture item of frame `i`: where its bytes are and how many, and what its JSON says.
    fn frame_parts(&self, src: &dyn ByteSource, i: usize) -> Result<(u64, u32, FrameInfo)> {
        let &(_, at) = self.frames.get(i).ok_or(Error::Malformed("no such frame"))?;
        let (kind, size) = item(src, at)?;
        if kind != BUFFER {
            return Err(Error::Malformed("no picture where the table says"));
        }
        let v = json(src, at + 8 + u64::from(size))?;
        let side = |name: &str| v[name].as_u64().filter(|s| (2..=u64::from(MAX_SIDE)).contains(s)).map(|s| s as u32);
        let (Some(width), Some(height)) = (side("width"), side("height")) else { return Err(Error::Malformed("no usable frame size")) };
        if u64::from(width) * u64::from(height) > MAX_PIXELS {
            return Err(Error::Malformed("a frame that is too large"));
        }
        let info = FrameInfo {
            width,
            height,
            as_shot_neutral: numbers::<3>(&v["asShotNeutral"]).filter(|n| n.iter().all(|&v| v > 0.0)),
            black: levels(&v["dynamicBlackLevel"]),
            white: v["dynamicWhiteLevel"].as_f64().filter(|w| (1.0..=65535.0).contains(w)).map(|w| w as f32),
            compression: v["compressionType"].as_u64().unwrap_or(0),
        };
        Ok((at + 8, size, info))
    }

    /// What frame `i`'s JSON says, without reading its picture.
    pub fn frame_info(&self, src: &dyn ByteSource, i: usize) -> Result<FrameInfo> {
        Ok(self.frame_parts(src, i)?.2)
    }

    /// Frame `i`: its description and its `width * height` sensor samples, row by row.
    pub fn frame(&self, src: &dyn ByteSource, i: usize) -> Result<(FrameInfo, Vec<u16>)> {
        let (at, size, info) = self.frame_parts(src, i)?;
        let (width, height) = (info.width as usize, info.height as usize);
        // the widest packing stores 16 bits a sample and a few bytes of block headers
        if u64::from(size) > u64::from(info.width) * u64::from(info.height) * 3 + (1 << 16) {
            return Err(Error::Malformed("a picture longer than its size allows"));
        }
        let data = bytes(src, at, u64::from(size))?;
        let samples = match info.compression {
            unpack::CURRENT => unpack::current(&data, width, height),
            unpack::LEGACY => unpack::legacy(&data, width, height),
            _ => return Err(Error::Unsupported("this way of packing a picture")),
        };
        Ok((info, samples.ok_or(Error::Malformed("a picture that does not unpack"))?))
    }

    /// The interleaved samples of sound piece `i`.
    pub fn audio_samples(&self, src: &dyn ByteSource, i: usize) -> Result<Vec<i16>> {
        let audio = self.audio.as_ref().ok_or(Error::Malformed("no sound"))?;
        let chunk = audio.chunks.get(i).ok_or(Error::Malformed("no such piece of sound"))?;
        let raw = bytes(src, chunk.offset + 8, u64::from(chunk.frames) * 2 * u64::from(audio.channels))?;
        Ok(raw.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect())
    }
}
