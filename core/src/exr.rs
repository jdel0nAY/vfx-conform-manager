//! OpenEXR files with several parts or named layers, which ffmpeg cannot read. The part that holds
//! the picture is packed again as a plain file, in memory; its compressed data stays as it is.
use crate::Result;
use std::io::{BufReader, Read, Seek, SeekFrom, Write};

const MAGIC: [u8; 4] = [0x76, 0x2f, 0x31, 0x01];
const TILED: u32 = 0x200;
const DEEP: u32 = 0x800;
const PARTS: u32 = 0x1000;

struct Attribute {
    name: String,
    kind: String,
    value: Vec<u8>,
}

type Part = Vec<Attribute>;

/// The picture in a file: its size, its transparency and the layer it comes from.
#[derive(Debug, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub alpha: bool,
    /// Such as `ViewLayer.Combined`; empty for plain R, G and B.
    pub layer: String,
}

fn word(r: &mut impl Read) -> Result<u32> {
    let mut b = [0; 4];
    r.read_exact(&mut b).map_err(|e| e.to_string())?;
    Ok(u32::from_le_bytes(b))
}

fn text(r: &mut impl Read) -> Result<String> {
    let mut t = Vec::new();
    loop {
        let mut b = [0];
        r.read_exact(&mut b).map_err(|e| e.to_string())?;
        match b[0] {
            0 => return Ok(String::from_utf8_lossy(&t).into_owned()),
            _ if t.len() > 255 => return Err("a name in the header is too long".into()),
            c => t.push(c),
        }
    }
}

fn header(r: &mut impl Read) -> Result<(u32, Vec<Part>)> {
    if word(r)? != u32::from_le_bytes(MAGIC) {
        return Err("not an OpenEXR file".into());
    }
    let flags = word(r)?;
    let mut parts = Vec::new();
    loop {
        let mut part = Part::new();
        loop {
            let name = text(r)?;
            if name.is_empty() {
                break;
            }
            let kind = text(r)?;
            let size = word(r)? as u64;
            let mut value = Vec::new();
            r.take(size).read_to_end(&mut value).map_err(|e| e.to_string())?;
            if value.len() as u64 != size {
                return Err("the header is cut short".into());
            }
            part.push(Attribute { name, kind, value });
        }
        // After the last of several parts comes an empty one.
        if part.is_empty() {
            break;
        }
        parts.push(part);
        if flags & PARTS == 0 {
            break;
        }
    }
    Ok((flags, parts))
}

fn get<'a>(part: &'a Part, name: &str) -> Option<&'a [u8]> {
    part.iter().find(|a| a.name == name).map(|a| a.value.as_slice())
}

/// The channels as name and the 16 bytes about each.
fn channels(part: &Part) -> Vec<(String, Vec<u8>)> {
    let mut r = get(part, "channels").unwrap_or_default();
    let mut list = Vec::new();
    while let Ok(name) = text(&mut r) {
        let Some(about) = r.get(..16).filter(|_| !name.is_empty()) else { break };
        list.push((name, about.to_vec()));
        r = &r[16..];
    }
    list
}

/// The part and the layer with the picture: plain R, G, B, then the finished comp, then the beauty.
fn choose(parts: &[Part]) -> Option<(usize, String)> {
    let mut best: Option<(u8, usize, String)> = None;
    for (i, part) in parts.iter().enumerate().filter(|(_, p)| get(p, "type").is_none_or(|t| !t.starts_with(b"deep"))) {
        let names: Vec<String> = channels(part).into_iter().map(|c| c.0).collect();
        for layer in names.iter().filter_map(|n| n.strip_suffix('R')).filter(|l| l.is_empty() || l.ends_with('.')) {
            if !["G", "B"].iter().all(|c| names.contains(&format!("{layer}{c}"))) {
                continue;
            }
            let low = layer.to_lowercase();
            let rank = match low.trim_end_matches('.') {
                "" => 0,
                "composite.combined" | "composite" => 1,
                l if l.ends_with("combined") || l.ends_with("beauty") || l.ends_with("rgba") => 2,
                _ => 3,
            };
            if best.as_ref().is_none_or(|b| rank < b.0) {
                best = Some((rank, i, layer.into()));
            }
        }
    }
    best.map(|b| (b.1, b.2))
}

/// `None`: ffmpeg reads this file itself, or it is not an EXR.
pub fn picture(path: &str) -> Option<Picture> {
    if !path.to_lowercase().ends_with(".exr") {
        return None;
    }
    let (flags, parts) = header(&mut BufReader::new(std::fs::File::open(path).ok()?)).ok()?;
    let (part, layer) = choose(&parts)?;
    if flags & PARTS == 0 && layer.is_empty() {
        return None;
    }
    let b: Vec<i32> = get(&parts[part], "displayWindow")?.chunks_exact(4).map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
    let side = |a: usize| u32::try_from(i64::from(*b.get(a + 2)?) - i64::from(b[a]) + 1).ok();
    let alpha = channels(&parts[part]).iter().any(|c| c.0 == format!("{layer}A"));
    Some(Picture { width: side(0)?, height: side(1)?, alpha, layer: layer.trim_end_matches('.').into() })
}

/// The file as one plain part, with the chosen layer as R, G, B and A.
pub fn plain(path: &str) -> Result<Vec<u8>> {
    pack(path).map_err(|e| format!("cannot read {path}: {e}"))
}

fn pack(path: &str) -> Result<Vec<u8>> {
    let mut r = BufReader::new(std::fs::File::open(path).map_err(|e| e.to_string())?);
    let end = r.get_ref().metadata().map_err(|e| e.to_string())?.len();
    let (flags, parts) = header(&mut r)?;
    let (chosen, layer) = choose(&parts).ok_or("no layer in it has red, green and blue")?;
    let several = flags & PARTS != 0;
    let part = &parts[chosen];
    let tiled = if several { get(part, "type").is_some_and(|t| t.starts_with(b"tiled")) } else { flags & TILED != 0 };

    // Where the pieces of this part are.
    let mut table: Vec<u64> = Vec::new();
    let entry = |r: &mut BufReader<std::fs::File>| -> Result<u64> { Ok(u64::from(word(r)?) | u64::from(word(r)?) << 32) };
    if several {
        let counts: Vec<u64> = parts.iter().map(|p| get(p, "chunkCount").and_then(|v| v.try_into().ok()).map(|v| u64::from(u32::from_le_bytes(v)))).collect::<Option<_>>().ok_or("a part does not say how long it is")?;
        r.seek_relative(8 * counts[..chosen].iter().sum::<u64>() as i64).map_err(|e| e.to_string())?;
        if counts[chosen] > end / 8 {
            return Err("the file is cut short".into());
        }
        for _ in 0..counts[chosen] {
            table.push(entry(&mut r)?);
        }
    } else {
        // The table ends where the first piece starts.
        let start = r.stream_position().map_err(|e| e.to_string())?;
        let mut first = end;
        while start + 8 * (table.len() as u64) < first {
            let at = entry(&mut r)?;
            first = first.min(at);
            table.push(at);
        }
    }

    let mut out = MAGIC.to_vec();
    out.extend((flags & !(PARTS | TILED | DEEP) | if tiled { TILED } else { 0 }).to_le_bytes());
    for a in part.iter().filter(|a| !several || !["name", "type", "chunkCount", "version", "view"].contains(&a.name.as_str())) {
        let mut value = a.value.clone();
        if a.name == "channels" && !layer.is_empty() {
            value.clear();
            for (name, about) in channels(part) {
                // A plain name that is not the picture must not be taken for it.
                let name = name.strip_prefix(&layer).map_or_else(|| if name.contains('.') { name.clone() } else { format!("other.{name}") }, String::from);
                value.extend(name.bytes().chain([0]).chain(about));
            }
            value.push(0);
        }
        out.extend(a.name.bytes().chain([0]).chain(a.kind.bytes()).chain([0]));
        out.extend((value.len() as u32).to_le_bytes());
        out.extend(value);
    }
    out.push(0);
    let place = out.len();
    out.resize(place + 8 * table.len(), 0);
    let lead = if tiled { 16 } else { 4 };
    for (i, at) in table.iter().enumerate() {
        // An unfinished file has empty places in its table.
        if *at == 0 || *at >= end {
            return Err("the file is not complete".into());
        }
        r.seek(SeekFrom::Start(at + if several { 4 } else { 0 })).map_err(|e| e.to_string())?;
        let here = (out.len() as u64).to_le_bytes();
        out[place + 8 * i..place + 8 * i + 8].copy_from_slice(&here);
        let head = out.len();
        out.resize(head + lead, 0);
        r.read_exact(&mut out[head..]).map_err(|e| e.to_string())?;
        let size = word(&mut r)?;
        out.extend(size.to_le_bytes());
        let copied = (&mut r).take(size.into()).read_to_end(&mut out).map_err(|e| e.to_string())?;
        if copied as u64 != u64::from(size) {
            return Err("the file is cut short".into());
        }
    }
    Ok(out)
}

/// What ffmpeg opens for pictures sent by [`send`].
pub const INPUT: [&str; 6] = ["-f", "ivf", "-c:v", "exr", "-i", "-"];

/// Send pictures to ffmpeg one after the other, until one is not there or cannot be read.
pub fn send(mut to: impl Write, files: impl Iterator<Item = String>, (num, den): (u32, u32)) -> Option<()> {
    let mut head = b"DKIF\0\0\x20\0EXR ".to_vec();
    head.extend([16u8, 0, 16, 0]);
    head.extend(num.to_le_bytes());
    head.extend(den.to_le_bytes());
    head.extend([0; 8]);
    to.write_all(&head).ok()?;
    for (n, file) in files.enumerate() {
        let picture = plain(&file).ok()?;
        to.write_all(&(picture.len() as u32).to_le_bytes()).ok()?;
        to.write_all(&(n as u64).to_le_bytes()).ok()?;
        to.write_all(&picture).ok()?;
    }
    Some(())
}
