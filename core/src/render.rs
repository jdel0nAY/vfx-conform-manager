//! The reference movies: one clean, one with the data in bars added above and below the picture.
use crate::Result;
use crate::develop::{Develop, Looks};
use crate::media::{Frames, tool};
use crate::model::*;
use crate::write::{file_label, source_frames, source_tc};
use craft_timeline::{FrameRate, Tick};
use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::process::Stdio;

/// Height of the bars for a picture: about 7% above and 11% below, always even.
pub fn bars(width: u32, height: u32) -> crate::refcheck::Bars {
    // Text is sized on the narrow side, so a vertical film keeps readable data.
    let unit = height.min(width) as f64 / 1080.0;
    let even = |v: f64| ((v / 2.0).round() as u32 * 2).max(2);
    crate::refcheck::Bars { top: even(76.0 * unit), bottom: even(124.0 * unit) }
}

/// Where the picture comes from.
pub enum Picture<'a> {
    /// The editor's own movie; `offset` is the movie frame that shows sequence frame 0.
    Movie { path: &'a str, offset: i64 },
    /// Built from the linked footage. Repositions and effects are not rendered.
    Footage,
}

pub struct Outputs<'a> {
    pub clean: &'a Path,
    pub burnin: &'a Path,
    /// Shown at the top left, e.g. `Teaser v003`.
    pub title: &'a str,
    /// How each file is shown, and ffmpeg's name for the curve that gives.
    pub looks: &'a Looks,
    pub curve: &'a str,
}

pub fn reference(edit: &Edit, s: &Sequence, picture: &Picture, out: &Outputs, tick: crate::job::Progress) -> Result<()> {
    for p in [out.clean, out.burnin] {
        if p.exists() {
            return Err(format!("{} already exists; nothing is overwritten", p.display()));
        }
    }
    let (w, h) = (s.width / 2 * 2, s.height / 2 * 2);
    let total = s.duration();
    let b = bars(w, h);
    let work = std::env::temp_dir().join(format!("vcm-{}-{}", std::process::id(), out.burnin.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default().replace(|c: char| !c.is_ascii_alphanumeric(), "_")));
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    std::fs::write(work.join("data.ass"), subtitles(edit, s, out.title, w, h)).map_err(|e| e.to_string())?;
    let mut cmd = tool("ffmpeg");
    // The subtitle filter reads a bare name from its own folder, so no Windows path needs escaping.
    cmd.current_dir(&work).args(["-v", "error", "-n", "-f", "rawvideo", "-pix_fmt", "yuv420p"]);
    cmd.args(["-s", &format!("{w}x{h}"), "-r", &format!("{}/{}", s.rate.num, s.rate.den), "-i", "-"]);
    let mut sound = false;
    if let Picture::Movie { path, offset } = picture
        && crate::media::probe(path)?.audio
    {
        let at = *offset as f64 / s.rate.as_f64();
        if at >= 0.0 { cmd.args(["-ss", &format!("{at:.6}")]) } else { cmd.args(["-itsoffset", &format!("{:.6}", -at)]) };
        cmd.arg("-i").arg(std::path::absolute(path).map_err(|e| e.to_string())?);
        sound = true;
    }
    // The colour tags go on the pictures: newer ffmpegs ignore them as options of the output.
    cmd.args(["-filter_complex", &format!("[0:v]setparams=colorspace=bt709:color_primaries=bt709:color_trc={}:range=tv,split[a][t];[t]pad={w}:{}:0:{}:black,ass=data.ass[b]", out.curve, h + b.top + b.bottom, b.top)]);
    let absolute = |p: &Path| std::path::absolute(p).map_err(|e| e.to_string());
    for (label, path) in [("[a]", absolute(out.clean)?), ("[b]", absolute(out.burnin)?)] {
        cmd.args(["-map", label]);
        if sound {
            cmd.args(["-map", "1:a:0", "-c:a", "aac", "-b:a", "256k"]);
        }
        cmd.args(["-c:v", "libx264", "-preset", "veryfast", "-crf", "16", "-pix_fmt", "yuv420p", "-g", &nominal(s.rate).max(1).to_string()]);
        cmd.args(["-t", &format!("{:.6}", total as f64 / s.rate.as_f64()), "-timecode", &s.tc(0), "-movflags", "+faststart"]).arg(path);
    }
    let mut child = cmd.stdin(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("ffmpeg could not be started ({e})"))?;
    let mut sink = child.stdin.take().ok_or("ffmpeg has no input")?;
    let fed = match picture {
        Picture::Movie { path, offset } => feed_movie(path, *offset, s, w, h, total, out.looks, &mut sink, tick),
        Picture::Footage => feed_footage(edit, s, w, h, total, out.looks, &mut sink, tick),
    };
    drop(sink);
    if fed.as_ref().is_err_and(|e| e == crate::job::STOPPED) {
        let _ = child.kill();
    }
    let done = child.wait_with_output().map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(&work);
    if fed.as_ref().is_err_and(|e| e == crate::job::STOPPED) {
        return fed;
    }
    if !done.status.success() {
        return Err(format!("ffmpeg failed: {}", String::from_utf8_lossy(&done.stderr).trim()));
    }
    fed
}

fn fit_filter(w: u32, h: u32, still: bool, probe: &Probe) -> String {
    format!("{}scale={w}:{h}:force_original_aspect_ratio=decrease:force_divisible_by=2:out_color_matrix=bt709:out_range=tv{},pad={w}:{h}:-1:-1:black,setsar=1,format=yuv420p", if still { "select=eq(n\\,0)," } else { "" }, crate::media::matrix(probe))
}

fn frame_size(w: u32, h: u32) -> usize {
    (w * h * 3 / 2) as usize
}

fn black(w: u32, h: u32) -> Vec<u8> {
    let luma = (w * h) as usize;
    let mut v = vec![128; frame_size(w, h)];
    v[..luma].fill(16);
    v
}

/// The frames of one file as yuv420p at the size of the picture, through its look if it has one.
struct Shown {
    frames: Frames,
    look: Option<Develop>,
    raw: Vec<u8>,
    size: (u32, u32),
}

impl Shown {
    #[allow(clippy::too_many_arguments)]
    fn open(path: &str, sequence: bool, rate: FrameRate, first: i64, (w, h): (u32, u32), still: bool, probe: &Probe, looks: &Looks) -> Result<Shown> {
        let look = looks.get(path).map(|c| Develop::new(probe, w, h, c, ""));
        let frames = match &look {
            Some(d) => Frames::open(path, sequence, rate, first, &d.filter, &d.pix, d.bytes)?,
            None => Frames::open(path, sequence, rate, first, &fit_filter(w, h, still, probe), "yuv420p", frame_size(w, h))?,
        };
        Ok(Shown { frames, look, raw: Vec::new(), size: (w, h) })
    }
    fn next(&mut self, buf: &mut Vec<u8>) -> bool {
        let Some(d) = &self.look else { return self.frames.next(buf) };
        let more = self.frames.next(&mut self.raw);
        if more {
            *buf = d.yuv420(&self.raw, self.size.0, self.size.1);
        }
        more
    }
}

#[allow(clippy::too_many_arguments)]
fn feed_movie(path: &str, offset: i64, s: &Sequence, w: u32, h: u32, total: i64, looks: &Looks, sink: &mut impl Write, tick: crate::job::Progress) -> Result<()> {
    let probe = crate::media::probe(path)?;
    let rate = probe.rate.unwrap_or(s.rate);
    let mut r = Shown::open(path, false, rate, offset.max(0), (w, h), false, &probe, looks)?;
    let empty = black(w, h);
    let mut buf = empty.clone();
    let mut more = true;
    for f in 0..total {
        if f % 12 == 0 && !tick(f, total) {
            return Err(crate::job::STOPPED.into());
        }
        if f + offset >= 0 && more {
            more = r.next(&mut buf);
        }
        sink.write_all(if f + offset >= 0 && more { &buf } else { &empty }).map_err(|e| format!("ffmpeg stopped: {e}"))?;
    }
    Ok(())
}

/// The frames of one clip, asked for in order. Every sequence frame is mapped to a source frame by
/// number, so speed changes need no filter and cannot drift.
struct Player {
    frames: Option<Shown>,
    /// Source frame now in `buf`.
    at: i64,
    buf: Vec<u8>,
    /// Backwards clips are read forwards once and kept, small enough to stay in memory.
    kept: Vec<Vec<u8>>,
    first: i64,
}

impl Player {
    fn open(edit: &Edit, s: &Sequence, c: &Clip, w: u32, h: u32, looks: &Looks) -> Result<Player> {
        let mut p = Player { frames: None, at: -1, buf: black(w, h), kept: Vec::new(), first: 0 };
        let m = &edit.media[c.media];
        if let MediaKind::Color(rgb) = &m.kind {
            let [r, g, b] = [rgb[0] as f64, rgb[1] as f64, rgb[2] as f64];
            let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            let luma = (w * h) as usize;
            let q = luma / 4;
            p.buf[..luma].fill((16.0 + 219.0 * y).round() as u8);
            p.buf[luma..luma + q].fill((128.0 + 224.0 * (b - y) / 1.8556).round() as u8);
            p.buf[luma + q..].fill((128.0 + 224.0 * (r - y) / 1.5748).round() as u8);
            return Ok(p);
        }
        let Some(l) = &m.link else { return Ok(p) };
        let rate = l.probe.rate.unwrap_or(s.rate);
        let (first, last) = source_frames(edit, s, c);
        let mut r = Shown::open(&l.path, l.sequence, rate, first.max(0), (w, h), m.still, &l.probe, looks)?;
        p.first = first.max(0);
        p.at = p.first - 1;
        if c.reverse {
            const LIMIT: i64 = 2 << 30;
            if (last - first + 1) * frame_size(w, h) as i64 > LIMIT {
                return Err(format!("{}: a backwards shot this long does not fit in memory; give the editor's reference movie instead", c.name));
            }
            let mut buf = Vec::new();
            while (p.kept.len() as i64) <= last - p.first && r.next(&mut buf) {
                p.kept.push(buf.clone());
            }
            if let Some(file) = &r.frames.unread {
                return Err(format!("cannot read the picture in {file}"));
            }
        } else {
            p.frames = Some(r);
        }
        Ok(p)
    }
    fn show(&mut self, want: i64) -> Result<&[u8]> {
        if !self.kept.is_empty() {
            let i = (want - self.first).clamp(0, self.kept.len() as i64 - 1) as usize;
            return Ok(&self.kept[i]);
        }
        let mut next = Vec::new();
        while self.at < want {
            // Past the end of the file the last picture stays.
            if !self.frames.as_mut().is_some_and(|r| r.next(&mut next)) {
                if let Some(file) = self.frames.as_ref().and_then(|r| r.frames.unread.as_ref()) {
                    return Err(format!("cannot read the picture in {file}"));
                }
                self.frames = None;
                break;
            }
            std::mem::swap(&mut self.buf, &mut next);
            self.at += 1;
        }
        Ok(&self.buf)
    }
}

#[allow(clippy::too_many_arguments)]
fn feed_footage(edit: &Edit, s: &Sequence, w: u32, h: u32, total: i64, looks: &Looks, sink: &mut impl Write, tick: crate::job::Progress) -> Result<()> {
    let clips: Vec<&Clip> = s.tracks.iter().filter(|t| t.enabled).flat_map(|t| &t.clips).filter(|c| c.enabled).collect();
    let mut open: HashMap<usize, Player> = HashMap::new();
    let empty = black(w, h);
    for f in 0..total {
        if f % 12 == 0 && !tick(f, total) {
            return Err(crate::job::STOPPED.into());
        }
        open.retain(|i, _| clips[*i].rec_out > f);
        // Topmost clip, plus whatever a dissolve still lets through.
        let mut stack = Vec::new();
        for (i, c) in clips.iter().enumerate().rev().filter(|(_, c)| c.rec_in <= f && f < c.rec_out) {
            let mix = if f < c.rec_in + c.fade_in {
                (f - c.rec_in) as f64 / c.fade_in as f64
            } else if f >= c.rec_out - c.fade_out {
                (c.rec_out - f) as f64 / c.fade_out as f64
            } else {
                1.0
            };
            stack.push((i, mix));
            if mix >= 1.0 {
                break;
            }
        }
        let mut image = empty.clone();
        for (i, mix) in stack.into_iter().rev() {
            if let std::collections::hash_map::Entry::Vacant(e) = open.entry(i) {
                e.insert(Player::open(edit, s, clips[i], w, h, looks)?);
            }
            let c = clips[i];
            let m = &edit.media[c.media];
            let rate = m.link.as_ref().and_then(|l| l.probe.rate).or(m.rate).unwrap_or(s.rate);
            let want = if m.still { 0 } else { rate.frame_at(c.source_at(f, s.rate).unwrap_or(Tick::ZERO)) };
            let Some(player) = open.get_mut(&i) else { continue };
            let top = player.show(want)?;
            if mix >= 1.0 {
                image.copy_from_slice(top);
            } else {
                let k = (mix * 256.0).round() as u32;
                image.iter_mut().zip(top).for_each(|(a, b)| *a = ((*a as u32 * (256 - k) + *b as u32 * k + 128) >> 8) as u8);
            }
        }
        sink.write_all(&image).map_err(|e| format!("ffmpeg stopped: {e}"))?;
    }
    Ok(())
}

/// `H:MM:SS.mmm` of real time.
pub fn clock(frame: i64, rate: FrameRate) -> String {
    let ms = (frame as i128 * rate.den as i128 * 1000 + rate.num as i128 / 2) / rate.num as i128;
    format!("{:02}:{:02}:{:02}.{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

/// The burn-in template, one set of lines a frame.
///
/// Top: title and version, record timecode, real time and frame. Bottom: shot and file with the
/// running source timecode and frame, then the shot's in, out and length.
fn subtitles(edit: &Edit, s: &Sequence, title: &str, w: u32, h: u32) -> String {
    let b = bars(w, h);
    let unit = w.min(h) as f64 / 1080.0;
    let narrow = w < h;
    let (big, small) = (40.0 * unit, 27.0 * unit);
    let full = h + b.top + b.bottom;
    let mut out = format!(
        "[Script Info]\nScriptType: v4.00+\nPlayResX: {w}\nPlayResY: {full}\nWrapStyle: 2\n\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\nStyle: D,{},{small:.0},&H00FFFFFF,&H00FFFFFF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,0,0,5,0,0,0,1\n\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n",
        if cfg!(windows) { "Consolas" } else { "DejaVu Sans Mono" }
    );
    // Event times are hundredths of a second; the middle of the frame before is always clear of rounding.
    let at = |f: i64| {
        let cs = (((f as f64 - 0.5) / s.rate.as_f64()) * 100.0).round().max(0.0) as i64;
        format!("{}:{:02}:{:02}.{:02}", cs / 360_000, cs / 6000 % 60, cs / 100 % 60, cs % 100)
    };
    let margin = 24.0 * unit;
    let (left, middle, right) = (margin, w as f64 / 2.0, w as f64 - margin);
    let top = b.top as f64 / 2.0;
    let row = |n: f64| (h + b.top) as f64 + b.bottom as f64 * n;
    let clean = |t: &str| t.replace(['{', '}', '\n', '\r'], " ").replace('\\', "/");
    let shorten = |t: &str, max: usize| {
        let n = t.chars().count();
        if n <= max { t.to_string() } else { format!("{}...{}", t.chars().take(max / 2).collect::<String>(), t.chars().skip(n - (max - max / 2 - 3).max(1)).collect::<String>()) }
    };
    // How many small characters fit in a share of the width (this font is 0.6 em wide).
    let room = |share: f64| ((w as f64 * share) / (small * 0.6)).max(8.0) as usize;
    let grey = "\\c&HB0B0B0&";
    let yellow = "\\c&H1FCEFF&";
    for f in 0..s.duration() {
        let mut line = |x: f64, y: f64, align: u8, size: f64, colour: &str, text: String| {
            out.push_str(&format!("Dialogue: 0,{},{},D,,0,0,0,,{{\\an{align}\\pos({x:.0},{y:.0})\\fs{size:.0}{colour}}}{}\n", at(f), at(f + 1), clean(&text)));
        };
        let real = clock(f, s.rate);
        if narrow {
            line(left, top - b.top as f64 * 0.22, 4, small, grey, shorten(title, room(0.55)));
            line(right, top - b.top as f64 * 0.22, 6, small, "", format!("FRAME {f:06}"));
            line(left, top + b.top as f64 * 0.22, 4, small, "", format!("REC {}", s.tc(f)));
            line(right, top + b.top as f64 * 0.22, 6, small, grey, real);
        } else {
            line(left, top, 4, small, grey, shorten(title, room(0.33)));
            line(middle, top, 5, big, "", format!("REC {}", s.tc(f)));
            line(right, top, 6, small, "", format!("{real}   FRAME {f:06}"));
        }
        // The shot on top; its fade counts as the new shot from the editor's cut on.
        let clip = s.tracks.iter().rev().flat_map(|t| t.clips.iter().rev()).find(|c| c.cut <= f && f < c.rec_out).or_else(|| s.clips().map(|x| x.1).find(|c| c.rec_in <= f && f < c.rec_out));
        let Some(c) = clip else {
            line(left, row(0.3), 4, small, grey, "NO PICTURE IN THE EDIT".into());
            continue;
        };
        let m = &edit.media[c.media];
        let rate = m.link.as_ref().and_then(|l| l.probe.rate).or(m.rate).unwrap_or(s.rate);
        let source = rate.frame_at(c.source_at(f, s.rate).unwrap_or(Tick::ZERO));
        let tc = |f: i64| timecode(source_tc(edit, s, c, f), s.rate, s.drop);
        let mut extra = Vec::new();
        if c.ramp {
            extra.push("RAMP".to_string());
        } else if c.hold && !m.still {
            extra.push("FREEZE".into());
        } else if c.is_retimed() && !m.still {
            extra.push(format!("{}{:.0}%", if c.reverse { "-" } else { "" }, c.speed * 100.0));
        }
        if !c.effects.is_empty() {
            extra.push("FX".into());
        }
        if m.link.is_none() && m.is_file() {
            extra.push("OFFLINE".into());
        }
        let shot = c.shot.clone().unwrap_or_else(|| c.name.clone());
        let place = f - c.rec_in + 1;
        line(left, row(0.29), 4, if narrow { big * 0.85 } else { big }, yellow, shorten(&shot, 16));
        if narrow {
            line(right, row(0.29), 6, small, "", format!("SRC {} f{source:06}", tc(f)));
            line(left, row(0.72), 4, small * 0.82, grey, shorten(&file_label(edit, c), 26));
            line(right, row(0.72), 6, small * 0.82, grey, format!("{} {}-{} {place}/{}", extra.join(" "), tc(c.rec_in), tc(c.rec_out - 1), c.len()));
        } else {
            line(middle, row(0.29), 5, small, "", shorten(&file_label(edit, c), room(0.42)));
            line(right, row(0.29), 6, small, "", format!("SRC {}   f {source:06}", tc(f)));
            line(left, row(0.74), 4, small, grey, format!("SHOT FRAME {place:04} / {:04}   {}", c.len(), extra.join("  ")));
            line(right, row(0.74), 6, small, grey, format!("IN {}   OUT {}", tc(c.rec_in), tc(c.rec_out - 1)));
        }
    }
    out
}
