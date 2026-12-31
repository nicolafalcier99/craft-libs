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
//! The reader reports how each frame was held and hands out its lens shading map ([`ShadingMap`]); it neither turns
//! pictures nor applies the map, which is the developer's. What the fields mean: `orientation` and the camera's
//! `sensorOrientation` are named as `telemetry-parser` (Apache-2.0 or MIT) names them, and the map is Android's
//! `LensShadingMap`.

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
/// The most points of a lens shading map each way, and the largest gain one may give.
const MAX_MAP_SIDE: u64 = 256;
const MAX_GAIN: f64 = 32.0;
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
    /// How far clockwise (0, 90, 180 or 270 degrees) the sensor's picture is turned to stand upright with the
    /// phone held in portrait.
    pub sensor_orientation: Option<u16>,
    /// Whether the camera faces the person holding the phone.
    pub front_facing: bool,
}

/// How much brighter each part of the sensor has to be made to make up for the lens: gains on a grid that covers the
/// full sensor, its corners on the sensor's corners.
#[derive(Clone, Debug, PartialEq)]
pub struct ShadingMap {
    /// Points across.
    pub columns: u32,
    /// Points down.
    pub rows: u32,
    /// Red, green in even rows, green in odd rows, blue; each `columns * rows` gains, row by row.
    pub gains: [Vec<f32>; 4],
}

/// What a frame's JSON says.
#[derive(Clone, Debug, PartialEq)]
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
    /// How the phone was held: 0 portrait, 1 portrait upside down, 2 landscape, 3 landscape turned round.
    pub orientation: Option<u8>,
    /// The size of the full sensor, the picture being its middle; the picture's own size where the file does not say.
    pub sensor: (u32, u32),
    /// Whether one sample stands for two places of the sensor each way.
    pub binned: bool,
    /// The lens shading map, where the frame has a usable one and the file does not switch it off.
    pub shading: Option<std::sync::Arc<ShadingMap>>,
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
    /// Where pieces that do not read leave silence, as start and end in sample frames, in order: from the end of the
    /// piece before to the start of the next one, or as long as the piece before where none follows.
    pub lost: Vec<(i64, i64)>,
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

/// Sound of a file that cannot be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LostSound {
    /// Some pieces; the others are in their places, with silence where these were.
    Pieces(u32),
    /// The file has a sound table and nothing of it can be used.
    All,
}

/// An opened file: the camera, the frame table and the sound table. Frames are read on demand from the same source.
#[derive(Debug)]
pub struct File {
    camera: Camera,
    /// Time in nanoseconds and offset, in the order of time.
    frames: Vec<(i64, u64)>,
    audio: Option<Audio>,
    lost: Option<LostSound>,
    /// The file says its lens shading map is not to be used.
    no_shading: bool,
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

/// A frame's lens shading map, if it has one of a believable size and every gain is a number from 1 to [`MAX_GAIN`].
fn shading_map(v: &Value) -> Option<ShadingMap> {
    let side = |name: &str| v[name].as_u64().filter(|s| (2..=MAX_MAP_SIDE).contains(s));
    let (columns, rows) = (side("lensShadingMapWidth")?, side("lensShadingMapHeight")?);
    let points = usize::try_from(columns * rows).ok()?;
    let lists = v["lensShadingMap"].as_array().filter(|l| l.len() == 4)?;
    let mut gains: [Vec<f32>; 4] = Default::default();
    for (out, list) in gains.iter_mut().zip(lists) {
        let list = list.as_array().filter(|l| l.len() == points)?;
        // a gain a hair under 1 is a rounded 1
        *out = list.iter().map(|g| g.as_f64().filter(|g| (0.999..=MAX_GAIN).contains(g)).map(|g| g as f32)).collect::<Option<_>>()?;
    }
    Some(ShadingMap { columns: columns as u32, rows: rows as u32, gains })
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
        sensor_orientation: v["sensorOrientation"].as_u64().filter(|a| matches!(a, 0 | 90 | 180 | 270)).map(|a| a as u16),
        // Android's LENS_FACING_FRONT
        front_facing: v["lensFacing"].as_u64() == Some(0),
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

/// The length in sample frames of the piece of sound at `offset`, and its recorded time where it has one; `None`
/// where there is no readable 16-bit piece.
fn piece(src: &dyn ByteSource, offset: u64, channels: u16) -> Option<(u32, Option<i64>)> {
    let (kind, size) = item(src, offset).ok()?;
    if kind != AUDIO_DATA || size > MAX_AUDIO_CHUNK {
        return None;
    }
    let next = offset.checked_add(8 + u64::from(size))?;
    let time = match item(src, next) {
        Ok((AUDIO_DATA_METADATA, 8..)) => take(src, next + 8).ok().map(i64::from_le_bytes),
        _ => None,
    };
    Some((size / (2 * u32::from(channels)), time))
}

/// The sound's pieces placed on the picture's clock, `first` being the first picture's time. Recorded times are uneven
/// by some milliseconds while the sound is continuous, so a piece follows the one before it unless its time says
/// there is a gap. A piece that does not read leaves its place silent: the next one is placed by its own time.
fn sound(src: &dyn ByteSource, description: &Value, offsets: &[u64], first: i64) -> (Option<Audio>, Option<LostSound>) {
    if offsets.is_empty() {
        return (None, None);
    }
    let extra = &description["extraData"];
    let sample_rate = extra["audioSampleRate"].as_u64().filter(|r| (1..=768_000).contains(r));
    let channels = extra["audioChannels"].as_u64().filter(|c| (1..=64).contains(c));
    let (Some(sample_rate), Some(channels)) = (sample_rate, channels) else { return (None, Some(LostSound::All)) };
    let (sample_rate, channels) = (sample_rate as u32, channels as u16);
    let mut chunks: Vec<AudioChunk> = Vec::with_capacity(offsets.len());
    let (mut end, mut length, mut lost, mut broken) = (0i64, 0u32, 0u32, false);
    // where the last piece that reads ends, and the places after such pieces that stay silent
    let (mut read, mut silent) = (0i64, Vec::new());
    for &offset in offsets {
        let Some((frames, time)) = piece(src, offset, channels) else {
            // as long as the piece before it, where the next one has no time of its own
            end = end.saturating_add(i64::from(length));
            lost = lost.saturating_add(1);
            broken = true;
            continue;
        };
        let start = match time.map(|t| samples_in(t.saturating_sub(first), sample_rate)) {
            Some(t) if chunks.is_empty() || broken || t.saturating_sub(end) > samples_in(AUDIO_GAP_NANOS, sample_rate) => t,
            _ => end,
        };
        let start = chunks.last().map_or(start, |c| start.max(c.start));
        if broken && start > read {
            silent.push((read, start));
        }
        (end, length, broken) = (start.saturating_add(i64::from(frames)), frames, false);
        read = end;
        chunks.push(AudioChunk { start, frames, offset });
    }
    if chunks.is_empty() {
        return (None, Some(LostSound::All));
    }
    if broken && end > read {
        silent.push((read, end));
    }
    (Some(Audio { sample_rate, channels, chunks, lost: silent }), (lost > 0).then_some(LostSound::Pieces(lost)))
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
        let (audio, lost) = match sound_table(src, last) {
            Ok(Some(offsets)) => sound(src, &description, &offsets, first),
            Ok(None) => (None, None),
            Err(_) => (None, Some(LostSound::All)),
        };
        let off = |v: &Value| v["disableShadingMap"].as_bool() == Some(true);
        let no_shading = off(&description) || off(&description["deviceSpecificProfile"]);
        Ok(File { camera, frames, audio, lost, no_shading })
    }

    /// The camera's description.
    pub fn camera(&self) -> &Camera {
        &self.camera
    }

    /// The sound, when the file has sound this reader reads.
    pub fn audio(&self) -> Option<&Audio> {
        self.audio.as_ref()
    }

    /// What of the sound cannot be read, if anything.
    pub fn lost_sound(&self) -> Option<LostSound> {
        self.lost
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
        let full =
            |name: &str, side: u32| v[name].as_u64().filter(|s| (u64::from(side)..=u64::from(MAX_SIDE)).contains(s)).map_or(side, |s| s as u32);
        let sensor = (full("originalWidth", width), full("originalHeight", height));
        let binned = v["isBinned"].as_bool() == Some(true) && sensor.0 / 2 >= width && sensor.1 / 2 >= height;
        let info = FrameInfo {
            sensor,
            binned,
            shading: (!self.no_shading).then(|| shading_map(&v)).flatten().map(std::sync::Arc::new),
            width,
            height,
            as_shot_neutral: numbers::<3>(&v["asShotNeutral"]).filter(|n| n.iter().all(|&v| v > 0.0)),
            black: levels(&v["dynamicBlackLevel"]),
            white: v["dynamicWhiteLevel"].as_f64().filter(|w| (1.0..=65535.0).contains(w)).map(|w| w as f32),
            compression: v["compressionType"].as_u64().unwrap_or(0),
            orientation: v["orientation"].as_u64().filter(|o| *o <= 3).map(|o| o as u8),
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
