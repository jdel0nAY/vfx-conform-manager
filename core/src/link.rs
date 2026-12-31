//! Find the footage of an edit in a folder. A match is used only when it is the only one that fits;
//! two possible files are reported, never guessed.
use crate::Result;
use crate::media::{is_image, numbered, same_count};
use crate::model::*;
use craft_timeline::Tick;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default)]
pub struct LinkReport {
    pub linked: Vec<(String, String)>,
    pub missing: Vec<String>,
    /// Several files fit: the name, and every candidate.
    pub ambiguous: Vec<(String, Vec<String>)>,
    pub notes: Vec<String>,
}

const MOVIES: [&str; 14] = ["mov", "mp4", "mxf", "avi", "mkv", "m4v", "mts", "m2ts", "mpg", "webm", "r3d", "braw", "ari", "arx"];

pub(crate) struct Found {
    pub path: String,
    /// File name in lower case; for a sequence, the part before the number.
    name: String,
    pub sequence: bool,
    /// Every numbered file of a sequence.
    pub files: Vec<String>,
}

pub(crate) fn scan(root: &Path) -> Result<Vec<Found>> {
    let mut dirs = vec![(root.to_path_buf(), 0)];
    let mut found = Vec::new();
    while let Some((dir, depth)) = dirs.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            if depth == 0 {
                return Err(format!("cannot open the folder {}", dir.display()));
            }
            continue;
        };
        let mut sequences: BTreeMap<(String, usize, String), Vec<PathBuf>> = BTreeMap::new();
        for e in entries.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                if depth < 16 {
                    dirs.push((p, depth + 1));
                }
                continue;
            }
            let ext = name.rsplit('.').next().unwrap_or("").to_lowercase();
            if is_image(&name) {
                match numbered(&name) {
                    Some((h, d, t)) => sequences.entry((h, d.len(), t)).or_default().push(p),
                    None => found.push(Found { path: p.to_string_lossy().into_owned(), name: name.to_lowercase(), sequence: false, files: Vec::new() }),
                }
            } else if MOVIES.contains(&ext.as_str()) {
                found.push(Found { path: p.to_string_lossy().into_owned(), name: name.to_lowercase(), sequence: false, files: Vec::new() });
            }
        }
        for ((head, _, _), mut files) in sequences {
            files.sort();
            let single = files.len() == 1;
            let first = files[0].to_string_lossy().into_owned();
            let name = if single { file_name(&first).to_lowercase() } else { head.to_lowercase() };
            found.push(Found { path: first, name, sequence: !single, files: files.iter().map(|f| f.to_string_lossy().into_owned()).collect() });
        }
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(found)
}

fn names(m: &Media) -> Vec<String> {
    m.path.iter().map(|p| file_name(p).to_lowercase()).chain([m.name.to_lowercase()]).filter(|n| !n.is_empty()).collect()
}

/// `name.[0101-0200].exr`, as Resolve and Hiero write it, is `name.0101.exr`.
fn first_of_range(n: &str) -> String {
    match (n.find('['), n.find(']')) {
        (Some(a), Some(b)) if a < b => format!("{}{}{}", &n[..a], n[a + 1..b].split('-').next().unwrap_or(""), &n[b + 1..]),
        _ => n.into(),
    }
}

/// `a001c003`, `a001_c003`: a letter, digits, then a `c` and digits.
fn camera_reel(n: &str) -> bool {
    let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    n.is_ascii() && n.len() > 1 && n.as_bytes()[0].is_ascii_alphabetic() && n[1..].split_once('c').is_some_and(|(a, b)| digits(a.trim_end_matches('_')) && digits(b))
}

/// The files that could be `m`, from the surest rule that finds any.
fn candidates<'a>(m: &Media, files: &'a [Found]) -> Vec<&'a Found> {
    let names = names(m);
    let sequence_head = |n: &str| {
        let n = first_of_range(&n.replace("%04d", "0001").replace("####", "0001"));
        if is_image(&n) { numbered(&n).map(|x| x.0) } else { None }
    };
    let rules: [&dyn Fn(&Found) -> bool; 4] = [
        &|f| names.iter().any(|n| if f.sequence { sequence_head(n).as_deref() == Some(&f.name) } else { *n == f.name }),
        &|f| names.iter().any(|n| !f.sequence && (stem(n) == stem(&f.name) || *n == stem(&f.name))),
        &|f| names.iter().any(|n| f.sequence && f.name.trim_end_matches(['.', '_', '-']) == n.trim_end_matches(['.', '_', '-'])),
        // A camera reel: `A001C003` is `A001C003_250412_R1AB.mov`.
        &|f| {
            m.reel.iter().map(|r| r.to_lowercase()).chain(names.iter().map(|n| stem(n).to_string()).filter(|n| camera_reel(n))).filter(|r| r.len() >= 6).any(|r| {
                f.name.strip_prefix(r.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with(|c: char| !c.is_alphanumeric()) || (r.len() == 8 && m.reel.as_ref().is_some_and(|x| x.len() == 8)))
            })
        },
    ];
    rules.iter().map(|rule| files.iter().filter(|f| rule(f)).collect::<Vec<_>>()).find(|v| !v.is_empty()).unwrap_or_default()
}

/// Link every file of `edit`. `place` is a folder, or any file in it.
pub fn link(edit: &mut Edit, place: &Path, probe: &dyn Fn(&str) -> Result<Probe>) -> Result<LinkReport> {
    let root = if place.is_file() { place.parent().unwrap_or(place) } else { place };
    let files = scan(root)?;
    let mut report = LinkReport::default();
    let mut layers: std::collections::BTreeMap<String, usize> = Default::default();
    'media: for i in 0..edit.media.len() {
        if !edit.media[i].is_file() || !used(edit, i) {
            continue;
        }
        let label = edit.media[i].path.as_deref().map(file_name).unwrap_or(&edit.media[i].name).to_string();
        let mut fits: Vec<(&Found, Probe)> = Vec::new();
        // A numbered picture named in the edit can be one still or the start of a sequence.
        let mut shift = 0;
        let mut exact: Option<Found> = None;
        for f in candidates(&edit.media[i], &files) {
            if f.sequence {
                let wanted = names(&edit.media[i]).into_iter().find(|n| is_image(n));
                let named = wanted.as_deref().map(first_of_range).and_then(|n| numbered(&n));
                let number = |p: &str| numbered(p).and_then(|x| x.1.parse::<i64>().ok());
                let pattern = wanted.as_deref().is_some_and(|n| n.contains('['));
                if let (Some(want), Some(first)) = (named.and_then(|x| x.1.parse::<i64>().ok()), number(&f.path)) {
                    let file = f.files.iter().find(|p| number(p) == Some(want));
                    let after = f.files.last().and_then(|p| number(p)).unwrap_or(first) - want + 1;
                    let enough = frames_used(edit, i) <= after;
                    match file {
                        Some(p) if edit.media[i].still => {
                            exact = Some(Found { path: p.clone(), name: file_name(p).to_lowercase(), sequence: false, files: Vec::new() });
                            break;
                        }
                        Some(p) if !pattern && !enough && !edit.media[i].sequence => {
                            report.ambiguous.push((label.clone(), vec![format!("{p} (one still)"), format!("{} (the sequence it is part of)", f.path)]));
                            continue 'media;
                        }
                        _ => shift = want - first,
                    }
                }
            }
            match probe(&f.path) {
                Ok(mut p) => {
                    if f.sequence {
                        // To the last number: pictures nobody rendered keep their place.
                        p.frames = places(&f.files).last().map(|n| n + 1);
                        p.rate = edit.media[i].rate.or(Some(edit.sequences[0].rate));
                        // A list with only timecodes may count by file number.
                        if edit.sequences.iter().flat_map(|s| s.clips()).any(|(_, c)| c.media == i && c.src_in.is_none()) {
                            p.start_tc = p.start_tc.or_else(|| numbered(&f.path).and_then(|n| n.1.parse().ok()));
                        }
                    }
                    fits.push((f, p));
                }
                Err(e) => report.notes.push(e),
            }
        }
        if let Some(f) = &exact {
            fits.clear();
            match probe(&f.path) {
                Ok(p) => fits.push((f, p)),
                Err(e) => report.notes.push(e),
            }
        }
        if fits.len() > 1 {
            // The same name twice: the timecode may still tell them apart.
            let covering: Vec<_> = fits.iter().filter(|(_, p)| covers(edit, i, p)).cloned().collect();
            if covering.len() == 1 {
                fits = covering;
            }
        }
        if fits.len() > 1 {
            // Or the folders: one file sits below this folder just as the edit says.
            let deepest = fits.iter().filter_map(|(f, _)| same_place(&edit.media[i], root, &f.path)).max();
            if deepest.is_some() {
                fits.retain(|(f, _)| same_place(&edit.media[i], root, &f.path) == deepest);
            }
        }
        match fits.len() {
            0 => report.missing.push(label),
            1 => {
                let (f, p) = fits.remove(0);
                place_source(edit, i, &p, &label, shift, &mut report.notes);
                report.notes.extend(holes(edit, i, f, &p, &label));
                report.linked.push((label, f.path.clone()));
                if !p.layer.is_empty() {
                    *layers.entry(p.layer.clone()).or_default() += 1;
                }
                edit.media[i].link = Some(Linked { path: f.path.clone(), sequence: f.sequence, probe: p });
            }
            _ => report.ambiguous.push((label, fits.iter().map(|(f, _)| f.path.clone()).collect())),
        }
    }
    report.notes.extend(layers.iter().map(|(layer, n)| format!("{n} EXR file(s) with layers: movies and the viewer show {layer}, check that the other app shows the same one")));
    Ok(report)
}

/// How many folders below `root` lead to `path`, when the edit's own path ends in the same ones.
fn same_place(m: &Media, root: &Path, path: &str) -> Option<usize> {
    let folders = |p: &str| p.to_lowercase().replace('\\', "/").rsplit_once('/').map(|x| x.0.split('/').map(String::from).collect::<Vec<_>>()).unwrap_or_default();
    let (named, below) = (folders(m.path.as_deref()?), folders(&Path::new(path).strip_prefix(root).ok()?.to_string_lossy()));
    (!below.is_empty() && named.ends_with(&below)).then_some(below.len())
}

/// How many source frames the edit needs from a file, counted from its first frame.
fn frames_used(edit: &Edit, media: usize) -> i64 {
    let of = |s: &Sequence, c: &Clip| {
        let from = if c.src_in.is_some() { c.src_in.unwrap_or_default() } else { Tick::ZERO };
        s.rate.frame_at(from + c.span(s.rate))
    };
    edit.sequences.iter().flat_map(|s| s.clips().map(move |(_, c)| (s, c))).filter(|(_, c)| c.media == media).map(|(s, c)| of(s, c)).max().unwrap_or(0)
}

/// Where each file of a sequence stands, counted from the first.
fn places(files: &[String]) -> Vec<i64> {
    let number = |p: &String| numbered(p).and_then(|x| x.1.parse::<i64>().ok());
    let first = files.first().and_then(number).unwrap_or(0);
    files.iter().filter_map(number).map(|n| n - first).collect()
}

/// Shots that use pictures missing inside a sequence, such as frames nobody rendered.
fn holes(edit: &Edit, media: usize, f: &Found, p: &Probe, label: &str) -> Option<String> {
    let (rate, there) = (p.rate?, places(&f.files));
    let last = *there.last().filter(|n| f.sequence && **n >= there.len() as i64)?;
    let mut gone = std::collections::BTreeSet::new();
    let mut shots = 0;
    for s in &edit.sequences {
        for (_, c) in s.clips().filter(|(_, c)| c.media == media) {
            let Some(from) = c.src_in else { continue };
            let a = rate.frame_at(from).max(0);
            let b = rate.frame_at(Tick((from + c.span(s.rate)).0 - 1)).clamp(a, last);
            let missing: Vec<i64> = (a..=b).filter(|n| there.binary_search(n).is_err()).collect();
            shots += usize::from(!missing.is_empty());
            gone.extend(missing);
        }
    }
    let first = numbered(&f.path)?.1.parse::<i64>().ok()?;
    let mut runs: Vec<(i64, i64)> = Vec::new();
    for n in gone.iter().map(|n| n + first) {
        match runs.last_mut() {
            Some(r) if r.1 + 1 == n => r.1 = n,
            _ => runs.push((n, n)),
        }
    }
    let list: Vec<String> = runs.iter().take(8).map(|(a, b)| if a == b { a.to_string() } else { format!("{a}-{b}") }).collect();
    (shots > 0).then(|| format!("{label}: {shots} shot(s) use {} picture(s) missing from this sequence, black in movies: {}{}", gone.len(), list.join(" "), if runs.len() > 8 { " ..." } else { "" }))
}

fn used(edit: &Edit, media: usize) -> bool {
    edit.sequences.iter().flat_map(|s| s.clips()).any(|(_, c)| c.media == media)
}

/// Whether the file's timecode covers every range the edit uses from it.
fn covers(edit: &Edit, media: usize, p: &Probe) -> bool {
    let (Some(start), Some(frames), Some(rate)) = (p.start_tc, p.frames, p.rate) else { return false };
    edit.sequences.iter().all(|s| {
        s.clips().filter(|(_, c)| c.media == media).all(|(_, c)| {
            let len = rate.frame_at(c.span(s.rate));
            same_count(s.rate, rate) && c.src_tc.is_some_and(|tc| tc >= start && tc + len <= start + frames)
        })
    })
}

/// Turn the edit's source positions into times in this file.
fn place_source(edit: &mut Edit, media: usize, p: &Probe, label: &str, named_shift: i64, notes: &mut Vec<String>) {
    let m = &edit.media[media];
    if m.still || (p.frames.is_some_and(|f| f <= 1)) {
        edit.media[media].still = true;
        for c in edit.sequences.iter_mut().flat_map(|s| &mut s.tracks).flat_map(|t| &mut t.clips).filter(|c| c.media == media) {
            c.src_in = Some(Tick::ZERO);
        }
        return;
    }
    let (told_start, told_rate) = (m.start_tc, m.rate);
    let Some(rate) = p.rate else { return };
    if told_rate.is_some_and(|r| (r.as_f64() - rate.as_f64()).abs() > 0.01) {
        notes.push(format!("{label}: the edit says {:.3} fps, the file is {:.3} fps", told_rate.map(|r| r.as_f64()).unwrap_or(0.0), rate.as_f64()));
    }
    let end = p.frames.map(|f| rate.tick_of(f));
    let mut past_end = 0;
    let mut shifted = None;
    for s in &mut edit.sequences {
        let seq_rate = s.rate;
        for c in s.tracks.iter_mut().flat_map(|t| &mut t.clips).filter(|c| c.media == media) {
            let was = c.clone();
            let fits = |t: Tick, c: &Clip| t >= Tick::ZERO && end.is_none_or(|e| t + c.span(seq_rate) <= e + rate.frame_duration());
            match c.src_in {
                Some(t) if named_shift != 0 && (told_start.is_none() || p.start_tc.is_none()) => {
                    // The edit counts from the file it names; the folder starts at another number.
                    c.src_in = Some(if named_shift > 0 { t + rate.tick_of(named_shift) } else { t - rate.tick_of(-named_shift) });
                    shifted = Some(-named_shift);
                }
                Some(t) => {
                    if let (Some(a), Some(b)) = (told_start, p.start_tc)
                        && a != b
                    {
                        // Another trim of the same file: follow the timecode, if it leads inside the file.
                        let moved = t + told_rate.unwrap_or(rate).tick_of(a) - rate.tick_of(b);
                        if fits(moved, c) {
                            c.src_in = Some(moved);
                            shifted = Some(b - a);
                        } else {
                            notes.push(format!("{label}: starts at another timecode than the edit says, and that timecode is not in the file; the position in the file was kept. Check {}", c.name));
                        }
                    }
                }
                None => {
                    let Some(tc) = c.src_tc else { continue };
                    let start = p.start_tc.unwrap_or(0);
                    let frames = tc * nominal(rate) / nominal(seq_rate).max(1) - start;
                    c.src_in = Some(if frames < 0 { Tick(-rate.tick_of(-frames).0) } else { rate.tick_of(frames) });
                    if !same_count(seq_rate, rate) {
                        notes.push(format!("{label}: {:.3} fps in a {:.3} fps list; the source timecode was converted. Check {}", rate.as_f64(), seq_rate.as_f64(), c.name));
                    }
                }
            }
            if was.src_in.is_some() && c.src_in != was.src_in {
                crate::swap::follow(c, &was, seq_rate);
            }
            if c.src_in.is_some_and(|t| !fits(t, c)) {
                past_end += 1;
            }
        }
    }
    if let Some(n) = shifted {
        notes.push(format!("{label}: starts {n} frames away from what the edit says (a trimmed copy?); followed the timecode"));
    }
    if past_end > 0 {
        notes.push(format!("{label}: {past_end} shot(s) use frames this file does not have"));
    }
}

/// Give every clip a source time. Files that are not linked and known only by timecode start at the
/// earliest frame the edit uses.
pub fn settle_offline(edit: &mut Edit) -> Vec<String> {
    let mut notes = Vec::new();
    for i in 0..edit.media.len() {
        let clips = || edit.sequences.iter().flat_map(|s| s.clips().map(move |(_, c)| (s.rate, c))).filter(|(_, c)| c.media == i && c.src_in.is_none());
        let Some(base) = clips().filter_map(|(_, c)| c.src_tc).min() else { continue };
        let rate = clips().map(|x| x.0).next().unwrap_or_default();
        for c in edit.sequences.iter_mut().flat_map(|s| &mut s.tracks).flat_map(|t| &mut t.clips).filter(|c| c.media == i && c.src_in.is_none()) {
            c.src_in = Some(rate.tick_of(c.src_tc.unwrap_or(base) - base));
        }
        let m = &mut edit.media[i];
        m.start_tc = Some(base);
        m.rate.get_or_insert(rate);
        notes.push(format!("{}: offline, and the edit gives only a timecode; the placeholder starts at the first frame used", m.name));
    }
    for c in edit.sequences.iter_mut().flat_map(|s| &mut s.tracks).flat_map(|t| &mut t.clips) {
        c.src_in.get_or_insert(Tick::ZERO);
    }
    notes
}
