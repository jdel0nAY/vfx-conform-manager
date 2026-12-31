//! The one model every reader fills and every writer uses.
//!
//! Record positions are whole sequence frames counted from the first frame of the sequence, so a cut
//! can never drift. A clip's record range includes its dissolve overlap; `cut` is where the editor
//! placed the cut.
use craft_timeline::{FrameRate, Tick};

/// A whole received file.
#[derive(Clone, Debug, Default)]
pub struct Edit {
    pub format: String,
    pub sequences: Vec<Sequence>,
    pub media: Vec<Media>,
    /// What the reader could not carry, in its own words (whole file, not one shot).
    pub notes: Vec<String>,
    /// The file does not state its frame rate and none was given.
    pub rate_guessed: bool,
    /// The file does not state a picture size and none was given.
    pub size_guessed: bool,
}

#[derive(Clone, Debug)]
pub struct Sequence {
    pub name: String,
    pub rate: FrameRate,
    pub width: u32,
    pub height: u32,
    /// Timecode of the first frame, in frames.
    pub start_tc: i64,
    pub drop: bool,
    /// Picture tracks, bottom first.
    pub tracks: Vec<Track>,
    pub audio_clips: usize,
    /// Only used inside another sequence.
    pub nested: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Track {
    pub enabled: bool,
    pub clips: Vec<Clip>,
}

#[derive(Clone, Debug)]
pub struct Clip {
    pub name: String,
    pub reel: Option<String>,
    /// Index into [`Edit::media`].
    pub media: usize,
    pub rec_in: i64,
    /// One past the last frame.
    pub rec_out: i64,
    pub cut: i64,
    /// Frames of dissolve at the head; the clip below it in time keeps running underneath.
    pub fade_in: i64,
    /// Frames of fade to nothing at the tail.
    pub fade_out: i64,
    /// Name of the transition at the head, as the file gives it.
    pub transition: Option<String>,
    /// Lowest media time used, from the start of the file. `None`: only the timecode is known.
    pub src_in: Option<Tick>,
    /// The same point as a timecode, in frames at the sequence rate.
    pub src_tc: Option<i64>,
    pub speed: f64,
    pub reverse: bool,
    /// Freeze frame: `src_in` is held.
    pub hold: bool,
    /// The file describes a speed ramp that the format or reader flattened.
    pub ramp: bool,
    pub enabled: bool,
    /// Scale the picture to fit the sequence.
    pub fit: bool,
    pub motion: Motion,
    /// Effects with no equivalent, by name.
    pub effects: Vec<String>,
    /// Shot name given by Prep (`SH_0010`).
    pub shot: Option<String>,
}

impl Clip {
    pub fn len(&self) -> i64 {
        self.rec_out - self.rec_in
    }
    pub fn is_empty(&self) -> bool {
        self.len() <= 0
    }
    /// Media time covered by the clip.
    pub fn span(&self, rate: FrameRate) -> Tick {
        if self.hold { rate.frame_duration() } else { scale(rate.tick_of(self.len()), self.speed) }
    }
    /// Media time shown at sequence frame `f`; `None` when the file start is unknown.
    pub fn source_at(&self, f: i64, rate: FrameRate) -> Option<Tick> {
        let start = self.src_in?;
        if self.hold {
            return Some(start);
        }
        let n = if self.reverse { self.rec_out - 1 - f } else { f - self.rec_in };
        Some(start + scale(rate.tick_of(n), self.speed))
    }
    /// Run the clip `n` frames longer at its tail.
    pub fn extend_tail(&mut self, n: i64, rate: FrameRate) {
        self.rec_out += n;
        if self.reverse {
            self.shift_source(-n, rate);
        }
    }
    /// Start the clip `n` frames earlier.
    pub fn extend_head(&mut self, n: i64, rate: FrameRate) {
        self.rec_in -= n;
        if !self.reverse {
            self.shift_source(-n, rate);
        }
    }
    fn shift_source(&mut self, frames: i64, rate: FrameRate) {
        if self.hold {
            return;
        }
        if let Some(s) = &mut self.src_in {
            *s = *s + scale(rate.tick_of(frames), self.speed);
        }
        if let Some(tc) = &mut self.src_tc {
            *tc += (frames as f64 * self.speed).round() as i64;
        }
    }
    pub fn is_retimed(&self) -> bool {
        self.hold || self.reverse || (self.speed - 1.0).abs() > 1e-6
    }
}

/// `t` played at `speed`; exact at normal speed.
pub fn scale(t: Tick, speed: f64) -> Tick {
    if speed == 1.0 { t } else { Tick((t.0 as f64 * speed).round() as i64) }
}

/// Motion the format carries itself; `None` means the default.
#[derive(Clone, Debug, Default)]
pub struct Motion {
    /// Pixels in the sequence.
    pub position: Option<Anim>,
    /// Pixels in the source.
    pub anchor: Option<Anim>,
    /// Percent, x and y.
    pub scale: Option<Anim>,
    pub rotation: Option<Anim>,
    pub opacity: Option<Anim>,
    /// Blending mode by its Final Cut XML name, see [`BLENDS`]; `other` when that has none.
    pub blend: Option<String>,
}

/// Blending modes that come through, by their name in Final Cut XML.
pub const BLENDS: [&str; 10] = ["darken", "multiply", "lighten", "screen", "add", "overlay", "softlight", "hardlight", "difference", "subtract"];

impl Motion {
    pub fn all(&self) -> impl Iterator<Item = &Anim> {
        [&self.position, &self.anchor, &self.scale, &self.rotation, &self.opacity].into_iter().flatten()
    }
}

/// A value, or keys at media times. One-dimensional values use `[v, v]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Anim {
    pub value: [f64; 2],
    pub keys: Vec<(Tick, [f64; 2])>,
    /// Some keys ease; they come through as straight lines.
    pub eased: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MediaKind {
    File,
    Black,
    Color([f32; 4]),
    /// A generator or title with no equivalent.
    Generator(String),
    /// Index into [`Edit::sequences`].
    Nested(usize),
}

#[derive(Clone, Debug)]
pub struct Media {
    pub kind: MediaKind,
    pub name: String,
    /// Path as the file gives it.
    pub path: Option<String>,
    pub reel: Option<String>,
    /// Timecode of the first frame of the file, in frames at `rate`.
    pub start_tc: Option<i64>,
    pub rate: Option<FrameRate>,
    pub duration: Option<Tick>,
    pub size: Option<(u32, u32)>,
    pub still: bool,
    /// The edit itself says that this is a numbered sequence, not one still out of it.
    pub sequence: bool,
    pub link: Option<Linked>,
}

impl Media {
    pub fn new(kind: MediaKind, name: &str) -> Media {
        Media { kind, name: name.into(), path: None, reel: None, start_tc: None, rate: None, duration: None, size: None, still: false, sequence: false, link: None }
    }
    pub fn is_file(&self) -> bool {
        self.kind == MediaKind::File
    }
}

/// A file found on disk.
#[derive(Clone, Debug, PartialEq)]
pub struct Linked {
    pub path: String,
    /// First file of a numbered image sequence.
    pub sequence: bool,
    pub probe: Probe,
}

/// What ffprobe says about a file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Probe {
    pub width: u32,
    pub height: u32,
    pub rate: Option<FrameRate>,
    pub frames: Option<i64>,
    pub start_tc: Option<i64>,
    pub audio: bool,
    /// The picture has transparency.
    pub alpha: bool,
    /// Untagged HD, to be read as Rec. 709.
    pub assume_709: bool,
    /// YUV that does not say its matrix, at any size.
    pub no_matrix: bool,
    /// The matrix it names, as ffmpeg calls it; empty when it names none.
    pub matrix: String,
    /// The layer shown, of a picture file with several.
    pub layer: String,
    /// Pixel format, as ffmpeg calls it.
    pub pix: String,
    pub color: ColorTags,
}

/// What a file says about its colour, unchanged; empty when it says nothing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ColorTags {
    pub transfer: String,
    pub primaries: String,
    /// The camera's own notes, by name in lower case.
    pub camera: Vec<(String, String)>,
}

/// Frames per second as timecode counts them (24 for 23.976).
pub fn nominal(rate: FrameRate) -> i64 {
    rate.as_f64().round() as i64
}

/// `HH:MM:SS:FF`, with `;` before the frames for drop-frame.
pub fn timecode(frame: i64, rate: FrameRate, drop: bool) -> String {
    craft_timeline::timecode::format_timecode_frames(frame, rate, drop)
}

impl Sequence {
    pub fn duration(&self) -> i64 {
        self.tracks.iter().flat_map(|t| &t.clips).map(|c| c.rec_out).max().unwrap_or(0)
    }
    /// Record timecode of a sequence frame.
    pub fn tc(&self, frame: i64) -> String {
        timecode(self.start_tc + frame, self.rate, self.drop)
    }
    pub fn clips(&self) -> impl Iterator<Item = (usize, &Clip)> {
        self.tracks.iter().enumerate().flat_map(|(i, t)| t.clips.iter().map(move |c| (i, c)))
    }
}

/// The last part of a Windows, Mac or Linux path.
pub fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

pub fn stem(name: &str) -> &str {
    match name.rfind('.') {
        Some(i) if i > 0 => &name[..i],
        _ => name,
    }
}
