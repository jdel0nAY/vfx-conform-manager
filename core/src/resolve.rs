//! The Resolve side of a handoff: a Lua script that imports the XML into the open project and reads
//! the timeline back, so a clip that moved is named at once. Lua, because both the free and the paid
//! Resolve run it without anything to install.
use crate::model::*;
use crate::write::file_label;

const SCRIPT: &str = include_str!("../../adapters/resolve/import_timeline.lua");

/// The script for sequences and where each one's XML lies: sequence, title, path. `file` is the script itself.
pub fn script(edit: &Edit, all: &[(usize, String, String)], file: &str) -> String {
    let mut data = String::from("local TIMELINES = {\n");
    for (seq, title, xml) in all {
        let s = &edit.sequences[*seq];
        data += &format!("  {{ title = {}, xml = {}, fps = {}, width = {}, height = {}, clips = {{\n", lua(title), lua(xml), lua(&rate(s)), s.width, s.height);
        let open = crate::prep::opened(edit, *seq);
        for (ti, t) in s.tracks.iter().enumerate() {
            for (i, c) in t.clips.iter().enumerate().filter(|(_, c)| !matches!(edit.media[c.media].kind, MediaKind::Generator(_))) {
                // As in the XML: clips meet at the cut and the dissolve lies over it.
                let from = if c.fade_in > 0 { c.cut } else { c.rec_in };
                let to = t.clips.get(i + 1).filter(|n| n.fade_in > 0 && n.rec_in < c.rec_out).map_or(c.rec_out, |n| n.cut);
                data += &format!("    {{ track = {}, from = {}, frames = {}, file = {}, name = {} }},\n", ti + 1, from + s.start_tc, to - from, edit.media[c.media].link.is_some(), lua(&file_label(edit, c)));
                // Resolve may open a nest: then its clips have to be there.
                if matches!(edit.media[c.media].kind, MediaKind::Nested(_)) {
                    let inside: Vec<String> = open.clips().filter(|(_, o)| o.enabled && o.rec_in >= from && o.rec_out <= to && !matches!(edit.media[o.media].kind, MediaKind::Nested(_)) && !s.clips().any(|(_, q)| (q.rec_in, q.rec_out, q.media) == (o.rec_in, o.rec_out, o.media))).map(|(_, o)| format!("{{ {}, {} }}", o.cut + s.start_tc, o.rec_out - o.cut)).collect();
                    if !inside.is_empty() {
                        data.truncate(data.len() - " },\n".len());
                        data += &format!(", inside = {{ {} }} }},\n", inside.join(", "));
                    }
                }
            }
        }
        data += "  } },\n";
    }
    format!("-- Made by VFX Conform Manager. In Resolve, with a project open: Workspace > Console, pick Lua, then run\n--   dofile([[{file}]])\n{data}}}\n{SCRIPT}")
}

/// The way Resolve writes a frame rate in its settings.
fn rate(s: &Sequence) -> String {
    let v = format!("{:.3}", s.rate.as_f64());
    v.trim_end_matches('0').trim_end_matches('.').into()
}

fn lua(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            c if c.is_control() => out += &format!("\\{:03}", c as u32),
            c => out.push(c),
        }
    }
    out + "\""
}
