//! The format file from EGGZ (`eggz-conform.json`, schema 1): the settings of one production that the
//! conform follows. Everything is optional; a key that is missing leaves this tool's own default. A file
//! from a newer schema, or one that is not the right shape, is refused with a sentence, never half read.
use crate::{FrameRate, Result};
use serde_json::Value;

/// The newest schema this build reads.
pub const SCHEMA: i64 = 1;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Format {
    /// Production name, for messages.
    pub egg: Option<String>,
    pub prefix: Option<String>,
    pub step: Option<i64>,
    pub pad: Option<usize>,
    /// Read from the file but not used yet: prep always names shots itself.
    pub keep_existing: bool,
    pub handles: Option<i64>,
    pub fps: Vec<f64>,
    pub size: Option<(u32, u32)>,
    pub working_space: Option<String>,
    pub ocio: Option<String>,
    pub reference_space: Option<String>,
    pub burn_in: Option<String>,
}

fn int(v: &Value, key: &str, min: i64, max: i64) -> Result<Option<i64>> {
    match v.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(n) => n.as_i64().filter(|n| (min..=max).contains(n)).map(Some).ok_or(format!("format file: \"{key}\" must be a whole number from {min} to {max}")),
    }
}

fn text(v: &Value, key: &str) -> Result<Option<String>> {
    match v.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if !s.trim().is_empty() => Ok(Some(s.trim().to_string())),
        Some(_) => Err(format!("format file: \"{key}\" must be text")),
    }
}

pub fn parse(source: &str) -> Result<Format> {
    let v: Value = serde_json::from_str(source).map_err(|e| format!("format file is not JSON: {e}"))?;
    let schema = v.get("schema").and_then(Value::as_i64).ok_or("format file has no \"schema\" number")?;
    if schema > SCHEMA {
        return Err(format!("format file is schema {schema}; this version reads up to {SCHEMA}. Update VFX Conform Manager"));
    }
    if schema < 1 {
        return Err(format!("format file schema {schema} is not known"));
    }
    let empty = Value::Object(Default::default());
    let shots = v.get("shots").unwrap_or(&empty);
    let prefix = text(shots, "prefix")?;
    if let Some(p) = &prefix {
        if !p.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) || !p.chars().all(|c| c.is_ascii_alphanumeric()) || p.len() > 16 {
            return Err(format!("format file: shot prefix \"{p}\" must be letters and digits, starting with a letter, 16 at most"));
        }
    }
    let mut f = Format {
        egg: v.get("egg").and_then(|e| e.get("name")).and_then(Value::as_str).map(str::to_string),
        prefix,
        step: int(shots, "step", 1, 1000)?,
        pad: int(shots, "pad", 1, 8)?.map(|n| n as usize),
        keep_existing: shots.get("keep_existing").and_then(Value::as_bool).unwrap_or(true),
        handles: int(&v, "handles", 0, 1000)?,
        ..Format::default()
    };
    if let Some(list) = v.get("fps") {
        f.fps = list.as_array().ok_or("format file: \"fps\" must be a list of numbers")?.iter().map(|x| x.as_f64().filter(|r| (1.0..=240.0).contains(r)).ok_or("format file: every \"fps\" must be from 1 to 240".to_string())).collect::<Result<_>>()?;
    }
    if let Some(r) = v.get("resolution") {
        let w = r.as_array().filter(|a| a.len() == 2).and_then(|a| Some((a[0].as_u64()?, a[1].as_u64()?))).filter(|(w, h)| (16..=16384).contains(w) && (16..=16384).contains(h));
        f.size = Some(w.map(|(w, h)| (w as u32, h as u32)).ok_or("format file: \"resolution\" must be [width, height]")?);
    }
    let color = v.get("color").unwrap_or(&empty);
    f.working_space = text(color, "working")?;
    f.ocio = text(color, "ocio")?;
    let reference = v.get("reference").unwrap_or(&empty);
    f.reference_space = text(reference, "space")?;
    f.burn_in = text(reference, "burn_in")?;
    Ok(f)
}

pub fn read(path: &std::path::Path) -> Result<Format> {
    let source = std::fs::read_to_string(path).map_err(|e| format!("cannot read format file {}: {e}", path.display()))?;
    parse(&source).map_err(|e| format!("{}: {e}", path.display()))
}

impl Format {
    /// What a sequence has that the format does not expect: its frame rate and picture size.
    pub fn notes(&self, name: &str, rate: FrameRate, width: u32, height: u32) -> Vec<String> {
        let mut out = Vec::new();
        let fps = rate.as_f64();
        if !self.fps.is_empty() && !self.fps.iter().any(|r| (r - fps).abs() < 0.01) {
            let list: Vec<String> = self.fps.iter().map(|r| format!("{r}")).collect();
            out.push(format!("\"{name}\" runs at {} fps; the format allows {}", (fps * 1000.0).round() / 1000.0, list.join(", ")));
        }
        if let Some((w, h)) = self.size {
            if (w, h) != (width, height) {
                out.push(format!("\"{name}\" is {width}x{height}; the format says {w}x{h}"));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_full_file() {
        let f = parse(r#"{"schema":1,"egg":{"name":"FRANKY"},"shots":{"prefix":"FR","step":5,"pad":3,"keep_existing":false},"handles":12,"fps":[24,25],"resolution":[3840,2160],"color":{"working":"ACES 2.0","ocio":"D:/x.ocio"},"reference":{"space":"Rec.709","burn_in":"None"},"extra":1}"#).unwrap();
        assert_eq!((f.prefix.as_deref(), f.step, f.pad, f.keep_existing, f.handles), (Some("FR"), Some(5), Some(3), false, Some(12)));
        assert_eq!(f.fps, vec![24.0, 25.0]);
        assert_eq!(f.size, Some((3840, 2160)));
        assert_eq!((f.ocio.as_deref(), f.egg.as_deref()), (Some("D:/x.ocio"), Some("FRANKY")));
    }

    #[test]
    fn a_bare_file_changes_nothing() {
        let f = parse(r#"{"schema":1}"#).unwrap();
        assert_eq!(f, Format { keep_existing: true, ..Format::default() });
    }

    #[test]
    fn newer_or_wrong_files_are_refused_with_a_sentence() {
        assert!(parse(r#"{"schema":2}"#).unwrap_err().contains("schema 2"));
        assert!(parse(r#"{}"#).unwrap_err().contains("no \"schema\""));
        assert!(parse("nope").unwrap_err().contains("not JSON"));
        assert!(parse(r#"{"schema":1,"handles":-1}"#).unwrap_err().contains("handles"));
        assert!(parse(r#"{"schema":1,"shots":{"prefix":"../x"}}"#).unwrap_err().contains("prefix"));
        assert!(parse(r#"{"schema":1,"resolution":[1920]}"#).unwrap_err().contains("resolution"));
        assert!(parse(r#"{"schema":1,"fps":[0]}"#).unwrap_err().contains("fps"));
    }

    #[test]
    fn notes_name_what_differs() {
        let f = parse(r#"{"schema":1,"fps":[24],"resolution":[1920,1080]}"#).unwrap();
        let r24 = FrameRate::new(24, 1);
        assert!(f.notes("A", r24, 1920, 1080).is_empty());
        let n = f.notes("A", FrameRate::new(25, 1), 3840, 2160);
        assert_eq!(n.len(), 2);
        assert!(n[0].contains("25 fps") && n[1].contains("3840x2160"));
    }
}
