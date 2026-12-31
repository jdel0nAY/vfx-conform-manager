//! One picture of the edit at one frame, as After Effects will build it: layers, dissolves, moves and
//! nests and the common blending modes, but no effects. For looking at, and in 16 bits for exports.
use crate::Result;
use crate::compare::value;
use crate::develop::{Develop, Looks};
use crate::media::{Frames, matrix, picture};
use crate::model::*;
use crate::refcheck::Bars;
use craft_timeline::{FrameRate, Tick};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub struct Picture<T> {
    pub width: u32,
    pub height: u32,
    /// Red, green, blue, alpha.
    pub rgba: Vec<T>,
}
pub type Image = Picture<u8>;

/// Eight bits to look at, sixteen to write out.
pub trait Depth: Copy + Into<f64> {
    const TOP: f64;
    const PIX: &'static str;
    fn of(v: f64) -> Self;
    fn read(raw: &[u8]) -> Vec<Self>;
    fn develop(d: &Develop, raw: &[u8]) -> Vec<Self>;
}
impl Depth for u8 {
    const TOP: f64 = 255.0;
    const PIX: &'static str = "rgba";
    fn of(v: f64) -> u8 {
        v.round() as u8
    }
    fn read(raw: &[u8]) -> Vec<u8> {
        raw.to_vec()
    }
    fn develop(d: &Develop, raw: &[u8]) -> Vec<u8> {
        d.rgba8(raw)
    }
}
impl Depth for u16 {
    const TOP: f64 = 65535.0;
    const PIX: &'static str = "rgba64le";
    fn of(v: f64) -> u16 {
        v.round() as u16
    }
    fn read(raw: &[u8]) -> Vec<u16> {
        raw.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect()
    }
    fn develop(d: &Develop, raw: &[u8]) -> Vec<u16> {
        d.rgba16(raw)
    }
}

impl<T: Depth> Picture<T> {
    /// One colour, given in eight bits.
    fn filled(width: u32, height: u32, c: [u8; 4]) -> Picture<T> {
        Picture { width, height, rgba: c.map(|v| T::of(f64::from(v) / 255.0 * T::TOP)).repeat((width * height) as usize) }
    }
}

/// Stands in for a file that is not there.
pub const OFFLINE: [u8; 4] = [62, 48, 74, 255];

#[derive(Clone, Debug)]
pub struct Movie {
    pub path: String,
    pub probe: Probe,
    pub bars: Bars,
    /// Movie frame that shows sequence frame 0.
    pub offset: i64,
}

struct Reader {
    key: String,
    frames: Frames,
    at: i64,
    buf: Vec<u8>,
    /// The picture it was last needed for.
    used: u64,
}

/// Keeps a few files open, so playing and stepping forward do not search again.
pub struct Screen {
    edit: Arc<Edit>,
    /// The same edit with its original footage.
    pub before: Arc<Edit>,
    pub seq: usize,
    pub movie: Option<Movie>,
    /// How each file is shown.
    pub looks: Arc<Looks>,
    readers: Vec<Reader>,
    pictures: u64,
    /// Files that are there and could not be read, tried once.
    failed: std::collections::BTreeSet<String>,
}

impl Screen {
    pub fn new(edit: Arc<Edit>, seq: usize, movie: Option<Movie>) -> Screen {
        Screen { before: edit.clone(), edit, seq, movie, looks: Arc::default(), readers: Vec::new(), pictures: 0, failed: Default::default() }
    }
    /// The edit at sequence frame `f`, at most `width` pixels wide.
    pub fn edit(&mut self, f: i64, width: u32) -> Result<Image> {
        self.flat(self.edit.clone(), f, width)
    }
    /// The same frame with the original footage.
    pub fn original(&mut self, f: i64, width: u32) -> Result<Image> {
        self.flat(self.before.clone(), f, width)
    }
    /// The edit at full size and 16 bits, for writing out.
    pub fn full(&mut self, f: i64) -> Result<Picture<u16>> {
        let picture = self.flat(self.edit.clone(), f, u32::MAX);
        // Better no movie than one with a layer silently gone.
        match self.failed.first() {
            Some(file) => Err(format!("cannot read the picture in {file}")),
            None => picture,
        }
    }
    fn flat<T: Depth>(&mut self, edit: Arc<Edit>, f: i64, width: u32) -> Result<Picture<T>> {
        self.pictures += 1;
        let s = edit.sequences.get(self.seq).ok_or("no such sequence")?;
        let mut image: Picture<T> = self.compose(&edit, self.seq, f, (width as f64 / s.width as f64).min(1.0), 0);
        // What no layer covers is black.
        for p in image.rgba.chunks_exact_mut(4) {
            let a = p[3].into() / T::TOP;
            if a < 1.0 {
                (0..3).for_each(|i| p[i] = T::of(p[i].into() * a));
                p[3] = T::of(T::TOP);
            }
        }
        Ok(image)
    }
    /// The reference movie at sequence frame `f`, without its bars, at the size [`Screen::edit`] gives.
    pub fn reference(&mut self, f: i64, width: u32) -> Option<Image> {
        let m = self.movie.clone()?;
        let s = &self.edit.sequences[self.seq];
        let (w, h) = size(s.width, s.height, (width as f64 / s.width as f64).min(1.0));
        // Another frame rate still lines up in time.
        let rate = m.probe.rate.unwrap_or(s.rate);
        let at = m.offset + if rate == s.rate { f } else { rate.frame_at(s.rate.tick_of(f)) };
        if at < 0 || m.probe.frames.is_some_and(|n| at >= n) {
            return Some(Image::filled(w, h, [0, 0, 0, 255]));
        }
        let crop = if m.bars == Bars::default() { String::new() } else { format!("crop=iw:ih-{}:0:{},", m.bars.top + m.bars.bottom, m.bars.top) };
        if let Some(chain) = self.looks.get(&m.path) {
            let inside = Probe { height: m.probe.height.saturating_sub(m.bars.top + m.bars.bottom), ..m.probe.clone() };
            let d = Develop::new(&inside, w, h, chain, &crop);
            let part = self.read(&m.path, false, rate, at, &d.filter, d.width, d.height, Some(&d))?;
            let mut out = Image::filled(w, h, [0, 0, 0, 255]);
            let (x, y) = ((w - part.width) / 2, (h - part.height) / 2);
            for (row, line) in part.rgba.chunks_exact(part.width as usize * 4).enumerate() {
                let to = (((y as usize + row) * w as usize) + x as usize) * 4;
                out.rgba[to..to + line.len()].copy_from_slice(line);
            }
            return Some(out);
        }
        let filter = format!("{crop}scale={w}:{h}:force_original_aspect_ratio=decrease{},pad={w}:{h}:-1:-1:black,format=rgba", matrix(&m.probe));
        self.read(&m.path, false, rate, at, &filter, w, h, None)
    }
    /// The first picture of one clip, `height` pixels high.
    pub fn thumb(&mut self, track: usize, clip: usize, height: u32) -> Option<Image> {
        let edit = self.edit.clone();
        let s = edit.sequences.get(self.seq)?;
        let c = s.tracks.get(track)?.clips.get(clip)?;
        let (w, h) = natural(&edit, s, c);
        self.source(&edit, s, c, c.cut.clamp(c.rec_in, c.rec_out - 1), (height as f64 / h.max(1) as f64).min(1.0).max(8.0 / w.max(1) as f64), 0)
    }

    fn compose<T: Depth>(&mut self, edit: &Edit, seq: usize, f: i64, k: f64, depth: usize) -> Picture<T> {
        let s = &edit.sequences[seq];
        let (w, h) = size(s.width, s.height, k);
        let mut out = Picture::filled(w, h, [0; 4]);
        let mut stack = Vec::new();
        for c in s.tracks.iter().filter(|t| t.enabled).flat_map(|t| &t.clips).rev().filter(|c| c.enabled && c.rec_in <= f && f < c.rec_out) {
            let place = Place::of(edit, s, c, f);
            let solid = place.opacity >= 1.0 && c.motion.blend.is_none() && place.fills(s) && edit.media[c.media].link.as_ref().is_none_or(|l| !l.probe.alpha) && !matches!(edit.media[c.media].kind, MediaKind::Nested(_));
            stack.push((c, place));
            if solid {
                break;
            }
        }
        for (c, place) in stack.into_iter().rev() {
            if place.opacity > 0.0
                && let Some(top) = self.source(edit, s, c, f, k, depth)
            {
                place.draw(&mut out, &top, k, c.motion.blend.as_deref());
            }
        }
        out
    }

    /// What a clip shows at `f`, before its own move, `k` times its natural size.
    fn source<T: Depth>(&mut self, edit: &Edit, s: &Sequence, c: &Clip, f: i64, k: f64, depth: usize) -> Option<Picture<T>> {
        let m = &edit.media[c.media];
        let (nw, nh) = natural(edit, s, c);
        // Written out, a picture is read at the size it is shown at its largest.
        let k = if T::TOP > 255.0 { (k * largest(s, c, (nw, nh))).min(1.0) } else { k.min(1920.0 / nw.max(1) as f64) };
        let (w, h) = size(nw, nh, k);
        match &m.kind {
            MediaKind::Black => return Some(Picture::filled(w, h, [0, 0, 0, 255])),
            MediaKind::Color(v) => return Some(Picture { width: w, height: h, rgba: [v[0], v[1], v[2], 1.0].map(|x| T::of(f64::from(x.clamp(0.0, 1.0)) * T::TOP)).repeat((w * h) as usize) }),
            MediaKind::Nested(n) => {
                let rate = edit.sequences.get(*n)?.rate;
                let at = rate.frame_at(c.source_at(f, s.rate).unwrap_or(Tick::ZERO));
                return (depth < 12).then(|| self.compose(edit, *n, at, k, depth + 1));
            }
            _ => {}
        }
        let Some(l) = &m.link else { return Some(Picture::filled(w, h, OFFLINE)) };
        let rate = l.probe.rate.or(m.rate).unwrap_or(s.rate);
        let at = if m.still { 0 } else { rate.frame_at(c.source_at(f, s.rate).unwrap_or(Tick::ZERO)).max(0) };
        if let Some(chain) = self.looks.get(&l.path) {
            let d = Develop::exact(&l.probe, w, h, chain);
            return self.read(&l.path, l.sequence, rate, at, &d.filter, w, h, Some(&d)).or(Some(Picture::filled(w, h, OFFLINE)));
        }
        self.read(&l.path, l.sequence, rate, at, &format!("scale={w}:{h}{},format={}", matrix(&l.probe), T::PIX), w, h, None).or(Some(Picture::filled(w, h, OFFLINE)))
    }

    #[allow(clippy::too_many_arguments)]
    fn read<T: Depth>(&mut self, path: &str, sequence: bool, rate: FrameRate, want: i64, filter: &str, w: u32, h: u32, develop: Option<&Develop>) -> Option<Picture<T>> {
        const AHEAD: i64 = 24;
        const OPEN: usize = 6;
        let key = format!("{path}|{filter}");
        let found = self.readers.iter().enumerate().filter(|(_, r)| r.key == key && r.at <= want && want - r.at <= AHEAD).max_by_key(|(_, r)| r.at).map(|(i, _)| i);
        // The picture asked for, by its own name when it has one.
        let file = if sequence { picture(path, want).unwrap_or_else(|| path.into()) } else { path.into() };
        let mut r = match found {
            Some(i) => self.readers.remove(i),
            None => {
                if self.failed.contains(&file) {
                    return None;
                }
                let mut frames = Frames::open(path, sequence, rate, want, filter, develop.map_or(T::PIX, |d| &d.pix), develop.map_or((w * h * 4) as usize * std::mem::size_of::<T>(), |d| d.bytes)).ok()?;
                let mut buf = Vec::new();
                if !frames.next(&mut buf) {
                    // Past the end of a movie there is nothing to read; a picture that is there should come.
                    if frames.unread.is_some() || crate::media::is_image(&file) && std::path::Path::new(&file).exists() {
                        self.failed.insert(file);
                    }
                    return None;
                }
                Reader { key, frames, at: want, buf, used: 0 }
            }
        };
        let mut next = Vec::new();
        while r.at < want {
            // Past the end of the file the last picture stays.
            if r.frames.next(&mut next) {
                std::mem::swap(&mut r.buf, &mut next);
            }
            r.at += 1;
        }
        self.failed.extend(r.frames.unread.clone());
        let image = Picture { width: w, height: h, rgba: develop.map_or_else(|| T::read(&r.buf), |d| T::develop(d, &r.buf)) };
        r.used = self.pictures;
        self.readers.insert(0, r);
        // Every layer of the picture before keeps its file open, however many there are.
        let now = self.pictures;
        let mut kept = 0;
        self.readers.retain(|r| {
            kept += 1;
            kept <= OPEN || r.used + 1 >= now
        });
        Some(image)
    }
}

/// The largest a clip is shown, against its own size.
fn largest(s: &Sequence, c: &Clip, (w, h): (u32, u32)) -> f64 {
    let fit = if c.fit { (s.width as f64 / w as f64).min(s.height as f64 / h as f64) } else { 1.0 };
    c.motion.scale.as_ref().map_or(1.0, |a| a.keys.iter().map(|k| k.1).chain([a.value]).map(|v| v[0].abs().max(v[1].abs()) / 100.0).fold(0.0, f64::max)) * fit
}

/// What a blending mode makes of a layer `t` over what is under it `u`, both 0 to 1.
fn blended(mode: &str, t: f64, u: f64) -> f64 {
    match mode {
        "multiply" => t * u,
        "screen" => t + u - t * u,
        "add" => (t + u).min(1.0),
        "subtract" => (u - t).max(0.0),
        "darken" => t.min(u),
        "lighten" => t.max(u),
        "difference" => (t - u).abs(),
        "hardlight" => if t < 0.5 { 2.0 * t * u } else { 1.0 - 2.0 * (1.0 - t) * (1.0 - u) },
        "overlay" => if u < 0.5 { 2.0 * t * u } else { 1.0 - 2.0 * (1.0 - t) * (1.0 - u) },
        "softlight" => if t < 0.5 { u - (1.0 - 2.0 * t) * u * (1.0 - u) } else {
            let d = if u < 0.25 { ((16.0 * u - 12.0) * u + 4.0) * u } else { u.sqrt() };
            u + (2.0 * t - 1.0) * (d - u)
        },
        _ => t,
    }
}

fn size(w: u32, h: u32, k: f64) -> (u32, u32) {
    let even = |v: u32| ((v as f64 * k / 2.0).round() as u32 * 2).max(2);
    (even(w), even(h))
}

/// Pixel size of what a clip shows, as After Effects sees the layer.
fn natural(edit: &Edit, s: &Sequence, c: &Clip) -> (u32, u32) {
    let m = &edit.media[c.media];
    match &m.kind {
        MediaKind::Nested(n) => edit.sequences.get(*n).map(|q| (q.width, q.height)),
        MediaKind::Black | MediaKind::Color(_) => None,
        _ => m.link.as_ref().map(|l| (l.probe.width, l.probe.height)).filter(|x| x.0 > 0).or(m.size),
    }
    .unwrap_or((s.width, s.height))
}

/// The After Effects transform of one layer at one frame, in sequence pixels.
struct Place {
    natural: (f64, f64),
    anchor: [f64; 2],
    position: [f64; 2],
    scale: [f64; 2],
    rotation: f64,
    opacity: f64,
}

impl Place {
    fn of(edit: &Edit, s: &Sequence, c: &Clip, f: i64) -> Place {
        let (w, h) = natural(edit, s, c);
        let (w, h) = (w as f64, h as f64);
        let at = |a: &Option<Anim>, d: [f64; 2]| a.as_ref().map_or(d, |a| value(a, c, f, s.rate));
        let fit = if c.fit { (s.width as f64 / w).min(s.height as f64 / h) } else { 1.0 };
        let opacity = if c.fade_in > 0 && f < c.rec_in + c.fade_in {
            (f - c.rec_in) as f64 / c.fade_in as f64
        } else if c.fade_out > 0 && f >= c.rec_out - c.fade_out {
            (c.rec_out - f) as f64 / c.fade_out as f64
        } else if c.fade_in > 0 || c.fade_out > 0 {
            1.0
        } else {
            at(&c.motion.opacity, [100.0; 2])[0] / 100.0
        };
        Place {
            natural: (w, h),
            anchor: at(&c.motion.anchor, [w / 2.0, h / 2.0]),
            position: at(&c.motion.position, [s.width as f64 / 2.0, s.height as f64 / 2.0]),
            scale: at(&c.motion.scale, [100.0; 2]).map(|v| v * fit / 100.0),
            rotation: at(&c.motion.rotation, [0.0; 2])[0].to_radians(),
            opacity: opacity.clamp(0.0, 1.0),
        }
    }
    /// Whether the layer hides everything under it.
    fn fills(&self, s: &Sequence) -> bool {
        let edge = |i: usize, n: f64| (self.position[i] - self.anchor[i] * self.scale[i], self.position[i] + (n - self.anchor[i]) * self.scale[i]);
        let (x, y) = (edge(0, self.natural.0), edge(1, self.natural.1));
        self.rotation == 0.0 && x.0 <= 0.01 && y.0 <= 0.01 && x.1 >= s.width as f64 - 0.01 && y.1 >= s.height as f64 - 0.01
    }
    /// Lay `top` over `out`, where `out` is the sequence at `k` times its size.
    fn draw<T: Depth>(&self, out: &mut Picture<T>, top: &Picture<T>, k: f64, blend: Option<&str>) {
        if self.scale.contains(&0.0) {
            return;
        }
        let (sin, cos) = self.rotation.sin_cos();
        let (tw, th) = (top.width as f64, top.height as f64);
        let (kx, ky) = (tw / self.natural.0, th / self.natural.1);
        let pixel = |x: i64, y: i64| {
            let i = ((y.clamp(0, top.height as i64 - 1) * top.width as i64 + x.clamp(0, top.width as i64 - 1)) * 4) as usize;
            [top.rgba[i].into(), top.rgba[i + 1].into(), top.rgba[i + 2].into(), top.rgba[i + 3].into()]
        };
        for y in 0..out.height {
            for x in 0..out.width {
                let (dx, dy) = ((x as f64 + 0.5) / k - self.position[0], (y as f64 + 0.5) / k - self.position[1]);
                let u = ((cos * dx + sin * dy) / self.scale[0] + self.anchor[0]) * kx;
                let v = ((cos * dy - sin * dx) / self.scale[1] + self.anchor[1]) * ky;
                if u < 0.0 || v < 0.0 || u >= tw || v >= th {
                    continue;
                }
                let (u, v) = (u - 0.5, v - 0.5);
                let (x0, y0) = (u.floor(), v.floor());
                let (a, b) = (u - x0, v - y0);
                let (x0, y0) = (x0 as i64, y0 as i64);
                let p = if a < 0.002 && b < 0.002 {
                    pixel(x0, y0)
                } else {
                    let (p, q, r, t) = (pixel(x0, y0), pixel(x0 + 1, y0), pixel(x0, y0 + 1), pixel(x0 + 1, y0 + 1));
                    std::array::from_fn(|i| (p[i] * (1.0 - a) + q[i] * a) * (1.0 - b) + (r[i] * (1.0 - a) + t[i] * a) * b)
                };
                let i = ((y * out.width + x) * 4) as usize;
                let under = &mut out.rgba[i..i + 4];
                let ta = p[3] / T::TOP * self.opacity;
                let over = under[3].into() / T::TOP;
                let ua = over * (1.0 - ta);
                let all = ta + ua;
                if all > 0.0 {
                    for i in 0..3 {
                        let u: f64 = under[i].into();
                        // Where nothing lies under the layer there is nothing to blend with.
                        let t = blend.map_or(p[i], |b| p[i] * (1.0 - over) + blended(b, p[i] / T::TOP, u / T::TOP) * T::TOP * over);
                        under[i] = T::of((t * ta + u * ua) / all);
                    }
                    under[3] = T::of(all * T::TOP);
                }
            }
        }
    }
}
