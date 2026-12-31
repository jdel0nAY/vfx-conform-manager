//! Movies to hand on: the edit in one piece, and each shot alone with handles. H.264 to look at,
//! ProRes 4444 to work with. Pictures are made in 16 bits and every movie is counted afterwards.
use crate::Result;
use crate::develop::{Develop, Looks};
use crate::job::{Progress, STOPPED};
use crate::media::{Frames, matrix, probe, tool};
use crate::model::*;
use crate::screen::Screen;
use crate::write::{source_frames, start_of};
use craft_timeline::FrameRate;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct Options {
    /// The edit as it plays, in one movie.
    pub stringout: bool,
    /// Each shot alone, at the size and speed of its own file.
    pub shots: bool,
    pub h264: bool,
    pub prores: bool,
    /// Frames before and after what the edit uses, as far as the file goes.
    pub handles: i64,
    pub prefix: String,
    pub step: i64,
    pub pad: usize,
}

/// What is true for every movie of one export.
pub struct Style<'a> {
    pub looks: &'a Arc<Looks>,
    /// ffmpeg's name for the curve the pictures have.
    pub curve: &'a str,
    pub h264: bool,
    pub prores: bool,
}

/// One ffmpeg that takes 16-bit pictures and writes the asked kinds of movie.
struct Writer {
    child: Child,
    made: Vec<PathBuf>,
}

/// Sound from the editor's movie: the file, and the seconds in it where the edit starts.
pub struct Sound<'a> {
    pub path: &'a str,
    pub at: f64,
}

impl Writer {
    #[allow(clippy::too_many_arguments)]
    fn open(base: &Path, (w, h): (u32, u32), rate: FrameRate, tc: &str, total: i64, alpha: bool, style: &Style, sound: Option<&Sound>) -> Result<Writer> {
        let mut cmd = tool("ffmpeg");
        cmd.args(["-v", "error", "-n", "-f", "rawvideo", "-pix_fmt", "rgba64le", "-s", &format!("{w}x{h}"), "-r", &format!("{}/{}", rate.num, rate.den), "-i", "-"]);
        if let Some(s) = sound {
            if s.at >= 0.0 { cmd.args(["-ss", &format!("{:.6}", s.at)]) } else { cmd.args(["-itsoffset", &format!("{:.6}", -s.at)]) };
            cmd.args(["-i", s.path]);
        }
        let kinds: Vec<bool> = [(style.h264, false), (style.prores, true)].iter().filter(|k| k.0).map(|k| k.1).collect();
        let labels: String = (0..kinds.len()).map(|i| format!("[i{i}]")).collect();
        let mut graph = format!("[0:v]split={}{labels}", kinds.len());
        for (i, prores) in kinds.iter().enumerate() {
            let pix = match (prores, alpha) { (true, true) => "yuva444p10le", (true, false) => "yuv444p10le", _ => "yuv420p" };
            // The colour tags go on the pictures: newer ffmpegs ignore them as options of the output.
            graph += &format!(";[i{i}]scale=out_color_matrix=bt709:out_range=tv:flags=bicubic+accurate_rnd+full_chroma_int+full_chroma_inp,format={pix},setparams=colorspace=bt709:color_primaries=bt709:color_trc={}:range=tv[o{i}]", style.curve);
        }
        cmd.args(["-filter_complex", &graph]);
        let mut made = Vec::new();
        for (i, prores) in kinds.iter().enumerate() {
            let path = PathBuf::from(format!("{}.{}", base.display(), if *prores { "mov" } else { "mp4" }));
            cmd.args(["-map", &format!("[o{i}]")]);
            if sound.is_some() {
                cmd.args(["-map", "1:a:0"]).args(if *prores { &["-c:a", "pcm_s24le"][..] } else { &["-c:a", "aac", "-b:a", "256k"][..] });
            }
            if *prores {
                cmd.args(["-c:v", "prores_ks", "-profile:v", "4444", "-vendor", "apl0", "-alpha_bits", if alpha { "16" } else { "0" }]);
            } else {
                cmd.args(["-c:v", "libx264", "-preset", "veryfast", "-crf", "16", "-g", &nominal(rate).max(1).to_string(), "-movflags", "+faststart"]);
            }
            cmd.args(["-t", &format!("{:.6}", total as f64 / rate.as_f64()), "-timecode", tc]).arg(&path);
            made.push(path);
        }
        let child = cmd.stdin(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("ffmpeg could not be started ({e})"))?;
        Ok(Writer { child, made })
    }
    fn put(&mut self, rgba: &[u16]) -> Result<()> {
        let raw: Vec<u8> = rgba.iter().flat_map(|v| v.to_le_bytes()).collect();
        self.child.stdin.as_mut().ok_or("ffmpeg has no input")?.write_all(&raw).map_err(|e| format!("ffmpeg stopped: {e}"))
    }
    /// Closes the movies and counts their frames.
    fn finish(mut self, fed: Result<()>, total: i64) -> Result<Vec<PathBuf>> {
        drop(self.child.stdin.take());
        if fed.as_ref().is_err_and(|e| e == STOPPED) {
            let _ = self.child.kill();
        }
        let done = self.child.wait_with_output().map_err(|e| e.to_string())?;
        // What ffmpeg says about itself explains more than the pipe it closed.
        if !done.status.success() && fed.as_ref().map_or_else(|e| e.starts_with("ffmpeg stopped"), |_| true) {
            return Err(format!("ffmpeg failed: {}", String::from_utf8_lossy(&done.stderr).trim()));
        }
        fed?;
        for p in &self.made {
            let n = probe(&p.to_string_lossy())?.frames;
            if n != Some(total) {
                return Err(format!("{} has {} frames, not {total}", p.display(), n.map_or("an unknown number of".into(), |n| n.to_string())));
            }
        }
        Ok(self.made)
    }
}

/// The edit as it plays: layers, moves, dissolves, nests and blending modes, without effects.
pub fn stringout(edit: &Arc<Edit>, seq: usize, base: &Path, style: &Style, sound: Option<&Sound>, tick: Progress) -> Result<Vec<PathBuf>> {
    let s = &edit.sequences[seq];
    let (w, h, total) = (s.width / 2 * 2, s.height / 2 * 2, s.duration());
    let mut screen = Screen::new(edit.clone(), seq, None);
    screen.looks = style.looks.clone();
    let mut out = Writer::open(base, (w, h), s.rate, &s.tc(0), total, false, style, sound)?;
    let fed = (0..total).try_for_each(|f| {
        if f % 6 == 0 && !tick(f, total) {
            return Err(STOPPED.to_string());
        }
        let p = screen.full(f)?;
        if (p.width, p.height) != (w, h) {
            return Err(format!("an odd picture size, {}x{}, cannot be written", s.width, s.height));
        }
        out.put(&p.rgba)
    });
    out.finish(fed, total)
}

/// The part of a file one shot is written from.
#[derive(Clone, Debug, PartialEq)]
pub struct Range {
    pub first: i64,
    pub frames: i64,
    /// Frames before and after what the edit uses.
    pub head: i64,
    pub tail: i64,
}

/// `None`: nothing to write from, such as a colour, a nest or an offline file.
pub fn range(edit: &Edit, s: &Sequence, c: &Clip, handles: i64) -> Option<Range> {
    let m = &edit.media[c.media];
    let l = m.link.as_ref().filter(|_| m.is_file())?;
    if m.still {
        return Some(Range { first: 0, frames: c.len(), head: 0, tail: 0 });
    }
    let (a, b) = source_frames(edit, s, c);
    let end = l.probe.frames.unwrap_or(b + 1 + handles);
    if a < 0 || b >= end {
        return None;
    }
    // Handles stop at a picture that is missing from a sequence.
    let there = |n: i64| !l.sequence || crate::media::picture(&l.path, n).is_none_or(|p| Path::new(&p).exists());
    let head = (1..=a.min(handles)).take_while(|n| there(a - n)).count() as i64;
    let tail = (1..=(end - 1 - b).min(handles)).take_while(|n| there(b + n)).count() as i64;
    Some(Range { first: a - head, frames: b - a + 1 + head + tail, head, tail })
}

/// One shot from its own file: its size, its frame rate, its timecode, no speed change and no move.
pub fn shot(edit: &Edit, s: &Sequence, c: &Clip, r: &Range, base: &Path, style: &Style, tick: Progress) -> Result<Vec<PathBuf>> {
    let m = &edit.media[c.media];
    let l = m.link.as_ref().ok_or("offline")?;
    let (w, h) = ((l.probe.width / 2 * 2).max(2), (l.probe.height / 2 * 2).max(2));
    let rate = if m.still { s.rate } else { l.probe.rate.or(m.rate).unwrap_or(s.rate) };
    let tc = timecode(start_of(m).filter(|_| !m.still).map_or(0, |x| x.0) + r.first, rate, false);
    let look = style.looks.get(&l.path).map(|c| Develop::exact(&l.probe, w, h, c));
    let (filter, pix, bytes) = match &look {
        Some(d) => (d.filter.clone(), d.pix.clone(), d.bytes),
        None => (format!("scale={w}:{h}:flags=bicubic+accurate_rnd+full_chroma_int{},format=rgba64le", matrix(&l.probe)), "rgba64le".into(), (w * h * 8) as usize),
    };
    let mut frames = Frames::open(&l.path, l.sequence, rate, r.first, &filter, &pix, bytes)?;
    let mut out = Writer::open(base, (w, h), rate, &tc, r.frames, l.probe.alpha, style, None)?;
    let (mut raw, mut picture) = (Vec::new(), Vec::new());
    let fed = (0..r.frames).try_for_each(|f| {
        if f % 6 == 0 && !tick(f, r.frames) {
            return Err(STOPPED.to_string());
        }
        if f == 0 || !m.still {
            if !frames.next(&mut raw) {
                return Err(format!("{} ends at frame {}, {} are needed", l.path, r.first + f, r.first + r.frames));
            }
            picture = look.as_ref().map_or_else(|| raw.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect(), |d| d.rgba16(&raw));
        }
        out.put(&picture)
    });
    out.finish(fed, r.frames)
}
