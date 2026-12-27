//! From a file's raw pixels to the picture a view shows, at the size asked for.
//!
//! Movies and integer pictures are scaled by ffmpeg and arrive with 16 bits. Float pictures (EXR)
//! arrive untouched, because ffmpeg's scaler cuts everything above 1.
use crate::color::Chain;
use crate::model::Probe;
use std::collections::HashMap;
use std::sync::Arc;

/// The conversion for each file, by path. A file that is not here stays as it is.
#[derive(Default)]
pub struct Looks(pub HashMap<String, Arc<Chain>>);

impl Looks {
    pub fn get(&self, path: &str) -> Option<Arc<Chain>> {
        self.0.get(path).cloned()
    }
}

enum Layout {
    /// 16 bits each of red, green, blue, alpha.
    Rgba64,
    /// Planes of green, blue, red and perhaps alpha, or one of grey.
    Float { half: bool, planes: usize },
}

pub struct Develop {
    chain: Arc<Chain>,
    layout: Layout,
    from: (u32, u32),
    /// Size of the result.
    pub width: u32,
    pub height: u32,
    /// What ffmpeg is asked for, and the bytes of one frame.
    pub filter: String,
    pub pix: String,
    pub bytes: usize,
}

impl Develop {
    /// Fits the picture inside `w` x `h`, keeping its shape. `before` goes first in the filter.
    pub fn new(p: &Probe, w: u32, h: u32, chain: Arc<Chain>, before: &str) -> Develop {
        let (pw, ph) = (p.width.max(1) as u64, p.height.max(1) as u64);
        let fit = |a: u64, limit: u32| ((a.min(limit as u64) / 2 * 2) as u32).max(2);
        Develop::make(p, fit(h as u64 * pw / ph, w), fit(w as u64 * ph / pw, h), chain, before)
    }
    /// Fills `w` x `h`.
    pub fn exact(p: &Probe, w: u32, h: u32, chain: Arc<Chain>) -> Develop {
        Develop::make(p, w, h, chain, "")
    }
    fn make(p: &Probe, width: u32, height: u32, chain: Arc<Chain>, before: &str) -> Develop {
        let planes = if p.pix.starts_with("gbrap") { 4 } else if p.pix.starts_with("gbrp") { 3 } else { 1 };
        let float = ["gbrpf", "gbrapf", "grayf"].iter().any(|f| p.pix.starts_with(f)) && p.pix.ends_with("le");
        if float {
            let half = p.pix.contains("f16");
            let bytes = p.width as usize * p.height as usize * planes * if half { 2 } else { 4 };
            return Develop { chain, layout: Layout::Float { half, planes }, from: (p.width, p.height), width, height, filter: "null".into(), pix: p.pix.clone(), bytes };
        }
        // A small untagged proxy of log or HDR footage was still never SD video.
        let matrix = if p.no_matrix { ":in_color_matrix=bt709".into() } else { crate::media::matrix(p) };
        let filter = format!("{before}scale={width}:{height}:flags=bicubic+accurate_rnd+full_chroma_int{matrix},format=rgba64le");
        Develop { chain, layout: Layout::Rgba64, from: (width, height), width, height, filter, pix: "rgba64le".into(), bytes: (width * height * 8) as usize }
    }
    /// Through the view: red, green, blue, alpha. `flat` lays a see-through picture over black.
    fn run(&self, raw: &[u8], flat: bool) -> Vec<f32> {
        let mut v = match self.layout {
            Layout::Rgba64 => raw.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]]) as f32 / 65535.0).collect(),
            Layout::Float { half, planes } => {
                let n = (self.from.0 * self.from.1) as usize;
                let at = |plane: usize, i: usize| {
                    let k = plane * n + i;
                    let x = if half { half_float(u16::from_le_bytes([raw[k * 2], raw[k * 2 + 1]])) } else { f32::from_le_bytes([raw[k * 4], raw[k * 4 + 1], raw[k * 4 + 2], raw[k * 4 + 3]]) };
                    if x.is_finite() { x } else { 0.0 }
                };
                let rgba = if planes == 1 { [0, 0, 0] } else { [2, 0, 1] };
                let full: Vec<f32> = (0..n).flat_map(|i| [at(rgba[0], i), at(rgba[1], i), at(rgba[2], i), if planes == 4 { at(3, i) } else { 1.0 }]).collect();
                let mut v = resize(&full, self.from, (self.width, self.height));
                if planes == 4 && !flat {
                    // EXR colour is already multiplied by its alpha; the view needs the colour itself.
                    v.chunks_exact_mut(4).filter(|p| p[3] > 0.0 && p[3] < 1.0).for_each(|p| (0..3).for_each(|i| p[i] /= p[3]));
                }
                v
            }
        };
        self.chain.apply(&mut v);
        v
    }
    /// Eight bits each of red, green, blue, alpha.
    pub fn rgba8(&self, raw: &[u8]) -> Vec<u8> {
        self.run(raw, false).into_iter().map(|x| (x.clamp(0.0, 1.0) * 255.0).round() as u8).collect()
    }
    /// Sixteen bits each of red, green, blue, alpha.
    pub fn rgba16(&self, raw: &[u8]) -> Vec<u16> {
        self.run(raw, false).into_iter().map(|x| (x.clamp(0.0, 1.0) * 65535.0).round() as u16).collect()
    }
    /// In the middle of a black `w` x `h` picture, as Rec. 709 video.
    pub fn yuv420(&self, raw: &[u8], w: u32, h: u32) -> Vec<u8> {
        let v = self.run(raw, true);
        let (w, h, pw, ph) = (w as usize, h as usize, self.width as usize, self.height as usize);
        let (x0, y0) = ((w - pw) / 4 * 2, (h - ph) / 4 * 2);
        let mut out = vec![16u8; w * h];
        out.resize(w * h * 3 / 2, 128);
        let pixel = |x: usize, y: usize| {
            let i = (y * pw + x) * 4;
            [v[i].clamp(0.0, 1.0), v[i + 1].clamp(0.0, 1.0), v[i + 2].clamp(0.0, 1.0)]
        };
        let luma = |[r, g, b]: [f32; 3]| 0.2126 * r + 0.7152 * g + 0.0722 * b;
        for y in 0..ph {
            for x in 0..pw {
                out[(y + y0) * w + x + x0] = (16.0 + 219.0 * luma(pixel(x, y))).round() as u8;
            }
        }
        for y in 0..ph / 2 {
            for x in 0..pw / 2 {
                let four = [pixel(x * 2, y * 2), pixel(x * 2 + 1, y * 2), pixel(x * 2, y * 2 + 1), pixel(x * 2 + 1, y * 2 + 1)];
                let c: [f32; 3] = std::array::from_fn(|i| four.iter().map(|p| p[i]).sum::<f32>() / 4.0);
                let at = w * h + (y + y0 / 2) * (w / 2) + x + x0 / 2;
                out[at] = (128.0 + 224.0 * (c[2] - luma(c)) / 1.8556).round() as u8;
                out[at + w * h / 4] = (128.0 + 224.0 * (c[0] - luma(c)) / 1.5748).round() as u8;
            }
        }
        out
    }
}

fn half_float(b: u16) -> f32 {
    let sign = if b >> 15 == 1 { -1.0 } else { 1.0 };
    let (e, m) = ((b >> 10 & 31) as i32, (b & 1023) as f32);
    sign * match e {
        0 => m * 2f32.powi(-24),
        31 => if m == 0.0 { f32::INFINITY } else { f32::NAN },
        _ => (1.0 + m / 1024.0) * 2f32.powi(e - 15),
    }
}

/// Averages when smaller, straight lines when larger; first across, then down.
fn resize(v: &[f32], from: (u32, u32), to: (u32, u32)) -> Vec<f32> {
    if from == to {
        return v.to_vec();
    }
    // For each new pixel: the first old one, and the share of it and the ones after.
    let shares = |from: u32, to: u32| -> Vec<(usize, Vec<f32>)> {
        let k = from as f32 / to as f32;
        let reach = k.max(1.0);
        (0..to).map(|i| {
            let c = (i as f32 + 0.5) * k - 0.5;
            let (a, b) = ((c - reach).ceil().max(0.0) as usize, ((c + reach).floor() as usize).min(from as usize - 1));
            let w: Vec<f32> = (a..=b).map(|x| (1.0 - (x as f32 - c).abs() / reach).max(0.0)).collect();
            let sum: f32 = w.iter().sum();
            (a, w.into_iter().map(|x| x / sum).collect())
        }).collect()
    };
    let (fw, fh, tw, th) = (from.0 as usize, from.1 as usize, to.0 as usize, to.1 as usize);
    let mut across = vec![0f32; tw * fh * 4];
    let columns = shares(from.0, to.0);
    for y in 0..fh {
        for (x, (a, w)) in columns.iter().enumerate() {
            for (n, k) in w.iter().enumerate() {
                let i = (y * fw + a + n) * 4;
                (0..4).for_each(|c| across[(y * tw + x) * 4 + c] += v[i + c] * k);
            }
        }
    }
    let mut out = vec![0f32; tw * th * 4];
    for (y, (a, w)) in shares(from.1, to.1).iter().enumerate() {
        for (n, k) in w.iter().enumerate() {
            let line = &across[(a + n) * tw * 4..(a + n + 1) * tw * 4];
            out[y * tw * 4..(y + 1) * tw * 4].iter_mut().zip(line).for_each(|(o, i)| *o += i * k);
        }
    }
    out
}
