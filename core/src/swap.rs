//! New files over the edit: VFX renders, comps and graded shots take the place of the plates, and the
//! cut stays. A file is chosen by itself only when it is the only one that fits.
use crate::Result;
use crate::ae::comp_frame;
use crate::link::{Found, scan};
use crate::media::{numbered, same_count};
use crate::model::*;
use crate::preflight::{Flag, Level, fps};
use crate::write::start_of;
use craft_timeline::{FrameRate, Tick};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// One movie or numbered sequence in the folders of new shots.
#[derive(Clone, Debug)]
pub struct Render {
    pub path: String,
    /// File name, without the frame number of a sequence.
    pub label: String,
    /// The parts of the name, without its version.
    words: Vec<String>,
    pub version: Option<u32>,
    pub sequence: bool,
    /// Number on the first file of a sequence.
    first: Option<i64>,
    /// Files missing inside a sequence.
    gaps: i64,
    /// Position of its folder; later folders go over earlier ones.
    pub folder: usize,
    pub probe: Probe,
    /// Its timecode is one that other files have too, so it says nothing.
    common_tc: bool,
}

impl Render {
    /// A movie.
    pub fn new(path: &str, folder: usize, probe: Probe) -> Render {
        let label = file_name(path).to_string();
        let (words, version) = words(stem(&label));
        Render { path: path.into(), label, words, version, sequence: false, first: None, gaps: 0, folder, probe, common_tc: false }
    }
    fn of(f: &Found, folder: usize, probe: Probe) -> Render {
        let mut r = Render::new(&f.path, folder, probe);
        let number = |p: &String| numbered(p).and_then(|x| x.1.parse::<i64>().ok());
        if let (true, Some((head, _, tail)), Some(a), Some(b)) = (f.sequence, numbered(&f.path), f.files.first().and_then(number), f.files.last().and_then(number)) {
            let head = file_name(&head).trim_end_matches(['.', '_', '-']);
            (r.words, r.version) = words(head);
            r.label = format!("{head}{tail}");
            (r.sequence, r.first, r.gaps) = (true, Some(a), b - a + 1 - f.files.len() as i64);
            r.probe.frames = Some(b - a + 1);
            // Pictures have no frame rate of their own.
            (r.probe.rate, r.probe.start_tc) = (None, None);
        }
        r
    }
    pub fn frames(&self) -> i64 {
        self.probe.frames.unwrap_or(0)
    }
    /// Whether `name` is a whole part of this file's name: `SH010` is in `job_SH_010_comp`, not in `SH0100`.
    fn has(&self, name: &str) -> bool {
        (0..self.words.len()).any(|a| {
            let mut run = String::new();
            self.words[a..].iter().any(|w| {
                run += w;
                run == name
            })
        })
    }
}

/// `SH010_comp_v003` is `sh010`, `comp` and 3.
fn words(name: &str) -> (Vec<String>, Option<u32>) {
    let mut w: Vec<String> = name.split(|c: char| !c.is_alphanumeric()).filter(|t| !t.is_empty()).map(str::to_lowercase).collect();
    let number = |t: &String| t.strip_prefix('v').and_then(|n| n.parse().ok());
    let version = w.iter().rposition(|t| number(t).is_some()).and_then(|i| number(&w.remove(i)));
    (w, version)
}

/// Letters and digits only; a name without a digit, like `shot`, could be anything.
fn key(name: &str) -> Option<String> {
    let k: String = name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
    (k.len() > 2 && k.contains(|c: char| c.is_ascii_digit())).then_some(k)
}

/// Everything usable in the folders, and what could not be read.
pub fn find(folders: &[PathBuf], probe: &(dyn Fn(&str) -> Result<Probe> + Sync), tick: &dyn Fn(i64, i64) -> bool) -> Result<(Vec<Render>, Vec<String>)> {
    let mut files = Vec::new();
    for (n, f) in folders.iter().enumerate() {
        files.extend(scan(f)?.into_iter().map(|x| (n, x)));
    }
    let (next, stop, out) = (AtomicUsize::new(0), AtomicBool::new(false), Mutex::new(Vec::new()));
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..6)
            .map(|_| {
                scope.spawn(|| {
                    while !stop.load(Ordering::Relaxed) {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some((n, f)) = files.get(i) else { break };
                        let r = probe(&f.path).and_then(|p| if p.width > 0 { Ok(Render::of(f, *n, p)) } else { Err(format!("{} has no picture", f.path)) });
                        if let Ok(mut o) = out.lock() {
                            o.push((i, r));
                        }
                    }
                })
            })
            .collect();
        while !workers.iter().all(|w| w.is_finished()) {
            if !tick(next.load(Ordering::Relaxed).min(files.len()) as i64, files.len() as i64) {
                stop.store(true, Ordering::Relaxed);
            }
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
    });
    if stop.load(Ordering::Relaxed) {
        return Err(crate::job::STOPPED.into());
    }
    let mut all = out.into_inner().map_err(|_| "reading the new shots failed")?;
    all.sort_by_key(|x| x.0);
    let (mut renders, mut notes) = (Vec::new(), Vec::new());
    all.into_iter().for_each(|(_, r)| match r {
        Ok(r) => renders.push(r),
        Err(e) => notes.push(e),
    });
    sort_out(&mut renders);
    Ok((renders, notes))
}

/// Mark timecodes that say nothing: programs write the same one on every file when nobody set it.
pub fn sort_out(renders: &mut [Render]) {
    let tc: Vec<_> = renders.iter().map(|r| (r.probe.start_tc.or(r.first), r.words.clone())).collect();
    for r in renders {
        let own = r.probe.start_tc.or(r.first);
        r.common_tc = own.is_some() && tc.iter().any(|(t, w)| *t == own && *w != r.words);
    }
}

/// How a file sits under a clip.
#[derive(Clone, Debug, PartialEq)]
pub struct Fit {
    pub src_in: Tick,
    pub rate: FrameRate,
    /// The speed change is already in the file.
    pub baked: bool,
    /// False when the place in the file is an assumption.
    pub sure: bool,
    /// What to tell about it.
    pub note: Option<(Level, String)>,
}

/// Which frames of `r` the clip shows. `handles` is what a delivery usually has.
pub fn fit(edit: &Edit, seq: usize, c: &Clip, r: &Render, handles: i64) -> Fit {
    let s = &edit.sequences[seq];
    let m = &edit.media[c.media];
    let plate = start_of(m);
    let plate_rate = plate.map(|p| p.1).or(m.link.as_ref().and_then(|l| l.probe.rate)).or(m.rate).unwrap_or(s.rate);
    let old = c.src_in.unwrap_or(Tick::ZERO);
    let (len, total) = (c.len(), r.frames());
    // Plate frames the clip runs through.
    let used = plate_rate.frame_at(c.span(s.rate)).max(1);
    // A movie has its own rate, pictures take the one that fits.
    let counts = |rate: FrameRate| r.probe.rate.is_none_or(|own| same_count(own, rate));
    let made = |frame: i64, rate: FrameRate, baked: bool, sure: bool, note| {
        let rate = r.probe.rate.unwrap_or(rate);
        Fit { src_in: rate.tick_of(frame.max(0)), rate, baked: baked && c.is_retimed(), sure, note }
    };
    if total <= 1 {
        return made(0, s.rate, true, true, None);
    }
    if let Some(tc) = r.probe.start_tc.or(r.first).filter(|_| !r.common_tc) {
        let from = plate.map(|p| p.0 + plate_rate.frame_at(old) - tc);
        if let Some(from) = from.filter(|f| counts(plate_rate) && *f >= 0 && f + used <= total) {
            return made(from, plate_rate, false, true, None);
        }
        let from = s.start_tc + c.rec_in - tc;
        if counts(s.rate) && from >= 0 && from + len <= total {
            return made(from, s.rate, true, true, None);
        }
    }
    let whole = m.link.as_ref().and_then(|l| l.probe.frames).or_else(|| Some(m.rate?.frame_at(m.duration?)));
    if m.is_file() && whole == Some(total) && counts(plate_rate) && total > used {
        return made(plate_rate.frame_at(old), plate_rate, false, true, None);
    }
    // By length: as long as the piece of plate, or as long as the shot in the cut.
    let mut ways = vec![(used, plate_rate, false), (len, s.rate, true)];
    if !m.is_file() || c.hold {
        ways.remove(0);
    }
    ways.retain(|w| counts(w.1));
    if let Some(w) = ways.iter().find(|w| w.0 == total) {
        return made(0, w.1, w.2, true, None);
    }
    let two = ways.len() == 2 && ways[0].0 != ways[1].0;
    let speed = if two { ". The shot has a speed change, and the length does not say whether it is in the file" } else { "" };
    if let Some(w) = ways.iter().find(|w| w.0 + 2 * handles == total) {
        return made(handles, w.1, w.2, false, Some((Level::WillChange, format!("Placed by its length: {handles} extra frames taken at each end"))));
    }
    if let Some(w) = ways.iter().find(|w| w.0 < total && (total - w.0) % 2 == 0) {
        let h = (total - w.0) / 2;
        return made(h, w.1, w.2, false, Some((if two { Level::Risky } else { Level::WillChange }, format!("Placed by its length: {h} extra frames taken at each end{speed}"))));
    }
    let Some(w) = ways.iter().find(|w| w.0 < total).or(ways.last()) else {
        let own = r.probe.rate.unwrap_or(s.rate);
        return made(0, own, true, false, Some((Level::Risky, format!("The new file runs at {}, the edit at {}; placed from its first frame", fps(own), fps(s.rate)))));
    };
    if w.0 > total {
        made(0, w.1, w.2, false, Some((Level::Risky, format!("The new file has {total} frames, the shot needs {}", w.0))))
    } else {
        made((total - w.0) / 2, w.1, w.2, false, Some((Level::Risky, format!("The new file has {} frames too many, which is not the same handle at each end", total - w.0))))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Choice {
    Nothing,
    This(usize),
    /// These could be it; only a person can tell.
    Ask(Vec<usize>),
}

/// The file for this clip, by name.
pub fn choose(edit: &Edit, seq: usize, c: &Clip, renders: &[Render], handles: i64) -> Choice {
    let m = &edit.media[c.media];
    if !m.is_file() {
        return Choice::Nothing;
    }
    let own = m.link.as_ref().map(|l| l.path.as_str());
    let plate: Vec<String> = [m.path.as_deref().map(file_name).map(stem), Some(stem(&m.name)), c.reel.as_deref()].into_iter().flatten().filter_map(key).collect();
    let mut shot: Vec<String> = [c.shot.as_deref(), Some(stem(&c.name)), c.name.split_whitespace().next()].into_iter().flatten().filter_map(key).collect();
    shot.retain(|k| !plate.contains(k));
    // Other shots from the same plate.
    let others: Vec<&Clip> = edit.sequences[seq].clips().map(|(_, o)| o).filter(|o| o.media == c.media && (o.rec_in, o.rec_out) != (c.rec_in, c.rec_out)).collect();
    let belongs = |c: &Clip, i: usize| fit(edit, seq, c, &renders[i], handles).sure;
    let folders = renders.iter().map(|r| r.folder).max().map_or(0, |n| n + 1);
    for folder in (0..folders).rev() {
        for (names, by_plate) in [(&shot, false), (&plate, true)] {
            let mut fits: Vec<usize> = (0..renders.len()).filter(|i| renders[*i].folder == folder && Some(renders[*i].path.as_str()) != own && names.iter().any(|n| renders[*i].has(n))).collect();
            let mut ask = false;
            if by_plate && !others.is_empty() {
                // A file may hold only one of them. Its frames say which, or a person does.
                let own: Vec<usize> = fits.iter().copied().filter(|i| belongs(c, *i)).collect();
                ask = own.is_empty();
                if ask {
                    fits.retain(|i| !others.iter().any(|o| belongs(o, *i)));
                } else {
                    fits = own;
                }
            }
            // The newest version of each name; of the same version, the pictures rather than a movie of them.
            let mut best: Vec<usize> = Vec::new();
            for i in fits {
                let rank = |i: usize| (renders[i].version, renders[i].sequence);
                match best.iter_mut().find(|b| renders[**b].words == renders[i].words && rank(**b) != rank(i)) {
                    Some(b) if rank(*b) < rank(i) => *b = i,
                    Some(_) => {}
                    None => best.push(i),
                }
            }
            match best[..] {
                [] => {}
                [one] if !ask => return Choice::This(one),
                _ => return Choice::Ask(best),
            }
        }
    }
    Choice::Nothing
}

/// Other versions of the same file, newest first, itself included.
pub fn versions(renders: &[Render], i: usize) -> Vec<usize> {
    let mut v: Vec<usize> = (0..renders.len()).filter(|n| renders[*n].words == renders[i].words).collect();
    v.sort_by_key(|n| std::cmp::Reverse((renders[*n].version, renders[*n].sequence)));
    v
}

/// Put a file on the clip at (sequence, track, position). Record side, dissolves and moves stay.
pub fn put(edit: &mut Edit, (seq, track, at): (usize, usize, usize), r: &Render, f: &Fit, flags: &mut Vec<Flag>) {
    let (size, rate) = ((edit.sequences[seq].width, edit.sequences[seq].height), edit.sequences[seq].rate);
    let old = edit.media[edit.sequences[seq].tracks[track].clips[at].media].clone();
    let probe = Probe { rate: Some(f.rate), ..r.probe.clone() };
    let link = Linked { path: r.path.clone(), sequence: r.sequence, probe };
    let media = edit.media.iter().position(|m| m.link.as_ref() == Some(&link) && m.name == r.label).unwrap_or_else(|| {
        let mut m = Media::new(MediaKind::File, &r.label);
        (m.path, m.start_tc, m.rate, m.still, m.link) = (Some(r.path.clone()), r.probe.start_tc, Some(f.rate), r.frames() <= 1, Some(link));
        edit.media.push(m);
        edit.media.len() - 1
    });
    let c = &mut edit.sequences[seq].tracks[track].clips[at];
    let mut say = |level, what: String, action: &str| flags.push(Flag { level, track: track + 1, frame: c.cut, clip: c.name.clone(), what, action: action.into() });
    if let Some((level, what)) = &f.note {
        say(*level, what.clone(), "Compare it with the original in the viewer");
    }
    if r.gaps > 0 {
        say(Level::Risky, format!("{} frames are missing inside {}", r.gaps, r.label), "Ask for the render again");
    }
    if f.baked {
        say(Level::WillChange, "The speed change is taken to be in the new file".into(), "It plays at normal speed");
    }
    let before = old.link.as_ref().map(|l| (l.probe.width, l.probe.height)).filter(|x| x.0 > 0).or(old.size).unwrap_or(size);
    let (w, h) = (before.0 as f64 / r.probe.width as f64, before.1 as f64 / r.probe.height as f64);
    if (w / h - 1.0).abs() > 0.01 {
        say(Level::Risky, format!("The new file is {}x{}, the original {}x{}", r.probe.width, r.probe.height, before.0, before.1), "Another picture shape; check the framing");
    } else if (w - 1.0).abs() > 0.001 {
        // The same framing from a file of another size.
        if !c.fit {
            let a = c.motion.scale.get_or_insert(Anim { value: [100.0; 2], keys: vec![], eased: false });
            each(a, |v| v.map(|x| x * w));
        }
        if let Some(a) = &mut c.motion.anchor {
            each(a, |v| [v[0] / w, v[1] / h]);
        }
    }
    if c.motion.all().any(|a| !a.keys.is_empty()) || c.motion.position.is_some() || c.motion.rotation.is_some() {
        say(Level::WillChange, "Repositioned in the edit, and the new file gets the same move".into(), "Check that it is not already in the render");
    }
    let was = c.clone();
    if f.baked {
        (c.speed, c.reverse, c.hold, c.ramp) = (1.0, false, false, false);
    }
    c.src_in = Some(if r.frames() <= 1 { Tick::ZERO } else { f.src_in });
    follow(c, &was, rate);
    (c.media, c.reel, c.src_tc) = (media, None, None);
}

fn each(a: &mut Anim, f: impl Fn([f64; 2]) -> [f64; 2]) {
    a.value = f(a.value);
    a.keys.iter_mut().for_each(|k| k.1 = f(k.1));
}

/// Animated moves are kept in source time. After the source changed, put them back on the frames of
/// the cut where they were.
pub(crate) fn follow(c: &mut Clip, was: &Clip, rate: FrameRate) {
    let (start, speed, reverse) = (c.src_in.unwrap_or(Tick::ZERO), c.speed, c.reverse);
    let ticks = rate.frame_duration().0 as f64;
    let m = &mut c.motion;
    for a in [&mut m.position, &mut m.anchor, &mut m.scale, &mut m.rotation, &mut m.opacity].into_iter().flatten() {
        for k in &mut a.keys {
            let at = comp_frame(was, k.0, rate);
            let n = if reverse { was.rec_out as f64 - at } else { at - was.rec_in as f64 };
            k.0 = Tick(start.0 + (n * ticks * speed).round() as i64);
        }
    }
}
