//! Reading pictures through ffprobe and ffmpeg. Files are only ever read.
use crate::Result;
use crate::model::{ColorTags, Probe, nominal};
use craft_timeline::{FrameRate, edl};
use std::io::Read;
use std::process::{Child, Command, Stdio};

/// `ffmpeg` or `ffprobe`: the folder in `VCM_FFMPEG_DIR`, else next to this program, else on the PATH.
pub fn tool(name: &str) -> Command {
    let set = std::env::var_os("VCM_FFMPEG_DIR").map(|d| std::path::Path::new(&d).join(name));
    let beside = || std::env::current_exe().ok()?.parent().map(|d| d.join(format!("{name}{}", std::env::consts::EXE_SUFFIX))).filter(|p| p.is_file());
    let mut c = match set.or_else(beside) {
        Some(p) => Command::new(std::path::absolute(&p).unwrap_or(p)),
        None => Command::new(name),
    };
    c.stdin(Stdio::null());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000); // no console window
    c
}

/// ffmpeg options that open `path`; a numbered image sequence is opened by its first file.
pub fn input_args(path: &str, sequence: bool, rate: FrameRate) -> Vec<String> {
    if !sequence {
        return vec!["-i".into(), path.into()];
    }
    match numbered(path) {
        Some((head, digits, tail)) => {
            let head = head.replace('%', "%%");
            vec!["-framerate".into(), format!("{}/{}", rate.num, rate.den), "-start_number".into(), digits.clone(), "-i".into(), format!("{head}%0{}d{tail}", digits.len())]
        }
        None => vec!["-i".into(), path.into()],
    }
}

/// Split `shot.0101.exr` into `shot.`, `0101`, `.exr`.
pub fn numbered(path: &str) -> Option<(String, String, String)> {
    let dot = path.rfind('.')?;
    let head = path[..dot].trim_end_matches(|c: char| c.is_ascii_digit());
    let digits = &path[head.len()..dot];
    (!digits.is_empty()).then(|| (head.into(), digits.into(), path[dot..].into()))
}

pub const IMAGES: [&str; 9] = ["exr", "dpx", "tif", "tiff", "png", "jpg", "jpeg", "tga", "psd"];

pub fn is_image(path: &str) -> bool {
    path.rsplit('.').next().is_some_and(|e| IMAGES.contains(&e.to_lowercase().as_str()))
}

/// Option for ffmpeg's `scale` filter, after its other options. The file's own matrix is always named:
/// newer ffmpegs forget it when only the container says it, and take the picture for SD.
pub fn matrix(p: &Probe) -> String {
    let name = if p.assume_709 { "bt709" } else { &p.matrix };
    if name.is_empty() { String::new() } else { format!(":in_color_matrix={name}") }
}

pub fn probe(path: &str) -> Result<Probe> {
    if let Some(e) = crate::exr::picture(path) {
        let (pix, rate) = (if e.alpha { "gbrapf32le" } else { "gbrpf32le" }, Some(FrameRate::new(25, 1)));
        let color = color_tags(path, &serde_json::Value::Null, &serde_json::Value::Null);
        return Ok(Probe { width: e.width, height: e.height, alpha: e.alpha, layer: e.layer, pix: pix.into(), rate, frames: Some(1), color, ..Default::default() });
    }
    let out = tool("ffprobe")
        .args(["-v", "error", "-show_streams", "-show_format", "-of", "json"])
        .arg(path)
        .output()
        .map_err(|e| format!("ffprobe could not be started ({e}); install ffmpeg or set VCM_FFMPEG_DIR"))?;
    if !out.status.success() {
        return Err(format!("cannot read {path}: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    let streams = v["streams"].as_array().cloned().unwrap_or_default();
    let mut p = Probe { audio: streams.iter().any(|s| s["codec_type"] == "audio"), ..Default::default() };
    let Some(s) = streams.iter().find(|s| s["codec_type"] == "video") else { return Ok(p) };
    p.width = s["width"].as_u64().unwrap_or(0) as u32;
    p.height = s["height"].as_u64().unwrap_or(0) as u32;
    if p.width == 0 || p.height == 0 {
        return Err(format!("cannot read the picture in {path}"));
    }
    // ffmpeg turns phone clips the right way up before anything else.
    if s["side_data_list"].as_array().into_iter().flatten().filter_map(|d| d["rotation"].as_f64()).any(|r| r.abs() % 180.0 == 90.0) {
        (p.width, p.height) = (p.height, p.width);
    }
    let pix = s["pix_fmt"].as_str().unwrap_or("");
    // HD that does not say its colour matrix is Rec. 709; ffmpeg would take it for SD.
    p.no_matrix = pix.starts_with("yuv") && matches!(s["color_space"].as_str(), None | Some("unknown" | "unspecified"));
    p.assume_709 = p.no_matrix && p.height >= 720;
    let named = s["color_space"].as_str().filter(|m| ["bt709", "bt2020nc", "smpte170m", "bt470bg", "smpte240m", "fcc"].contains(m));
    p.matrix = named.filter(|_| pix.starts_with("yuv")).unwrap_or("").into();
    p.alpha = ["yuva", "rgba", "bgra", "argb", "abgr", "gbrap", "ya8", "ya16", "yaf", "pal8"].iter().any(|a| pix.starts_with(a));
    p.pix = pix.into();
    p.color = color_tags(path, s, &v["format"]);
    let ratio = |t: &str| t.split_once('/').and_then(|(a, b)| Some((a.parse::<i64>().ok()?, b.parse::<i64>().ok()?))).filter(|r| r.0 > 0 && r.1 > 0);
    p.rate = s["r_frame_rate"].as_str().and_then(ratio).map(|(n, d)| FrameRate::new(n, d));
    let number = |v: &serde_json::Value| v.as_str().and_then(|t| t.parse::<f64>().ok());
    p.frames = number(&s["nb_frames"]).map(|n| n as i64).or_else(|| {
        let secs = number(&s["duration"]).or(number(&v["format"]["duration"]))?;
        Some((secs * p.rate?.as_f64()).round() as i64)
        }).or_else(|| is_image(path).then_some(1));
    let tc = std::iter::once(&s["tags"]["timecode"]).chain(streams.iter().map(|s| &s["tags"]["timecode"])).chain([&v["format"]["tags"]["timecode"]]).find_map(|t| t.as_str());
    if let (Some(tc), Some(rate)) = (tc.and_then(edl::parse_tc), p.rate) {
        p.start_tc = Some(tc.frames(rate, false));
    }
    Ok(p)
}

fn color_tags(path: &str, stream: &serde_json::Value, format: &serde_json::Value) -> ColorTags {
    let said = |k: &str| stream[k].as_str().filter(|v| !["unknown", "unspecified", "reserved"].contains(v)).unwrap_or("").to_string();
    let mut c = ColorTags { transfer: said("color_transfer"), primaries: said("color_primaries"), camera: vec![] };
    for (k, v) in [&stream["tags"], &format["tags"]].into_iter().filter_map(|t| t.as_object()).flatten() {
        let k = k.to_lowercase();
        if ["gamma", "color", "colour", "gamut", "log"].iter().any(|w| k.contains(w)) && let Some(v) = v.as_str() {
            c.camera.push((k, v.into()));
        }
    }
    if path.to_lowercase().ends_with(".exr") && let Some(name) = exr_primaries(path) {
        c.primaries = name.into();
    }
    // Sony cameras write what they shot in a small file beside the clip: C0001.MXF, C0001M01.XML.
    let beside = std::path::Path::new(path).with_extension("");
    for end in ["M01.XML", "M01.xml"] {
        let Ok(text) = std::fs::read_to_string(format!("{}{end}", beside.display())) else { continue };
        let Ok(doc) = roxmltree::Document::parse(&text) else { continue };
        for (name, key) in [("CaptureGammaEquation", "sony gamma"), ("CaptureColorPrimaries", "sony gamut")] {
            c.camera.extend(doc.descendants().find(|n| n.attribute("name") == Some(name)).and_then(|n| n.attribute("value")).map(|v| (key.to_string(), v.to_string())));
        }
        break;
    }
    c
}

/// The primaries an EXR names in its header; ffprobe does not show them.
fn exr_primaries(path: &str) -> Option<&'static str> {
    let mut b = Vec::new();
    std::fs::File::open(path).ok()?.take(1 << 16).read_to_end(&mut b).ok()?;
    if !b.starts_with(&[0x76, 0x2f, 0x31, 0x01]) {
        return None;
    }
    let mut rest = b.get(8..)?;
    let text = |r: &mut &[u8]| -> Option<Vec<u8>> {
        let n = r.iter().position(|c| *c == 0)?;
        let t = r[..n].to_vec();
        *r = &r[n + 1..];
        Some(t)
    };
    loop {
        let name = text(&mut rest).filter(|n| !n.is_empty())?;
        text(&mut rest)?;
        let size = u32::from_le_bytes(rest.get(..4)?.try_into().ok()?) as usize;
        let value = rest.get(4..size.checked_add(4)?)?;
        rest = &rest[size + 4..];
        if name == b"chromaticities" && size == 32 {
            let v: Vec<f32> = value.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
            let known: [(&str, [f32; 6]); 4] = [("ap0", [0.7347, 0.2653, 0.0, 1.0, 0.0001, -0.077]), ("ap1", [0.713, 0.293, 0.165, 0.83, 0.128, 0.044]), ("bt709", [0.64, 0.33, 0.3, 0.6, 0.15, 0.06]), ("bt2020", [0.708, 0.292, 0.17, 0.797, 0.131, 0.046])];
            return Some(known.iter().find(|(_, k)| k.iter().zip(&v).all(|(a, b)| (a - b).abs() < 0.002)).map_or("other", |k| k.0));
        }
    }
}

/// Raw frames from a file, starting exactly at frame `first`.
pub struct Frames {
    child: Option<Child>,
    size: usize,
    rate: FrameRate,
    /// What comes after the input.
    tail: Vec<String>,
    numbers: Option<Numbers>,
    /// A picture that is there and could not be read, where [`Frames::next`] stopped.
    pub unread: Option<String>,
}

/// The numbered pictures of a sequence, from the next one to read.
struct Numbers {
    first: String,
    at: i64,
    /// The highest number in the folder, looked up when one is missing.
    last: Option<i64>,
    empty: Vec<u8>,
}

/// The path of picture `n` of a sequence, counted from its first file.
pub fn picture(first: &str, n: i64) -> Option<String> {
    let (head, digits, tail) = numbered(first)?;
    Some(format!("{head}{:0w$}{tail}", digits.parse::<i64>().ok()? + n, w = digits.len()))
}

fn last_picture(first: &str) -> Option<i64> {
    let name = |p: &str| numbered(p.rsplit(['/', '\\']).next().unwrap_or(p));
    let (head, digits, tail) = name(first)?;
    let start: i64 = digits.parse().ok()?;
    let files = std::fs::read_dir(std::path::Path::new(first).parent()?).ok()?;
    files.flatten().filter_map(|f| name(&f.file_name().to_string_lossy())).filter(|n| n.0 == head && n.2 == tail && n.1.len() == digits.len()).filter_map(|n| n.1.parse::<i64>().ok()).max().map(|n| n - start)
}

impl Frames {
    /// `filter` must end in the pixel format and size that give `size` bytes a frame. A picture that is
    /// missing inside a numbered sequence comes as black, so the ones after it keep their place.
    pub fn open(path: &str, sequence: bool, rate: FrameRate, first: i64, filter: &str, pix: &str, size: usize) -> Result<Frames> {
        let tail = ["-an", "-sn", "-dn", "-fps_mode", "passthrough", "-vf", filter, "-pix_fmt", pix, "-f", "rawvideo", "-"].map(String::from).to_vec();
        let mut empty = Vec::new();
        if sequence && numbered(path).is_some() {
            empty = vec![0; size];
            if pix == "yuv420p" {
                empty[..size * 2 / 3].fill(16);
                empty[size * 2 / 3..].fill(128);
            }
        }
        let mut f = Frames { child: None, size, rate, tail, numbers: None, unread: None };
        if empty.is_empty() {
            // Half a frame early: the wanted frame is the first one at or after this time.
            let seek = if first > 0 { vec!["-ss".into(), format!("{:.6}", (first as f64 - 0.5) / rate.as_f64())] } else { vec![] };
            if crate::exr::picture(path).is_some() {
                f.send(vec![path.into()].into_iter())?;
            } else {
                f.start(seek.into_iter().chain(input_args(path, sequence, rate)).collect(), Stdio::null())?;
            }
        } else {
            f.numbers = Some(Numbers { first: path.into(), at: first.max(0), last: None, empty });
        }
        Ok(f)
    }
    /// Pictures ffmpeg cannot open are packed again on the way to it.
    fn send(&mut self, files: impl Iterator<Item = String> + Send + 'static) -> Result<()> {
        self.start(crate::exr::INPUT.map(String::from).to_vec(), Stdio::piped())?;
        let rate = (self.rate.num as u32, self.rate.den as u32);
        if let Some(to) = self.child.as_mut().and_then(|c| c.stdin.take()) {
            std::thread::spawn(move || crate::exr::send(to, files, rate));
        }
        Ok(())
    }
    /// From picture `n` of a sequence to the next missing one.
    fn start_at(&mut self, first: &str, n: i64, file: &str) -> Result<()> {
        if crate::exr::picture(file).is_none() {
            return self.start(input_args(file, true, self.rate), Stdio::null());
        }
        let first = first.to_string();
        self.send((n..).map_while(move |n| picture(&first, n)).take_while(|p| std::path::Path::new(p).exists()))
    }
    fn start(&mut self, input: Vec<String>, from: Stdio) -> Result<()> {
        self.stop();
        let mut c = tool("ffmpeg");
        c.args(["-v", "error", "-nostdin"]).args(input).args(&self.tail).stdin(from);
        self.child = Some(c.stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| format!("ffmpeg could not be started ({e})"))?);
        Ok(())
    }
    fn stop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
    fn read(&mut self, buf: &mut [u8]) -> bool {
        self.child.as_mut().and_then(|c| c.stdout.as_mut()).is_some_and(|o| o.read_exact(buf).is_ok())
    }
    /// The next frame into `buf`; false at the end.
    pub fn next(&mut self, buf: &mut Vec<u8>) -> bool {
        buf.resize(self.size, 0);
        let Some(mut n) = self.numbers.take() else { return self.read(buf) };
        let more = self.numbered_next(&mut n, buf);
        self.numbers = Some(n);
        more
    }
    /// Pictures are opened by number: ffmpeg's own seek in a sequence can land one early, and it stops at a missing one.
    fn numbered_next(&mut self, n: &mut Numbers, buf: &mut [u8]) -> bool {
        let Some(file) = picture(&n.first, n.at) else { return false };
        if std::path::Path::new(&file).exists() {
            if self.read(buf) || (self.start_at(&n.first, n.at, &file).is_ok() && self.read(buf)) {
                n.at += 1;
                return true;
            }
            self.unread = Some(file);
            return false;
        }
        self.stop();
        if n.last.is_none() {
            n.last = last_picture(&n.first);
        }
        if n.last.is_none_or(|l| n.at > l) {
            return false;
        }
        buf.copy_from_slice(&n.empty);
        n.at += 1;
        true
    }
}

impl Drop for Frames {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Whether two rates count timecode the same way (23.976 and 24 do).
pub fn same_count(a: FrameRate, b: FrameRate) -> bool {
    nominal(a) == nominal(b)
}
