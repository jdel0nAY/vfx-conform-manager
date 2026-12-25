//! Reading pictures through ffprobe and ffmpeg. Files are only ever read.
use crate::Result;
use crate::model::{Probe, nominal};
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

/// Option for ffmpeg's `scale` filter, after its other options.
pub fn matrix(p: &Probe) -> &'static str {
    if p.assume_709 { ":in_color_matrix=bt709" } else { "" }
}

pub fn probe(path: &str) -> Result<Probe> {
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
    let pix = s["pix_fmt"].as_str().unwrap_or("");
    // HD that does not say its colour matrix is Rec. 709; ffmpeg would take it for SD.
    p.assume_709 = pix.starts_with("yuv") && p.height >= 720 && matches!(s["color_space"].as_str(), None | Some("unknown" | "unspecified"));
    p.alpha = ["yuva", "rgba", "bgra", "argb", "abgr", "gbrap", "ya8", "ya16", "yaf", "pal8"].iter().any(|a| pix.starts_with(a));
    let ratio = |t: &str| t.split_once('/').and_then(|(a, b)| Some((a.parse::<i64>().ok()?, b.parse::<i64>().ok()?))).filter(|r| r.0 > 0 && r.1 > 0);
    p.rate = s["r_frame_rate"].as_str().and_then(ratio).map(|(n, d)| FrameRate::new(n, d));
    let number = |v: &serde_json::Value| v.as_str().and_then(|t| t.parse::<f64>().ok());
    p.frames = number(&s["nb_frames"]).map(|n| n as i64).or_else(|| {
        let secs = number(&s["duration"]).or(number(&v["format"]["duration"]))?;
        Some((secs * p.rate?.as_f64()).round() as i64)
    });
    let tc = std::iter::once(&s["tags"]["timecode"]).chain(streams.iter().map(|s| &s["tags"]["timecode"])).chain([&v["format"]["tags"]["timecode"]]).find_map(|t| t.as_str());
    if let (Some(tc), Some(rate)) = (tc.and_then(edl::parse_tc), p.rate) {
        p.start_tc = Some(tc.frames(rate, false));
    }
    Ok(p)
}

/// Raw frames from a file, starting exactly at frame `first`.
pub struct Frames {
    child: Child,
    size: usize,
}

impl Frames {
    /// `filter` must end in the pixel format and size that give `size` bytes a frame.
    pub fn open(path: &str, sequence: bool, rate: FrameRate, first: i64, filter: &str, pix: &str, size: usize) -> Result<Frames> {
        let mut c = tool("ffmpeg");
        c.args(["-v", "error", "-nostdin"]);
        if first > 0 {
            // Half a frame early: the wanted frame is the first one at or after this time.
            c.args(["-ss", &format!("{:.6}", (first as f64 - 0.5) / rate.as_f64())]);
        }
        c.args(input_args(path, sequence, rate));
        c.args(["-an", "-sn", "-dn", "-fps_mode", "passthrough", "-vf", filter, "-pix_fmt", pix, "-f", "rawvideo", "-"]);
        let child = c.stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| format!("ffmpeg could not be started ({e})"))?;
        Ok(Frames { child, size })
    }
    /// The next frame into `buf`; false at the end.
    pub fn next(&mut self, buf: &mut Vec<u8>) -> bool {
        buf.resize(self.size, 0);
        self.child.stdout.as_mut().is_some_and(|o| o.read_exact(buf).is_ok())
    }
}

impl Drop for Frames {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Whether two rates count timecode the same way (23.976 and 24 do).
pub fn same_count(a: FrameRate, b: FrameRate) -> bool {
    nominal(a) == nominal(b)
}
