//! Writing MCRAW files: what tests make their clips with.
//! The layout is changed from `motioncam-decoder` (Apache-2.0, see the module above).

use super::unpack::{CURRENT, LEGACY, pack_current, pack_legacy};
use super::{AUDIO_DATA, AUDIO_DATA_METADATA, AUDIO_INDEX, BUFFER, BUFFER_INDEX, INDEX_MAGIC, MAGIC, METADATA};

/// One frame to write.
#[derive(Clone, Copy, Debug)]
pub struct WriterFrame<'a> {
    /// The recording clock's time of the frame.
    pub time_nanos: i64,
    /// Width in samples.
    pub width: u32,
    /// Height in samples.
    pub height: u32,
    /// `width * height` sensor samples.
    pub samples: &'a [u16],
    /// The camera's neutral as shot.
    pub as_shot_neutral: [f64; 3],
    /// Whether to use the legacy packing.
    pub legacy: bool,
}

/// Builds a file in memory: the camera's JSON first, then frames and sound in the order they are given.
#[derive(Debug)]
pub struct Writer {
    data: Vec<u8>,
    frames: Vec<(u64, i64)>,
    audio: Vec<u64>,
}

impl Writer {
    /// A file whose camera description is `camera` (JSON text).
    pub fn new(camera: &str) -> Writer {
        let mut w = Writer { data: MAGIC.to_vec(), frames: Vec::new(), audio: Vec::new() };
        w.item(METADATA, camera.as_bytes());
        w
    }

    fn item(&mut self, kind: u32, payload: &[u8]) {
        self.data.extend(kind.to_le_bytes());
        self.data.extend((payload.len() as u32).to_le_bytes());
        self.data.extend(payload);
    }

    /// Add one frame.
    pub fn frame(&mut self, f: &WriterFrame<'_>) {
        self.frame_with(f, "");
    }

    /// [`frame`](Self::frame) whose description also holds `members` (JSON members, without braces).
    pub fn frame_with(&mut self, f: &WriterFrame<'_>, members: &str) {
        self.frames.push((self.data.len() as u64, f.time_nanos));
        let (width, height) = (f.width as usize, f.height as usize);
        let picture = if f.legacy { pack_legacy(f.samples, width, height) } else { pack_current(f.samples, width, height) };
        self.item(BUFFER, &picture);
        let [r, g, b] = f.as_shot_neutral;
        let kind = if f.legacy { LEGACY } else { CURRENT };
        let comma = if members.is_empty() { "" } else { "," };
        let description =
            format!(r#"{{"width":{},"height":{},"compressionType":{kind},"asShotNeutral":[{r},{g},{b}]{comma}{members}}}"#, f.width, f.height);
        self.item(METADATA, description.as_bytes());
    }

    /// Add one piece of interleaved sound recorded at `time_nanos`.
    pub fn audio(&mut self, samples: &[i16], time_nanos: i64) {
        self.audio.push(self.data.len() as u64);
        let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        self.item(AUDIO_DATA, &bytes);
        self.item(AUDIO_DATA_METADATA, &time_nanos.to_le_bytes());
    }

    /// The finished file.
    pub fn finish(mut self) -> Vec<u8> {
        if !self.audio.is_empty() {
            let mut table = (self.audio.len() as i64).to_le_bytes().to_vec();
            table.extend(0i64.to_le_bytes());
            for offset in std::mem::take(&mut self.audio) {
                table.extend(offset.to_le_bytes());
                table.extend(0i64.to_le_bytes());
            }
            // the sound table is found by walking from the last frame
            self.item(AUDIO_INDEX, &table);
        }
        let at = self.data.len() as u64;
        for (offset, time) in std::mem::take(&mut self.frames) {
            self.data.extend(offset.to_le_bytes());
            self.data.extend(time.to_le_bytes());
        }
        let count = ((self.data.len() as u64 - at) / 16) as u32;
        let mut tail = INDEX_MAGIC.to_le_bytes().to_vec();
        tail.extend(count.to_le_bytes());
        tail.extend(at.to_le_bytes());
        self.item(BUFFER_INDEX, &tail);
        self.data
    }
}
