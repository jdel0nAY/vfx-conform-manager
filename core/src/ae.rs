//! The After Effects script: the edit as data, then the fixed builder in `adapters/aftereffects`.
use crate::Result;
use crate::ae_color::AeColor;
use crate::model::*;
use craft_timeline::{FrameRate, Tick};
use serde_json::{Value, json};

const BUILDER: &str = include_str!("../../adapters/aftereffects/build_conform.jsx");

pub struct Reference {
    /// Sequence it belongs to.
    pub seq: usize,
    pub path: String,
    /// Movie frame that shows sequence frame 0.
    pub offset: i64,
}

/// A script that builds the sequences `seqs`, in one folder called `name`, in the project open in After Effects. Every clip needs a source
/// time: run [`crate::link::settle_offline`] first.
pub fn script(edit: &Edit, seqs: &[usize], name: &str, references: &[Reference], color: Option<&AeColor>) -> Result<String> {
    let mut order = Vec::new();
    for &seq in seqs {
        nested_first(edit, seq, &mut order, 0)?;
    }
    let mut items: Vec<Value> = Vec::new();
    let mut index: Vec<Option<usize>> = vec![None; edit.media.len()];
    let mut comps = Vec::new();
    for &n in &order {
        let s = &edit.sequences[n];
        if s.duration() <= 0 {
            return Err(format!("the sequence \"{}\" has no picture", s.name));
        }
        let mut layers = Vec::new();
        for t in &s.tracks {
            for c in &t.clips {
                // Two edits that use one file share one item.
                let file = |m: usize| edit.media[m].link.as_ref().map(|l| (&l.path, l.sequence));
                let same = file(c.media).and_then(|f| (0..edit.media.len()).find(|m| index[*m].is_some() && file(*m) == Some(f)));
                let item = index[c.media].or(same.and_then(|m| index[m])).unwrap_or_else(|| {
                    items.push(item(edit, c.media, s, color));
                    items.len() - 1
                });
                index[c.media] = Some(item);
                layers.push(layer(edit, s, c, item, t.enabled));
            }
        }
        comps.push((n, s, layers));
    }
    let comps: Vec<Value> = comps
        .into_iter()
        .map(|(n, s, layers)| {
            let own: Vec<usize> = edit.media.iter().zip(&index).filter(|(m, _)| m.kind == MediaKind::Nested(n)).filter_map(|(_, i)| *i).collect();
            let inside = order.iter().any(|q| edit.sequences[*q].clips().any(|(_, c)| edit.media[c.media].kind == MediaKind::Nested(n)));
            json!({"name": s.name, "inside": inside, "width": s.width, "height": s.height, "num": s.rate.num, "den": s.rate.den, "frames": s.duration(), "startFrame": s.start_tc, "items": own, "layers": layers})
        })
        .collect();
    let data = json!({
        "name": name,
        "main": order.iter().position(|n| Some(n) == seqs.first()),
        "items": items,
        "comps": comps,
        "color": color,
        "references": references.iter().map(|r| json!({"comp": order.iter().position(|n| *n == r.seq), "path": slashes(&r.path), "offset": r.offset, "space": color.and_then(|c| c.movies.get(&r.path))})).collect::<Vec<_>>(),
    });
    // JSON is a valid ES3 literal once everything outside ASCII is escaped.
    let text: String = data.to_string().chars().flat_map(escape).collect();
    Ok(format!("// Made by VFX Conform Manager. In After Effects: File > Scripts > Run Script File.\nvar VCM_DATA = {text};\n{BUILDER}"))
}

fn escape(c: char) -> Vec<char> {
    if c.is_ascii() {
        return vec![c];
    }
    let mut units = [0u16; 2];
    c.encode_utf16(&mut units).iter().flat_map(|u| format!("\\u{u:04x}").chars().collect::<Vec<_>>()).collect()
}

/// ExtendScript opens `D:/x/y` on Windows; a backslash would need escaping twice.
fn slashes(path: &str) -> String {
    if path.contains(":\\") || path.starts_with("\\\\") { path.replace('\\', "/") } else { path.into() }
}

fn nested_first(edit: &Edit, seq: usize, order: &mut Vec<usize>, depth: usize) -> Result<()> {
    if depth > 24 {
        return Err("sequences are nested in each other".into());
    }
    for (_, c) in edit.sequences[seq].clips() {
        if let MediaKind::Nested(n) = edit.media[c.media].kind
            && !order.contains(&n)
        {
            if n >= edit.sequences.len() {
                return Err(format!("the nested sequence \"{}\" is not in the file", c.name));
            }
            nested_first(edit, n, order, depth + 1)?;
        }
    }
    if !order.contains(&seq) {
        order.push(seq);
    }
    Ok(())
}

fn item(edit: &Edit, media: usize, s: &Sequence, color: Option<&AeColor>) -> Value {
    let m = &edit.media[media];
    let name: String = m.path.as_deref().map(file_name).filter(|n| !n.is_empty()).unwrap_or(&m.name).chars().take(200).collect();
    match &m.kind {
        MediaKind::Nested(_) => return json!({"kind": "comp", "name": name}),
        MediaKind::Black => return json!({"kind": "solid", "name": name, "color": [0, 0, 0]}),
        MediaKind::Color(c) => return json!({"kind": "solid", "name": name, "color": [c[0], c[1], c[2]], "space": color.map(|c| &c.as_is)}),
        _ => {}
    }
    // A placeholder has to be long enough for every use of the file.
    let needed = edit.sequences.iter().flat_map(|q| q.clips().map(move |(_, c)| (q.rate, c))).filter(|(_, c)| c.media == media).map(|(r, c)| c.src_in.unwrap_or(Tick::ZERO) + c.span(r)).max().unwrap_or(Tick::ZERO);
    let rate = m.link.as_ref().and_then(|l| l.probe.rate).or(m.rate).unwrap_or(s.rate);
    let length = m.duration.unwrap_or(Tick::ZERO).max(needed) + rate.frame_duration();
    let (w, h) = m.link.as_ref().map(|l| (l.probe.width, l.probe.height)).filter(|x| x.0 > 0).or(m.size).unwrap_or((s.width, s.height));
    let mut v = json!({
        "kind": if m.link.is_some() { "file" } else { "offline" },
        "name": name, "width": w.clamp(4, 30000), "height": h.clamp(4, 30000), "num": rate.num, "den": rate.den,
        "seconds": length.seconds().clamp(0.1, 10800.0), "still": m.still, "comment": "vcm",
        "space": color.map(|c| m.link.as_ref().and_then(|l| c.files.get(&l.path)).unwrap_or(&c.as_is)),
    });
    if let Some(l) = &m.link {
        v["path"] = json!(slashes(&l.path));
        v["sequence"] = json!(l.sequence);
    } else if let Some(p) = &m.path {
        v["comment"] = json!(format!("vcm offline: {p}"));
    }
    v
}

fn layer(edit: &Edit, s: &Sequence, c: &Clip, item: usize, track_on: bool) -> Value {
    let m = &edit.media[c.media];
    let src = c.src_in.unwrap_or(Tick::ZERO);
    let file_rate = m.link.as_ref().and_then(|l| l.probe.rate).or(m.rate).unwrap_or(s.rate);
    let mut v = json!({
        "item": item, "name": c.shot.as_deref().unwrap_or(&c.name), "inFrame": c.rec_in, "outFrame": c.rec_out,
        "enabled": c.enabled && track_on, "fit": c.fit,
        "comment": match c.src_tc { Some(tc) => format!("vcm {} src {}", c.name, timecode(tc, s.rate, s.drop)), None => format!("vcm {}", c.name) },
        "markers": markers(c),
    });
    if let Some(b) = c.motion.blend.as_ref().filter(|b| BLENDS.contains(&b.as_str())) {
        v["blend"] = json!(match b.as_str() { "softlight" => "SOFT_LIGHT".into(), "hardlight" => "HARD_LIGHT".into(), b => b.to_uppercase() });
    }
    if c.is_retimed() && !m.still {
        v["remap"] = json!(remap(c, s.rate, file_rate));
    } else {
        v["startFrame"] = json!(round(c.rec_in as f64 - src.seconds() * s.rate.as_f64()));
    }
    let keys = |a: &Anim, scale: f64| -> Value {
        if a.keys.is_empty() {
            return json!([[0, a.value[0] * scale, a.value[1] * scale]]);
        }
        json!(a.keys.iter().map(|(t, k)| json!([round(comp_frame(c, *t, s.rate)), k[0] * scale, k[1] * scale])).collect::<Vec<_>>())
    };
    for (name, a) in [("position", &c.motion.position), ("anchor", &c.motion.anchor), ("scale", &c.motion.scale), ("rotation", &c.motion.rotation), ("opacity", &c.motion.opacity)] {
        if let Some(a) = a {
            v[name] = keys(a, 1.0);
        }
    }
    if c.fade_in > 0 || c.fade_out > 0 {
        let mut k = Vec::new();
        if c.fade_in > 0 {
            k.extend([json!([c.rec_in, 0, 0]), json!([c.rec_in + c.fade_in, 100, 100])]);
        }
        if c.fade_out > 0 {
            k.extend([json!([(c.rec_out - c.fade_out).max(c.rec_in + c.fade_in), 100, 100]), json!([c.rec_out, 0, 0])]);
        }
        v["opacity"] = json!(k);
    }
    v
}

fn round(v: f64) -> f64 {
    (v * 1e6).round() / 1e6
}

/// Comp frame at which the clip shows media time `t`.
pub(crate) fn comp_frame(c: &Clip, t: Tick, rate: FrameRate) -> f64 {
    let n = (t - c.src_in.unwrap_or(Tick::ZERO)).seconds() * rate.as_f64() / c.speed;
    if c.reverse { c.rec_out as f64 - n } else { c.rec_in as f64 + n }
}

/// Time remap keys: comp frame, source seconds. The values sit a hair inside the source frame, so
/// rounding can never show the one before.
fn remap(c: &Clip, rate: FrameRate, file_rate: FrameRate) -> Vec<(i64, f64)> {
    let inside = 0.01 / file_rate.as_f64();
    let at = |f: i64| c.source_at(f, rate).unwrap_or(Tick::ZERO).seconds().max(0.0) + inside;
    if c.hold || c.len() < 2 { vec![(c.rec_in, at(c.rec_in))] } else { vec![(c.rec_in, at(c.rec_in)), (c.rec_out - 1, at(c.rec_out - 1))] }
}

fn markers(c: &Clip) -> Vec<String> {
    let mut out: Vec<String> = c.effects.iter().map(|e| format!("Effect left out: {}", if e.is_empty() { "unnamed" } else { e })).collect();
    if c.ramp {
        out.push("Speed ramp: rebuilt as a constant speed, check it against the reference".into());
    }
    if let Some(t) = c.transition.as_ref().filter(|t| !t.contains("Dissolve")) {
        out.push(format!("Transition was {t}, built as a dissolve"));
    }
    out
}
