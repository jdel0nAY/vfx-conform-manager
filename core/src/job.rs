//! One edit being worked on: open it, choose a sequence, point at footage and a reference movie, then
//! write. The command line and the window both sit on this, so they cannot disagree.
use crate::preflight::{Flag, Level, fps};
use crate::refcheck::{self, Bars, CutState, RefReport};
use crate::*;
use serde::Serialize;
use crate::ae_color::AeColor;
use crate::color::{self, Color, Entry, Reading};
use crate::develop::Looks;
use crate::screen::Screen;
use crate::swap::{self, Choice, Render};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Called while something long runs, with (done, total). Answer `false` to stop.
pub type Progress<'a> = &'a dyn Fn(i64, i64) -> bool;
pub const STOPPED: &str = "stopped";

struct Movie {
    path: String,
    probe: Probe,
    bars: Bars,
    /// Small pictures of every frame; empty when the movie runs at another rate.
    frames: Vec<Vec<u8>>,
}

/// What the checks say about one sequence.
#[derive(Default)]
struct Facts {
    /// For each app, in the order of [`App::ALL`].
    flags: [Vec<Flag>; 3],
    cuts: Option<RefReport>,
    pictures: Vec<(Clip, f64)>,
}

/// What a person decided for one clip; without it the best file is found by name.
#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    /// The original stays.
    Keep,
    /// This file, by path.
    File(String),
}

/// One clip and the new file on it.
#[derive(Clone, Default)]
struct Swap {
    track: usize,
    clip: usize,
    /// The original file.
    plate: String,
    /// Index into the new files.
    file: Option<usize>,
    /// Several fit.
    could: Vec<usize>,
    by_hand: bool,
    sure: bool,
    note: String,
}

pub struct Job {
    /// The files opened together, such as one list per reel.
    pub paths: Vec<PathBuf>,
    asked: ReadOptions,
    /// The files do not say the rate, or the size.
    silent: (bool, bool),
    /// As read, before any linking.
    received: Edit,
    /// Linked to its own footage, before any new shots.
    plain: Arc<Edit>,
    /// What everything is checked and written from.
    pub edit: Arc<Edit>,
    /// The sequence being looked at.
    pub seq: usize,
    /// The app the checks are for.
    app: App,
    /// For each sequence, the file it came from.
    from: Vec<usize>,
    media: Option<PathBuf>,
    link: Option<link::LinkReport>,
    notes: Vec<String>,
    /// Folders with renders, comps and graded shots; a later one goes over an earlier one.
    shots: Vec<PathBuf>,
    renders: Vec<Render>,
    handles: i64,
    /// By (sequence, track, clip).
    picks: BTreeMap<(usize, usize, usize), Pick>,
    swaps: Vec<Vec<Swap>>,
    /// What is worth saying about the new shots, for each sequence.
    new_flags: Vec<Vec<Flag>>,
    movies: BTreeMap<usize, Movie>,
    facts: Vec<Facts>,
    color: Color,
    /// How the viewer shows each file.
    looks: Arc<Looks>,
    /// What is worth saying about colour, for each sequence.
    color_flags: Vec<Vec<Flag>>,
}

/// A linked shot below this likeness does not show what the movie shows.
const ALIKE: f64 = 0.6;

/// Several files as one edit.
fn read_all(paths: &[PathBuf], asked: &ReadOptions) -> Result<(Edit, Vec<usize>)> {
    let mut all = Edit::default();
    let mut from = Vec::new();
    for (n, path) in paths.iter().enumerate() {
        let file = file_name(&path.to_string_lossy()).to_string();
        let mut e = read_edit(path, asked).map_err(|e| if paths.len() > 1 { format!("{file}: {e}") } else { e })?;
        let (media, seqs) = (all.media.len(), all.sequences.len());
        e.sequences.iter_mut().flat_map(|s| &mut s.tracks).flat_map(|t| &mut t.clips).for_each(|c| c.media += media);
        e.media.iter_mut().for_each(|m| {
            if let MediaKind::Nested(i) = &mut m.kind {
                *i += seqs;
            }
        });
        from.extend(e.sequences.iter().map(|_| n));
        if paths.len() > 1 {
            e.notes.iter_mut().for_each(|t| *t = format!("{file}: {t}"));
        }
        if !all.format.split(", ").any(|f| f == e.format) {
            all.format = if n == 0 { e.format } else { format!("{}, {}", all.format, e.format) };
        }
        all.media.append(&mut e.media);
        all.sequences.append(&mut e.sequences);
        all.notes.append(&mut e.notes);
        all.rate_guessed |= e.rate_guessed;
        all.size_guessed |= e.size_guessed;
    }
    Ok((all, from))
}

impl Job {
    /// `asked` is what the person said about the files; it is only used where they are silent.
    pub fn open(paths: &[PathBuf], asked: ReadOptions) -> Result<Job> {
        let (received, from) = read_all(paths, &asked)?;
        let silent = (received.rate_guessed || asked.rate.is_some(), received.size_guessed || asked.size.is_some());
        let mut job = Job { paths: paths.into(), asked, silent, plain: Arc::default(), edit: Arc::default(), received, seq: 0, app: App::Ae, from, media: None, link: None, notes: vec![], shots: vec![], renders: vec![], handles: 8, picks: BTreeMap::new(), swaps: vec![], new_flags: vec![], movies: BTreeMap::new(), facts: vec![], color: Color::new()?, looks: Arc::default(), color_flags: vec![] };
        job.seq = job.main_sequences().first().copied().or(job.received.sequences.iter().position(|s| s.duration() > 0)).ok_or("this file has no picture edit in it")?;
        job.refresh()?;
        Ok(job)
    }
    /// The sequences someone would deliver: not empty, and not only a part of another one.
    pub fn main_sequences(&self) -> Vec<usize> {
        self.received.sequences.iter().enumerate().filter(|(_, s)| !s.nested && s.duration() > 0).map(|(i, _)| i).collect()
    }
    fn usable(&self, seq: usize) -> Result<()> {
        let s = self.received.sequences.get(seq).ok_or(format!("there is no sequence {}", seq + 1))?;
        if s.duration() == 0 { Err(format!("the sequence \"{}\" has no picture", s.name)) } else { Ok(()) }
    }
    pub fn set_sequence(&mut self, seq: usize) -> Result<()> {
        self.usable(seq)?;
        self.seq = seq;
        Ok(())
    }
    /// A folder, or any file in it. `None` works offline.
    pub fn set_media(&mut self, place: Option<&Path>) -> Result<()> {
        let before = std::mem::replace(&mut self.media, place.map(Into::into));
        self.refresh().inspect_err(|_| self.media = before)
    }
    /// The editor's movie of the sequence being looked at, with the height of its burn-in bars if it has any.
    pub fn set_reference(&mut self, movie: Option<(&str, Bars)>, tick: Progress) -> Result<()> {
        let seq = self.seq;
        let Some((path, bars)) = movie else {
            self.movies.remove(&seq);
            self.facts[seq] = self.look(seq);
            self.recolor();
            return Ok(());
        };
        let probe = media::probe(path)?;
        // The movie knows the frame rate and size when the list does not say.
        let learn = (self.received.rate_guessed || self.received.size_guessed) && probe.rate.is_some();
        let known = ReadOptions { rate: self.asked.rate.or(probe.rate), size: self.asked.size.or(Some((probe.width, probe.height.saturating_sub(bars.top + bars.bottom)))) };
        let received = if learn { Some(read_all(&self.paths, &known)?.0) } else { None };
        let rate = received.as_ref().unwrap_or(&self.received).sequences[seq].rate;
        let frames = if same_rate(probe.rate, rate) { refcheck::thumbnails(path, rate, bars, probe.frames.unwrap_or(0), tick)? } else { vec![] };
        self.movies.insert(seq, Movie { path: path.into(), probe, bars, frames });
        if let Some(r) = received {
            self.received = r;
            self.asked = known;
            return self.refresh();
        }
        self.facts[seq] = self.look(seq);
        self.recolor();
        Ok(())
    }
    /// Several movies at once: each goes to the sequence it is named after. Returns the ones that fit none.
    pub fn set_references(&mut self, movies: &[String], bars: Bars, tick: Progress) -> Result<Vec<String>> {
        if let [one] = movies {
            return self.set_reference(Some((one, bars)), tick).map(|_| vec![]);
        }
        let plain = |t: &str| -> String { t.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect() };
        let stem = |p: &Path| plain(&p.file_stem().unwrap_or_default().to_string_lossy());
        let looking = self.seq;
        let mut lost = Vec::new();
        for (n, movie) in movies.iter().enumerate() {
            let name = stem(Path::new(movie));
            // The longest name wins: `teaser_30s_ref` belongs to `teaser_30s`, not to `teaser`.
            let fits = self.main_sequences().into_iter().flat_map(|i| [(i, plain(&self.received.sequences[i].name)), (i, stem(&self.paths[self.from[i]]))]).filter(|(_, k)| !k.is_empty() && name.contains(k.as_str())).max_by_key(|(i, k)| (k.len(), std::cmp::Reverse(*i)));
            let Some((seq, _)) = fits else {
                lost.push(file_name(movie).to_string());
                continue;
            };
            self.seq = seq;
            let part = |done: i64, total: i64| tick(n as i64 * 1000 + if total > 0 { (done * 1000 / total).min(1000) } else { 0 }, movies.len() as i64 * 1000);
            let done = self.set_reference(Some((movie, bars)), &part);
            self.seq = looking;
            done?;
        }
        Ok(lost)
    }
    /// Say the frame rate or size the files do not state. What is left out stays as it was.
    /// A reference movie is compared at the edit's rate, so a new rate reads it again.
    pub fn set_known(&mut self, asked: ReadOptions, tick: Progress) -> Result<()> {
        let asked = ReadOptions { rate: asked.rate.or(self.asked.rate), size: asked.size.or(self.asked.size) };
        let received = read_all(&self.paths, &asked)?.0;
        let mut again = Vec::new();
        for (&seq, m) in &self.movies {
            let rate = received.sequences[seq].rate;
            if rate != self.received.sequences[seq].rate {
                again.push((seq, if same_rate(m.probe.rate, rate) { refcheck::thumbnails(&m.path, rate, m.bars, m.probe.frames.unwrap_or(0), tick)? } else { vec![] }));
            }
        }
        for (seq, frames) in again {
            self.movies.entry(seq).and_modify(|m| m.frames = frames);
        }
        self.received = received;
        self.asked = asked;
        self.refresh()
    }

    fn refresh(&mut self) -> Result<()> {
        let mut edit = self.received.clone();
        let link = self.media.as_deref().map(|m| link::link(&mut edit, m, &media::probe)).transpose()?;
        self.notes = link::settle_offline(&mut edit);
        self.link = link;
        self.plain = Arc::new(edit);
        self.remap(None);
        Ok(())
    }

    /// Folders with new shots, all of them; an empty list goes back to the original footage. The same
    /// list again looks for newer versions.
    pub fn set_shots(&mut self, folders: &[PathBuf], handles: i64, tick: Progress) -> Result<()> {
        let (renders, notes) = swap::find(folders, &media::probe, tick)?;
        if !folders.is_empty() && renders.is_empty() {
            return Err(format!("there are no movies or image sequences in there{}", notes.first().map(|n| format!(": {n}")).unwrap_or_default()));
        }
        (self.shots, self.renders, self.handles) = (folders.into(), renders, handles);
        // A choice whose file is gone is no choice any more.
        self.picks.retain(|_, p| match p {
            Pick::File(f) => self.renders.iter().any(|r| r.path == *f),
            Pick::Keep => !self.renders.is_empty(),
        });
        self.remap(None);
        Ok(())
    }
    /// Files for clips (track, position) of the sequence being looked at, in the same order; one file can
    /// go on several clips, like a graded movie of the whole edit.
    pub fn replace(&mut self, clips: &[(usize, usize)], files: &[String]) -> Result<()> {
        if clips.is_empty() || files.is_empty() || (files.len() != 1 && files.len() != clips.len()) {
            return Err(format!("{} shots and {} files: pick as many files as shots", clips.len(), files.len()));
        }
        if let Some(f) = files.iter().find(|f| !self.renders.iter().any(|r| r.path == **f)) {
            return Err(format!("{f} is not in the folders of new shots"));
        }
        self.decide(clips, |i| Some(Pick::File(files[i.min(files.len() - 1)].clone())))
    }
    /// Back to the original footage.
    pub fn restore(&mut self, clips: &[(usize, usize)]) -> Result<()> {
        self.decide(clips, |_| Some(Pick::Keep))
    }
    /// Forget what was decided by hand; the names decide again.
    pub fn automatic(&mut self, clips: &[(usize, usize)]) -> Result<()> {
        self.decide(clips, |_| None)
    }
    fn decide(&mut self, clips: &[(usize, usize)], what: impl Fn(usize) -> Option<Pick>) -> Result<()> {
        let seq = self.seq;
        if clips.iter().any(|(t, c)| self.plain.sequences[seq].tracks.get(*t).is_none_or(|t| *c >= t.clips.len())) {
            return Err("that clip is not in this sequence".into());
        }
        for (i, (t, c)) in clips.iter().enumerate() {
            match what(i) {
                Some(p) => self.picks.insert((seq, *t, *c), p),
                None => self.picks.remove(&(seq, *t, *c)),
            };
        }
        self.remap(Some(seq));
        Ok(())
    }
    /// Lay the new shots over the footage, then check again: everything, or one sequence and what holds it.
    fn remap(&mut self, only: Option<usize>) {
        let mut edit = (*self.plain).clone();
        let mut flags = vec![Vec::new(); edit.sequences.len()];
        self.swaps = vec![Vec::new(); edit.sequences.len()];
        if !self.renders.is_empty() {
            for (seq, s) in self.plain.sequences.iter().enumerate() {
                for (track, at, c) in s.tracks.iter().enumerate().flat_map(|(t, k)| k.clips.iter().enumerate().map(move |(i, c)| (t, i, c))) {
                    let pick = self.picks.get(&(seq, track, at));
                    let mut row = Swap { track, clip: at, plate: write::file_label(&self.plain, c), by_hand: pick.is_some(), sure: true, ..Default::default() };
                    match pick {
                        Some(Pick::Keep) => {}
                        Some(Pick::File(f)) => row.file = self.renders.iter().position(|r| r.path == *f),
                        None => match swap::choose(&self.plain, seq, c, &self.renders, self.handles) {
                            Choice::Nothing => {}
                            Choice::This(one) => row.file = Some(one),
                            Choice::Ask(could) => {
                                row.could = could;
                                let names: Vec<_> = row.could.iter().map(|i| self.renders[*i].path.clone()).collect();
                                row.note = if names.len() > 1 { format!("{} new files could be this shot", names.len()) } else { "One new file, and several shots from the same original".into() };
                                flags[seq].push(Flag { level: Level::WillChange, track: track + 1, frame: c.cut, clip: c.name.clone(), what: row.note.clone(), action: format!("The original is kept until you choose\n{}", names.join("\n")) });
                            }
                        },
                    }
                    if let Some(r) = row.file.map(|i| &self.renders[i]) {
                        let f = swap::fit(&self.plain, seq, c, r, self.handles);
                        swap::put(&mut edit, (seq, track, at), r, &f, &mut flags[seq]);
                        row.sure = f.sure;
                        row.note = f.note.map(|n| n.1).unwrap_or_default();
                    }
                    self.swaps[seq].push(row);
                }
            }
        }
        self.edit = Arc::new(edit);
        let again = |i: usize| only.is_none_or(|o| i == o || self.edit.sequences[i].clips().any(|(_, c)| matches!(self.edit.media[c.media].kind, MediaKind::Nested(_))));
        let mut before = std::mem::take(&mut self.facts);
        self.facts = (0..self.edit.sequences.len())
            .map(|i| match before.get_mut(i) {
                Some(f) if !again(i) => std::mem::take(f),
                _ => self.look_with(i, flags[i].clone()),
            })
            .collect();
        self.new_flags = flags;
        self.recolor();
    }

    /// Say which space files or whole folders are in; `None` goes back to what the files say.
    pub fn set_space(&mut self, places: &[String], space: Option<&str>) -> Result<()> {
        places.iter().try_for_each(|p| self.color.choose(p, space))?;
        self.recolor();
        Ok(())
    }
    /// Places that were given a space but hold no file in use.
    pub fn unused_choices(&self) -> Vec<String> {
        let files = self.color_files();
        self.color.choices.keys().filter(|c| !files.iter().any(|f| color::inside(f.0, c))).cloned().collect()
    }
    /// The view everything is looked at and the reference movies are written through.
    pub fn set_view(&mut self, view: &str) -> Result<()> {
        self.color.set_view(view)?;
        self.recolor();
        Ok(())
    }
    /// The show's own OpenColorIO config; `None` for the built-in one. Returns choices it does not have.
    pub fn set_config(&mut self, path: Option<&str>) -> Result<Vec<String>> {
        let gone = self.color.set_config(path)?;
        self.recolor();
        Ok(gone)
    }
    /// Every file in use, once: path and what is known. Reference movies come last and are marked.
    fn color_files(&self) -> Vec<(&str, &Probe, bool, Reading)> {
        let mut seen = BTreeMap::new();
        for e in [&self.edit, &self.plain] {
            for l in e.media.iter().filter_map(|m| m.link.as_ref()) {
                seen.entry(l.path.as_str()).or_insert(&l.probe);
            }
        }
        let own = seen.iter().map(|(p, probe)| (*p, *probe, false, self.color.reading(p, probe, false)));
        let movies = self.movies.values().filter(|m| !seen.contains_key(m.path.as_str())).map(|m| (m.path.as_str(), &m.probe, true, self.color.reading(&m.path, &m.probe, true)));
        own.chain(movies).collect()
    }
    /// The conversions to one view, and what could not be converted.
    fn looks(&self, view: &str) -> (Looks, Vec<(String, String)>) {
        let (mut looks, mut bad) = (Looks::default(), Vec::new());
        for (path, _, _, r) in self.color_files() {
            match r.space.map_or(Ok(None), |s| self.color.library.chain(&s, view)) {
                Ok(Some(c)) => { looks.0.insert(path.into(), c); }
                Ok(None) => {}
                Err(e) => bad.push((path.into(), e)),
            }
        }
        (looks, bad)
    }
    /// Files one sequence shows, nests included.
    fn shown_files(&self, seq: usize) -> Vec<&str> {
        let (mut todo, mut done, mut out) = (vec![seq], vec![], Vec::new());
        while let Some(i) = todo.pop().filter(|i| *i < self.edit.sequences.len()) {
            if done.contains(&i) {
                continue;
            }
            done.push(i);
            for m in self.edit.sequences[i].clips().map(|(_, c)| &self.edit.media[c.media]) {
                match (&m.kind, &m.link) {
                    (MediaKind::Nested(n), _) => todo.push(*n),
                    (_, Some(l)) => out.push(l.path.as_str()),
                    _ => {}
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }
    fn recolor(&mut self) {
        let (looks, bad) = self.looks(&self.color.view);
        let files = self.color_files();
        let new: Vec<&str> = self.renders.iter().map(|r| r.path.as_str()).collect();
        let flags = (0..self.edit.sequences.len()).map(|seq| {
            let shown = self.shown_files(seq);
            let mut out = Vec::new();
            let mut say = |level, what: String, action: String| out.push(Flag { level, track: 0, frame: 0, clip: String::new(), what, action });
            let mut unknown: BTreeMap<(&str, String), Vec<&str>> = BTreeMap::new();
            let mut kinds: BTreeMap<&str, Vec<(&str, &str)>> = BTreeMap::new();
            for (path, _, _, r) in files.iter().filter(|f| shown.binary_search(&f.0).is_ok()) {
                match &r.space {
                    None => unknown.entry((path.rsplit_once(['/', '\\']).map_or("", |x| x.0), r.why.clone())).or_default().push(path),
                    Some(s) if s != color::AS_IS => kinds.entry(color::kind(s)).or_default().push((path, s)),
                    _ => {}
                }
            }
            for ((folder, why), paths) in unknown {
                // A plain movie that says nothing is usually fine; the others usually are not.
                let odd = paths.iter().any(|p| files.iter().any(|f| f.0 == *p && f.3.hint.as_deref() != Some(color::AS_IS)));
                let names = paths.iter().take(8).map(|p| file_name(p)).collect::<Vec<_>>().join("\n");
                say(if odd { Level::Risky } else { Level::WillChange }, format!("Color unknown: {} file{} in {}, {why}", paths.len(), if paths.len() == 1 { "" } else { "s" }, file_name(folder)), format!("Shown as they are until you say what they are\n{names}{}", if paths.len() > 8 { "\n..." } else { "" }));
            }
            for (kind, list) in kinds {
                let names = list.iter().take(8).map(|(p, s)| format!("{} in {s}", file_name(p))).collect::<Vec<_>>().join("\n");
                let (n, one) = (list.len(), list.len() == 1);
                let what = match kind { "graded" | "other" => format!("{n} file{} converted", if one { " is" } else { "s are" }), k => format!("{n} file{} {k}", if one { " is" } else { "s are" }) };
                say(Level::WillChange, what, format!("{}\n{names}{}", if self.color.view == color::OFF { "The view is off, so nothing is converted, in After Effects neither" } else { "Converted in the viewer, the reference movies and After Effects" }, if n > 8 { "\n..." } else { "" }));
            }
            if let Some((path, _, _, r)) = self.movies.get(&seq).and_then(|m| files.iter().find(|f| f.0 == m.path)).filter(|f| f.3.space.is_none()) {
                say(Level::WillChange, format!("Color unknown: the reference movie {}, {}", file_name(path), r.why), "Shown and copied as it is until you say what it is".into());
            }
            for (path, e) in bad.iter().filter(|b| shown.binary_search(&b.0.as_str()).is_ok()) {
                say(Level::Risky, format!("{} cannot be converted", file_name(path)), e.clone());
            }
            let kinds = |look: bool| files.iter().filter(|f| new.contains(&f.0) && shown.binary_search(&f.0).is_ok() && f.3.space.as_deref().is_some_and(|s| color::graded(s) == look)).count();
            let (done, open) = (kinds(true), kinds(false));
            if done > 0 && open > 0 {
                say(Level::WillChange, format!("New shots mix {done} graded and {open} ungraded"), "Check that no shot gets its look twice, or not at all".into());
            }
            out
        }).collect();
        (self.looks, self.color_flags) = (Arc::new(looks), flags);
    }
    /// Everything the checks say about a sequence, worst first.
    pub fn app(&self) -> App {
        self.app
    }
    /// The app the checks shown are for.
    pub fn set_app(&mut self, app: App) {
        self.app = app;
    }
    fn flags(&self, seq: usize, app: App) -> Vec<&Flag> {
        let mut all: Vec<&Flag> = self.facts[seq].flags[app as usize].iter().chain(&self.color_flags[seq]).collect();
        all.sort_by(|a, b| b.level.cmp(&a.level).then(a.frame.cmp(&b.frame)).then(a.track.cmp(&b.track)));
        all
    }
    fn color_view(&self) -> ColorView {
        let files: Vec<ColorFile> = self.color_files().into_iter().map(|(path, _, movie, r)| ColorFile {
            folder: path.rsplit_once(['/', '\\']).map_or("", |x| x.0).into(),
            name: file_name(path).into(),
            path: path.into(),
            by_hand: r.why.starts_with("your choice"),
            space: r.space,
            why: r.why,
            hint: r.hint,
            movie,
        }).collect();
        ColorView {
            config: self.color.config.clone(),
            view: self.color.view.clone(),
            unknown: files.iter().filter(|f| f.space.is_none()).count(),
            files,
            spaces: self.color.library.spaces.clone(),
            views: self.color.library.views.clone(),
        }
    }
    fn look(&self, seq: usize) -> Facts {
        self.look_with(seq, self.new_flags[seq].clone())
    }
    fn look_with(&self, seq: usize, new: Vec<Flag>) -> Facts {
        let s = &self.edit.sequences[seq];
        // Remarks about one file do not belong to the others.
        let others: Vec<String> = self.paths.iter().enumerate().filter(|(n, _)| self.paths.len() > 1 && *n != self.from[seq]).map(|(_, p)| format!("{}: ", file_name(&p.to_string_lossy()))).collect();
        let flags = App::ALL.map(|app| {
            let mut all = new.clone();
            all.extend(preflight::check(&self.edit, seq, app));
            all.retain(|f| f.track > 0 || !others.iter().any(|o| f.what.starts_with(o.as_str())));
            all
        });
        let mut facts = Facts { flags, ..Default::default() };
        if let Some(m) = self.movies.get(&seq).filter(|m| !m.frames.is_empty() && same_rate(m.probe.rate, s.rate)) {
            let hint = m.probe.start_tc.map(|tc| s.start_tc - tc).filter(|o| *o >= 0 && *o < m.frames.len() as i64);
            let r = refcheck::compare(&self.edit, s, &m.frames, hint);
            if self.media.is_some() || !self.renders.is_empty() {
                facts.pictures = refcheck::pictures(&self.edit, s, &m.frames, r.offset);
            }
            facts.cuts = Some(r);
        }
        facts
    }
    /// Pictures of the sequence being looked at. It has its own copy, so it can work during a long job.
    pub fn screen(&self) -> Screen {
        let movie = self.movies.get(&self.seq).map(|m| crate::screen::Movie { path: m.path.clone(), probe: m.probe.clone(), bars: m.bars, offset: self.offset(self.seq) });
        let mut s = Screen::new(self.edit.clone(), self.seq, movie);
        s.before = self.plain.clone();
        s.looks = self.looks.clone();
        s
    }
    fn offset(&self, seq: usize) -> i64 {
        self.facts[seq].cuts.as_ref().map_or(0, |r| r.offset)
    }

    /// File name of the edit, safe to use in new file names.
    pub fn name(&self) -> String {
        let first = safe(&self.paths[0].file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
        if self.paths.len() > 1 { format!("{first}_and_{}_more", self.paths.len() - 1) } else { first }
    }
    /// Name for one sequence's files: the edit's, or the sequence's own when there are several.
    fn title(&self, seq: usize) -> String {
        let main = self.main_sequences();
        if main == [seq] {
            return self.name();
        }
        let name = |i: usize| safe(&self.edit.sequences[i].name);
        // Windows does not tell `Reel` from `reel`.
        let twin = (0..self.edit.sequences.len()).any(|i| i != seq && name(i).eq_ignore_ascii_case(&name(seq)));
        if twin { format!("{}_{}", name(seq), seq + 1) } else { name(seq) }
    }
    /// Where things go unless told otherwise: `EDITNAME_conform`, beside the edit.
    pub fn default_root(&self) -> PathBuf {
        self.paths[0].with_file_name(format!("{}_conform", self.name()))
    }

    /// Everything known about one sequence, as text.
    pub fn report(&self, seq: usize, app: App) -> String {
        let facts = &self.facts[seq];
        let mut t = String::new();
        let s = &self.edit.sequences[seq];
        let _ = writeln!(t, "{} | {} | {}x{} | {} | {} frames from {}", self.edit.format, s.name, s.width, s.height, fps(s.rate), s.duration(), s.tc(0));
        if let Some(r) = &self.link {
            let _ = writeln!(t, "\nFootage: {} linked, {} missing, {} unclear", r.linked.len(), r.missing.len(), r.ambiguous.len());
            for (m, f) in r.linked.iter().filter(|(m, f)| !file_name(f).eq_ignore_ascii_case(m)) {
                let _ = writeln!(t, "  by name   {m} -> {f}");
            }
            r.missing.iter().for_each(|m| { let _ = writeln!(t, "  missing   {m}"); });
            for (m, files) in &r.ambiguous {
                let _ = writeln!(t, "  unclear   {m} could be:");
                files.iter().for_each(|f| { let _ = writeln!(t, "              {f}"); });
            }
            r.notes.iter().for_each(|m| { let _ = writeln!(t, "  note      {m}"); });
        } else {
            t.push_str("\nFootage: offline\n");
        }
        self.notes.iter().for_each(|m| { let _ = writeln!(t, "  note      {m}"); });
        if !self.renders.is_empty() {
            let rows = &self.swaps[seq];
            let _ = writeln!(t, "\nNew shots: {} of {} replaced, {} unclear", rows.iter().filter(|r| r.file.is_some()).count(), rows.len(), rows.iter().filter(|r| !r.could.is_empty()).count());
            for r in rows {
                let c = &self.plain.sequences[seq].tracks[r.track].clips[r.clip];
                let what = match r.file {
                    Some(i) => format!("{} -> {}{}", r.plate, self.renders[i].label, if r.by_hand { " (by hand)" } else { "" }),
                    None if !r.could.is_empty() => format!("{} could be {}", r.plate, r.could.iter().map(|i| self.renders[*i].label.as_str()).collect::<Vec<_>>().join(" or ")),
                    None => continue,
                };
                let _ = writeln!(t, "  V{} {} {what}", r.track + 1, s.tc(c.cut));
            }
        }
        let mut spaces: BTreeMap<(String, String), usize> = BTreeMap::new();
        let shown = self.shown_files(seq);
        for (_, _, _, r) in self.color_files().into_iter().filter(|f| shown.binary_search(&f.0).is_ok()) {
            *spaces.entry((r.space.unwrap_or("UNKNOWN".into()), r.why)).or_default() += 1;
        }
        if !spaces.is_empty() {
            let _ = writeln!(t, "\nColor: seen through {}{}", self.color.view, self.color.config.as_ref().map(|c| format!(", config {}", file_name(c))).unwrap_or_default());
            spaces.iter().for_each(|((s, why), n)| { let _ = writeln!(t, "  {n:>4}  {s} ({why})"); });
        }
        let flags = self.flags(seq, app);
        let count = |l| flags.iter().filter(|f| f.level == l).count();
        let _ = writeln!(t, "\nCheck for {}: {} risky, {} will change", app.name(), count(Level::Risky), count(Level::WillChange));
        for f in flags {
            let place = if f.track == 0 { "whole edit".into() } else { format!("V{} {} {}", f.track, s.tc(f.frame), f.clip) };
            let _ = writeln!(t, "  {}  {place}: {}. {}", if f.level == Level::Risky { "RISKY " } else { "change" }, f.what, f.action);
        }
        let Some(m) = self.movies.get(&seq) else { return t };
        let Some(r) = &facts.cuts else {
            let _ = writeln!(t, "\nReference: runs at {}, the edit at {}; its cuts cannot be compared frame by frame", m.probe.rate.map(fps).unwrap_or_default(), fps(s.rate));
            return t;
        };
        let _ = writeln!(t, "\nReference: {} of {} cuts on the frame, {} off, {} with no visible change (edit starts at movie frame {})", r.count(|c| *c == CutState::Ok), r.cuts.len(), r.count(|c| matches!(c, CutState::Off(_))), r.count(|c| *c == CutState::NotSeen), r.offset);
        for c in &r.cuts {
            let _ = match c.state {
                CutState::Ok => Ok(()),
                CutState::Off(d) => writeln!(t, "  OFF {d:+}    {} {}", s.tc(c.frame), c.shot),
                CutState::NotSeen => writeln!(t, "  no change {} {}", s.tc(c.frame), c.shot),
            };
        }
        if !r.extra.is_empty() {
            let _ = writeln!(t, "  the movie also jumps at {} place(s) the edit does not cut: {}{}", r.extra.len(), r.extra.iter().take(60).map(|f| s.tc(*f)).collect::<Vec<_>>().join(" "), if r.extra.len() > 60 { " ..." } else { "" });
        }
        if !r.layers.is_empty() {
            let _ = writeln!(t, "  and at {} place(s) where a see-through layer starts or ends, such as dust or a glow: {}{}", r.layers.len(), r.layers.iter().take(60).map(|f| s.tc(*f)).collect::<Vec<_>>().join(" "), if r.layers.len() > 60 { " ..." } else { "" });
        }
        if self.movie_short(seq) > 0 {
            let _ = writeln!(t, "  the movie ends {} frames before the edit", self.movie_short(seq));
        }
        if self.media.is_some() || !self.renders.is_empty() {
            let bad: Vec<_> = facts.pictures.iter().filter(|x| x.1 < ALIKE).collect();
            let _ = if facts.pictures.is_empty() {
                writeln!(t, "  picture: not compared, no linked shot is without a layer over it")
            } else {
                writeln!(t, "  picture: {} of {} linked shots look like the movie", facts.pictures.len() - bad.len(), facts.pictures.len())
            };
            bad.iter().for_each(|(c, v)| { let _ = writeln!(t, "  DIFFERENT {} {} (likeness {v:.2})", s.tc(c.cut), c.name); });
        }
        t
    }
    fn movie_short(&self, seq: usize) -> i64 {
        self.facts[seq].cuts.as_ref().map_or(0, |r| (self.edit.sequences[seq].duration() - (r.movie_frames - r.offset)).max(0))
    }

    /// The color setup for After Effects and the text of its config; `None` when the view converts nothing.
    /// `every` is the "Show all" tick: without it only the short list is there, and what is outside it is named.
    fn ae_color(&self, seqs: &[usize], every: bool) -> Result<Option<(AeColor, String, &'static str)>> {
        let (library, view) = (&self.color.library, &self.color.view);
        let Some((display, look)) = view.split_once(" | ") else { return Ok(None) };
        let shown: Vec<&str> = seqs.iter().flat_map(|i| self.shown_files(*i)).collect();
        let used: Vec<(&str, bool, String)> = self.color_files().into_iter().filter(|(p, _, _, _)| shown.contains(p) || seqs.iter().any(|i| self.movies.get(i).is_some_and(|m| m.path == *p))).filter_map(|(p, _, movie, r)| Some((p, movie, r.space.filter(|s| s != color::AS_IS)?))).collect();
        let mut missing: Vec<String> = Vec::new();
        if !library.offers(view, every) {
            missing.push(format!("the view {view}"));
        }
        for (path, _, space) in used.iter().filter(|u| !library.offers(&u.2, every)) {
            let clip = self.edit.sequences.iter().flat_map(|s| s.clips()).map(|(_, c)| c).find(|c| self.edit.media[c.media].link.as_ref().is_some_and(|l| l.path == *path));
            missing.push(format!("{} in {space}", clip.map_or(file_name(path), |c| c.shot.as_deref().unwrap_or(&c.name))));
        }
        if !missing.is_empty() {
            missing.dedup();
            let more = missing.len().saturating_sub(5);
            return Err(format!("tick \"Show all\" under Color (vcm: --show-all) and build again. Not in the short list: {}{}", missing[..missing.len() - more].join("; "), if more > 0 { format!("; and {more} more") } else { String::new() }));
        }
        let made = library.for_after_effects(every)?;
        let name = |id: &str| made.space(id).map(str::to_string).ok_or(format!("the config for After Effects has no {id}"));
        let (mut files, mut movies) = (BTreeMap::new(), BTreeMap::new());
        for (path, movie, space) in &used {
            let into = if *movie { &mut movies } else { &mut files };
            // Through a raw view every file shows its bare numbers, whatever it is.
            if space != view && !made.data(space) && made.space(view) != Some(&made.linear) {
                into.insert(absolute(Path::new(path))?, name(space)?);
            }
        }
        // A reference movie that is also a clip is converted in both places.
        movies.extend(files.clone());
        Ok(Some((AeColor { config: String::new(), names: made.names.clone(), linear: made.linear.clone(), display: display.into(), view: look.into(), files, as_is: name(view)?, movies }, made.text, made.kind)))
    }

    /// One script that builds the sequences `seqs` in After Effects. `every`: with all colour spaces, not the short list.
    pub fn write_ae(&self, root: &Path, seqs: &[usize], every: bool) -> Result<Written> {
        self.chosen(seqs)?;
        let mut color = self.ae_color(seqs, every)?;
        let mut edit = (*self.edit).clone();
        for l in edit.media.iter_mut().filter_map(|m| m.link.as_mut()) {
            l.path = absolute(Path::new(&l.path))?;
        }
        let references = seqs.iter().filter_map(|i| Some((*i, self.movies.get(i)?))).map(|(seq, m)| absolute(Path::new(&m.path)).map(|path| ae::Reference { seq, path, offset: self.offset(seq) })).collect::<Result<Vec<_>>>()?;
        let one = seqs.len() == 1;
        let name = if one { self.title(seqs[0]) } else { self.name() };
        let title = if one { &edit.sequences[seqs[0]].name } else { &name };
        // Anything wrong shows before a folder is made.
        ae::script(&edit, seqs, title, &references, None)?;
        self.keep_received(root)?;
        let (dir, version) = next_version(&root.join("AfterEffects"))?;
        if let Some((color, text, kind)) = &mut color {
            let config = dir.join(format!("color_{kind}.ocio"));
            write_new(&config, text)?;
            color.config = absolute(&config)?.replace('\\', "/");
        }
        let script = ae::script(&edit, seqs, title, &references, color.as_ref().map(|c| &c.0))?;
        let file = dir.join(format!("{name}_{version}_build.jsx"));
        write_new(&file, &script)?;
        write_new(&dir.join(format!("{name}_{version}_check.txt")), &seqs.iter().map(|i| self.report(*i, App::Ae)).collect::<Vec<_>>().join("\n\n"))?;
        Ok(Written { dir, file, version, summary: String::new() })
    }
    /// The sequences `seqs` for one app: a script for After Effects and Resolve, an XML for Premiere.
    pub fn write_for(&self, app: App, root: &Path, seqs: &[usize], every: bool) -> Result<Written> {
        if app == App::Ae {
            return self.write_ae(root, seqs, every);
        }
        self.chosen(seqs)?;
        let mut edit = (*self.edit).clone();
        for l in edit.media.iter_mut().filter_map(|m| m.link.as_mut()) {
            l.path = absolute(Path::new(&l.path))?;
        }
        // Anything wrong shows before a folder is made.
        seqs.iter().try_for_each(|i| write::xml(&edit, &edit.sequences[*i], "").map(drop))?;
        self.keep_received(root)?;
        let (dir, version) = next_version(&root.join(app.name()))?;
        let name = if seqs.len() == 1 { self.title(seqs[0]) } else { self.name() };
        let (mut made, mut check) = (Vec::new(), String::new());
        for i in seqs {
            let title = format!("{}_{version}", self.title(*i));
            let file = dir.join(format!("{title}.xml"));
            let (xml, lost) = write::xml(&edit, &edit.sequences[*i], &title)?;
            write_new(&file, &xml)?;
            let _ = writeln!(check, "{}", self.report(*i, app));
            lost.iter().for_each(|l| { let _ = writeln!(check, "  XML: {l}"); });
            check.push('\n');
            made.push((*i, title, absolute(&file)?.replace('\\', "/")));
        }
        write_new(&dir.join(format!("{name}_{version}_check.txt")), &check)?;
        let file = if app == App::Resolve {
            let file = dir.join(format!("{name}_{version}_import.lua"));
            write_new(&file, &resolve::script(&edit, &made, &absolute(&file)?.replace('\\', "/")))?;
            file
        } else if made.len() == 1 {
            dir.join(format!("{}.xml", made[0].1))
        } else {
            dir.clone()
        };
        Ok(Written { dir, file, version, summary: String::new() })
    }
    /// Movies of the sequences `seqs`: the edit in one piece, its shots one by one, or both. Like a
    /// package, a run that fails or is stopped leaves nothing behind.
    pub fn write_exports(&self, root: &Path, seqs: &[usize], options: &export::Options, tick: Progress) -> Result<Written> {
        self.chosen(seqs)?;
        if !(options.h264 || options.prores) || !(options.stringout || options.shots) {
            return Err("choose the edit or the shots, and H.264 or ProRes".into());
        }
        let prep = prep::PrepOptions { prefix: safe(&options.prefix), handles: options.handles, step: options.step, pad: options.pad };
        let (mut total, mut plans) = (0, Vec::new());
        for i in seqs {
            let s = &self.edit.sequences[*i];
            let mut shots = Vec::new();
            if options.shots {
                let clean = prep::prepare(&self.edit, *i, &prep).0;
                let q = &clean.sequences[0];
                let mut clips: Vec<Clip> = q.clips().map(|(_, c)| c.clone()).collect();
                clips.sort_by_key(|c| c.cut);
                for c in clips {
                    let r = export::range(&clean, q, &c, options.handles.max(0));
                    total += r.as_ref().map_or(0, |r| r.frames);
                    shots.push((c, r));
                }
                plans.push((*i, Some(clean), shots));
            } else {
                plans.push((*i, None, shots));
            }
            total += if options.stringout { s.duration() } else { 0 };
        }
        let linked = |i: usize| !self.shown_files(i).is_empty();
        if total == 0 || !seqs.iter().any(|i| linked(*i)) {
            return Err("there is no footage to write from; give the footage folder first".into());
        }
        let (view, curve) = self.color.library.movie_view(&self.color.view).unwrap_or((&self.color.view, "bt709"));
        let (looks, bad) = self.looks(view);
        if let Some((p, e)) = bad.first() {
            return Err(format!("{} cannot be converted: {e}", file_name(p)));
        }
        let looks = Arc::new(looks);
        let converted = !looks.0.is_empty();
        let style = export::Style { looks: &looks, curve: if converted { curve } else { "bt709" }, h264: options.h264, prores: options.prores };
        self.keep_received(root)?;
        let (dir, version) = next_version(&root.join("Exports"))?;
        let made = self.fill_exports(&dir, &version, &plans, options, &style, view, total, tick);
        match made {
            Ok(summary) => Ok(Written { file: dir.clone(), dir, version, summary }),
            Err(e) => {
                // This folder was made a moment ago, by this call.
                let _ = std::fs::remove_dir_all(&dir);
                Err(e)
            }
        }
    }

    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn fill_exports(&self, dir: &Path, version: &str, plans: &[(usize, Option<Edit>, Vec<(Clip, Option<export::Range>)>)], options: &export::Options, style: &export::Style, view: &str, total: i64, tick: Progress) -> Result<String> {
        let (mut t, mut before) = (String::new(), 0);
        let _ = writeln!(t, "Color: {view}{}", if view != self.color.view { ", because a Rec.709 movie cannot hold the view you look through" } else { "" });
        for (path, _, _, r) in self.color_files().iter().filter(|f| f.3.space.is_none() && plans.iter().any(|p| self.shown_files(p.0).contains(&f.0))) {
            let _ = writeln!(t, "  COLOR UNKNOWN, left as it is: {} ({})", file_name(path), r.why);
        }
        for (i, clean, shots) in plans {
            let s = &self.edit.sequences[*i];
            let title = self.title(*i);
            let into = if plans.len() > 1 { dir.join(&title) } else { dir.to_path_buf() };
            std::fs::create_dir_all(&into).map_err(|e| e.to_string())?;
            let _ = writeln!(t, "\n{}", s.name);
            let kinds = [(style.h264, "H.264"), (style.prores, "ProRes 4444")].iter().filter(|k| k.0).map(|k| k.1).collect::<Vec<_>>().join(" and ");
            if options.stringout {
                let sound = self.movies.get(i).filter(|m| m.probe.audio && same_rate(m.probe.rate, s.rate)).map(|m| export::Sound { path: &m.path, at: self.offset(*i) as f64 / s.rate.as_f64() });
                export::stringout(&self.edit, *i, &into.join(format!("{title}_{version}_stringout")), style, sound.as_ref(), &|done, _| tick(before + done, total))?;
                before += s.duration();
                let _ = writeln!(t, "  {title}_{version}_stringout: {} frames, {kinds}, {}x{}, {}{}", s.duration(), s.width / 2 * 2, s.height / 2 * 2, fps(s.rate), if sound.is_some() { ", sound from the reference movie" } else { ", no sound" });
                let effects = s.clips().filter(|(_, c)| c.enabled && !c.effects.is_empty()).count();
                if effects > 0 {
                    let _ = writeln!(t, "    {effects} clip(s) have effects, which are not in it");
                }
                let missing = s.clips().filter(|(_, c)| { let m = &self.edit.media[c.media]; c.enabled && m.is_file() && m.link.is_none() }).count();
                if missing > 0 {
                    let _ = writeln!(t, "    OFFLINE: {missing} clip(s) have no footage and show a flat purple");
                }
            }
            let Some(clean) = clean else { continue };
            let q = &clean.sequences[0];
            for (c, r) in shots {
                let name = format!("{}_{version}", safe(c.shot.as_deref().unwrap_or(&c.name)));
                let Some(r) = r else {
                    let m = &clean.media[c.media];
                    let _ = writeln!(t, "  {name}: NOT WRITTEN, {} at {}", if !m.is_file() { "no file of its own" } else if m.link.is_none() { "offline" } else { "the file is shorter than the edit needs" }, q.tc(c.cut));
                    continue;
                };
                let folder = into.join("shots");
                std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
                export::shot(clean, q, c, r, &folder.join(&name), style, &|done, _| tick(before + done, total))?;
                before += r.frames;
                let short = if clean.media[c.media].still { ", still" } else if r.head < options.handles || r.tail < options.handles { ", HANDLES SHORT" } else { "" };
                let _ = writeln!(t, "  shots/{name}: {} frames, from {} frame {}, handles {} and {}{short}", r.frames, write::file_label(clean, c), r.first, r.head, r.tail);
            }
        }
        write_new(&dir.join("export.txt"), &t)?;
        Ok(t)
    }
    fn chosen(&self, seqs: &[usize]) -> Result<()> {
        if seqs.is_empty() {
            return Err("tick at least one sequence".into());
        }
        seqs.iter().try_for_each(|i| self.usable(*i))
    }
    fn keep_received(&self, root: &Path) -> Result<()> {
        self.paths.iter().try_for_each(|p| keep_received(p, root))
    }

    /// The clean conform package; with several sequences, one folder each in the same version. A run
    /// that fails or is stopped leaves no half package behind.
    pub fn write_prep(&self, root: &Path, seqs: &[usize], options: &prep::PrepOptions, tick: Progress) -> Result<Written> {
        self.chosen(seqs)?;
        let options = prep::PrepOptions { prefix: safe(&options.prefix), ..options.clone() };
        let clean: Vec<_> = seqs.iter().map(|i| (*i, prep::prepare(&self.edit, *i, &options))).collect();
        if let Some((i, _)) = clean.iter().find(|(_, (c, _))| c.sequences[0].duration() == 0) {
            return Err(format!("nothing is left of \"{}\" after cleaning; every clip was hidden, switched off or a title", self.edit.sequences[*i].name));
        }
        self.keep_received(root)?;
        let (dir, version) = next_version(&root.join("Prep"))?;
        let total: i64 = clean.iter().map(|(_, (c, _))| c.sequences[0].duration()).sum();
        let (mut before, mut summary) = (0, String::new());
        for (i, (edit, changes)) in &clean {
            let part = |done: i64, _: i64| tick(before + done, total);
            let title = self.title(*i);
            let into = if seqs.len() > 1 { dir.join(&title) } else { dir.clone() };
            let made = std::fs::create_dir_all(&into).map_err(|e| e.to_string()).and_then(|_| self.fill_prep(*i, &into, &format!("{title}_{version}"), edit, changes, &options, &part));
            match made {
                Ok(text) => summary += &text,
                Err(e) => {
                    // This folder was made a moment ago, by this call.
                    let _ = std::fs::remove_dir_all(&dir);
                    return Err(e);
                }
            }
            before += edit.sequences[0].duration();
        }
        Ok(Written { file: dir.clone(), dir, version, summary })
    }

    #[allow(clippy::too_many_arguments)]
    fn fill_prep(&self, seq: usize, dir: &Path, title: &str, clean: &Edit, changes: &[prep::Change], options: &prep::PrepOptions, tick: Progress) -> Result<String> {
        let s = &clean.sequences[0];
        let shots = s.clips().filter(|(_, c)| c.shot.as_ref().is_some_and(|n| !n.contains("_L"))).count();
        let mut t = format!("\nPrep: {}, {shots} shot(s) on {} track(s), {} change(s)\n", self.edit.sequences[seq].name, s.tracks.len(), changes.len());
        changes.iter().for_each(|c| { let _ = writeln!(t, "  {} {}: {}", s.tc(c.frame), c.clip, c.what); });
        for i in 0..s.tracks.len() {
            write_new(&dir.join(format!("{title}_V{}.edl", i + 1)), &write::edl(clean, s, i, &format!("{title}_V{}", i + 1)))?;
        }
        let (xml, lost) = write::xml(clean, s, title)?;
        lost.iter().for_each(|l| { let _ = writeln!(t, "  XML: {l}"); });
        write_new(&dir.join(format!("{title}.xml")), &xml)?;
        write_new(&dir.join(format!("{title}_shots.csv")), &write::shot_list(clean, s, options.handles))?;
        let offset = self.offset(seq);
        let picture = match self.movies.get(&seq) {
            Some(m) if m.bars == Bars::default() && same_rate(m.probe.rate, s.rate) => Some(render::Picture::Movie { path: &m.path, offset }),
            _ if clean.media.iter().any(|m| m.link.is_some()) => Some(render::Picture::Footage),
            _ => None,
        };
        match picture {
            Some(p) => {
                let _ = writeln!(t, "  reference movies made from {}", if matches!(p, render::Picture::Footage) { "the footage (no repositions, effects or sound)" } else { "the editor's movie" });
                let (view, curve) = self.color.library.movie_view(&self.color.view).unwrap_or((&self.color.view, "bt709"));
                let (looks, bad) = self.looks(view);
                let theirs: Vec<&str> = match &p { render::Picture::Footage => self.shown_files(seq), _ => self.movies.get(&seq).map(|m| m.path.as_str()).into_iter().collect() };
                // A movie of pictures left as they are keeps the ordinary label.
                let converted = theirs.iter().any(|p| looks.get(p).is_some());
                if converted {
                    let _ = writeln!(t, "  their color: {view}{}", if view != self.color.view { ", because a Rec.709 movie cannot hold the view you look through" } else { "" });
                    if self.color.library.movie_view(&self.color.view).is_none() {
                        t.push_str("  WRONG LABEL: this config has only HDR or cinema views, and the movies are marked Rec.709\n");
                    }
                }
                for (path, _, _, r) in self.color_files().iter().filter(|f| theirs.contains(&f.0) && f.3.space.is_none()) {
                    let _ = writeln!(t, "  COLOR UNKNOWN, left as it is: {} ({})", file_name(path), r.why);
                }
                bad.iter().for_each(|(p, e)| { let _ = writeln!(t, "  NOT CONVERTED {}: {e}", file_name(p)); });
                let (c, b) = (dir.join(format!("{title}_REF_clean.mp4")), dir.join(format!("{title}_REF_data.mp4")));
                render::reference(clean, s, &p, &render::Outputs { clean: &c, burnin: &b, title, looks: &looks, curve: if converted { curve } else { "bt709" } }, tick)?;
            }
            None => t.push_str("  no reference movie: give the footage or the editor's movie to get one\n"),
        }
        write_new(&dir.join(format!("{title}_report.txt")), &format!("{}{t}", self.report(seq, App::Resolve)))?;
        Ok(t)
    }

    fn footage_size(&self) -> Option<(u32, u32)> {
        let mut all = self.plain.media.iter().filter_map(|m| m.link.as_ref()).map(|l| (l.probe.width, l.probe.height));
        let first = all.next().filter(|s| s.0 > 0 && s.1 > 0)?;
        all.all(|s| s == first).then_some(first)
    }

    fn shots_view(&self) -> ShotsView {
        let rows = &self.swaps[self.seq];
        let row = |r: &Swap| {
            let c = &self.plain.sequences[self.seq].tracks[r.track].clips[r.clip];
            let state = match r.file {
                Some(_) if r.sure => "new",
                Some(_) => "check",
                None if !r.could.is_empty() => "unclear",
                None => "original",
            };
            ShotRow {
                track: r.track,
                clip: r.clip,
                name: c.name.clone(),
                plate: r.plate.clone(),
                cut: c.cut,
                tc: self.edit.sequences[self.seq].tc(c.cut),
                frames: c.len(),
                file: r.file,
                versions: r.file.map_or(vec![], |i| swap::versions(&self.renders, i)),
                could: r.could.clone(),
                by_hand: r.by_hand,
                state,
                note: r.note.clone(),
            }
        };
        let mut out: Vec<ShotRow> = rows.iter().map(row).collect();
        out.sort_by_key(|r| (r.cut, r.track));
        ShotsView {
            folders: self.shots.iter().map(|p| p.display().to_string()).collect(),
            replaced: rows.iter().filter(|r| r.file.is_some()).count(),
            rows: out,
            files: self.renders.iter().enumerate().map(|(i, r)| FileView { path: r.path.clone(), label: r.label.clone(), version: r.version, frames: r.frames(), size: format!("{}x{}", r.probe.width, r.probe.height), used: rows.iter().filter(|x| x.file == Some(i)).count() }).collect(),
        }
    }

    /// What a window needs to draw.
    pub fn view(&self) -> View {
        let s = &self.edit.sequences[self.seq];
        let facts = &self.facts[self.seq];
        let level = |l: Level| if l == Level::Risky { "risky" } else { "change" };
        let mut items: Vec<Item> = Vec::new();
        if let Some(l) = &self.link {
            let place = |name: &str| {
                let found = s.clips().find(|(_, c)| { let m = &self.edit.media[c.media]; m.name == name || m.path.as_deref().is_some_and(|p| file_name(p) == name) });
                found.map(|(t, c)| (t + 1, c.cut))
            };
            // A file only another sequence uses is not this sequence's problem; one inside a nest is.
            let nests = s.clips().any(|(_, c)| matches!(self.edit.media[c.media].kind, MediaKind::Nested(_)));
            for m in &l.missing {
                let Some((track, frame)) = place(m).or(nests.then_some((0, 0))) else { continue };
                items.push(Item { kind: "missing", track, frame, tc: if track > 0 { s.tc(frame) } else { String::new() }, clip: m.clone(), what: "Not found in the footage folder".into(), action: "Built as an offline placeholder".into() });
            }
            for (m, files) in &l.ambiguous {
                let Some((track, frame)) = place(m).or(nests.then_some((0, 0))) else { continue };
                items.push(Item { kind: "missing", track, frame, tc: if track > 0 { s.tc(frame) } else { String::new() }, clip: m.clone(), what: format!("{} files could be this one", files.len()), action: files.join("\n") });
            }
            for n in &l.notes {
                items.push(Item { kind: "change", track: 0, frame: 0, tc: String::new(), clip: String::new(), what: n.clone(), action: String::new() });
            }
        }
        for f in self.flags(self.seq, self.app) {
            items.push(Item { kind: level(f.level), track: f.track, frame: f.frame, tc: if f.track > 0 { s.tc(f.frame) } else { String::new() }, clip: f.clip.clone(), what: f.what.clone(), action: f.action.clone() });
        }
        if let Some(r) = &facts.cuts {
            for c in &r.cuts {
                let (what, action) = match c.state {
                    CutState::Ok => continue,
                    CutState::Off(d) => (format!("Movie cuts {} frame{} {}", d.abs(), if d.abs() == 1 { "" } else { "s" }, if d > 0 { "later" } else { "earlier" }), "Look at this cut before going on"),
                    CutState::NotSeen => ("No visible change in the movie at this cut".into(), "Two similar shots, or a cut the movie does not have"),
                };
                items.push(Item { kind: "reference", track: 0, frame: c.frame, tc: s.tc(c.frame), clip: c.shot.clone(), what, action: action.into() });
            }
            for (c, _) in facts.pictures.iter().filter(|p| p.1 < ALIKE) {
                items.push(Item { kind: "reference", track: 0, frame: c.cut, tc: s.tc(c.cut), clip: c.name.clone(), what: "Linked picture does not look like the movie".into(), action: "Wrong take, slipped shot, resize, grade or temp VFX".into() });
            }
            if self.movie_short(self.seq) > 0 {
                items.push(Item { kind: "reference", track: 0, frame: r.movie_frames - r.offset, tc: s.tc(r.movie_frames - r.offset), clip: String::new(), what: format!("The movie ends {} frames before the edit", self.movie_short(self.seq)), action: String::new() });
            }
        }
        let tracks = s.tracks.iter().enumerate().map(|(t, track)| {
            let clips = track.clips.iter().enumerate().map(|(at, c)| {
                let m = &self.edit.media[c.media];
                let mut state = if self.link.is_some() && m.is_file() && m.link.is_none() { "missing" } else { "ok" };
                for i in items.iter().filter(|i| i.track == t + 1 && i.frame == c.cut) {
                    if i.kind == "risky" || (i.kind == "change" && state == "ok") {
                        state = i.kind;
                    }
                }
                Block { from: c.rec_in, to: c.rec_out, cut: c.cut, name: c.name.clone(), tc: s.tc(c.cut), state, enabled: c.enabled && track.enabled, new: self.swaps[self.seq].iter().any(|r| r.track == t && r.clip == at && r.file.is_some()), offline: !matches!(m.kind, MediaKind::Black | MediaKind::Color(_) | MediaKind::Nested(_)) && m.link.is_none(), source: write::file_label(&self.edit, c), source_tc: timecode(write::source_tc(&self.edit, s, c, c.cut.clamp(c.rec_in, c.rec_out - 1)), s.rate, s.drop) }
            });
            clips.collect()
        });
        View {
            path: self.paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n"),
            file: match &self.paths[..] {
                [one] => file_name(&one.to_string_lossy()).to_string(),
                many => format!("{} edits", many.len()),
            },
            format: self.edit.format.clone(),
            sequences: self.edit.sequences.iter().enumerate().map(|(i, s)| {
                let f = &self.facts[i];
                let missing = |c: &Clip| { let m = &self.edit.media[c.media]; m.is_file() && m.link.is_none() };
                SeqView {
                    name: s.name.clone(),
                    file: file_name(&self.paths[self.from[i]].to_string_lossy()).to_string(),
                    nested: s.nested,
                    empty: s.duration() == 0,
                    length: timecode(s.duration(), s.rate, false),
                    risky: self.flags(i, self.app).iter().filter(|f| f.level == Level::Risky).count(),
                    missing: if self.link.is_some() { s.clips().filter(|(_, c)| missing(c)).count() } else { 0 },
                    reference: self.movies.contains_key(&i),
                    off: f.cuts.as_ref().map_or(0, |r| r.count(|c| *c != CutState::Ok)) + f.pictures.iter().filter(|p| p.1 < ALIKE).count(),
                }
            }).collect(),
            seq: self.seq,
            app: self.app,
            size: format!("{}x{}", s.width, s.height),
            fps: fps(s.rate),
            rate: s.rate.as_f64(),
            width: s.width,
            height: s.height,
            marks: facts.cuts.as_ref().map_or(vec![], |r| {
                let own = r.cuts.iter().filter_map(|c| match c.state { CutState::Ok => Some((c.frame, "ok")), CutState::Off(d) => Some((c.frame + d, "off")), CutState::NotSeen => None });
                own.chain(r.extra.iter().map(|f| (*f, "extra"))).collect()
            }),
            rate_guessed: self.edit.rate_guessed,
            size_guessed: self.edit.size_guessed,
            rate_silent: self.silent.0,
            size_silent: self.silent.1,
            footage_size: self.footage_size(),
            frames: s.duration(),
            length: timecode(s.duration(), s.rate, false),
            start: s.tc(0),
            nominal: nominal(s.rate),
            start_frame: s.start_tc,
            drop: s.drop,
            tracks: tracks.collect(),
            media: self.link.as_ref().zip(self.media.as_ref()).map(|(l, p)| MediaView { path: p.display().to_string(), linked: l.linked.len(), total: l.linked.len() + l.missing.len() + l.ambiguous.len() }),
            shots: (!self.renders.is_empty()).then(|| self.shots_view()),
            reference: self.movies.get(&self.seq).map(|m| {
                let ok = facts.cuts.as_ref().map_or(0, |r| r.count(|c| *c == CutState::Ok));
                RefView { path: m.path.clone(), compared: facts.cuts.is_some(), ok, total: facts.cuts.as_ref().map_or(0, |r| r.cuts.len()), fps: m.probe.rate.map(fps).unwrap_or_default() }
            }),
            color: self.color_view(),
            items,
            out: self.default_root().display().to_string(),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Written {
    pub dir: PathBuf,
    /// The file to run or open; the folder when there is no single one.
    pub file: PathBuf,
    pub version: String,
    #[serde(skip)]
    pub summary: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct View {
    pub path: String,
    pub file: String,
    pub format: String,
    pub sequences: Vec<SeqView>,
    pub seq: usize,
    pub app: App,
    pub size: String,
    pub fps: String,
    pub rate: f64,
    pub width: u32,
    pub height: u32,
    /// Where the reference movie changes picture, in sequence frames: `ok`, `off` or `extra`.
    pub marks: Vec<(i64, &'static str)>,
    pub rate_guessed: bool,
    pub size_guessed: bool,
    /// The files do not say it, so it can be changed here.
    pub rate_silent: bool,
    pub size_silent: bool,
    /// Width and height of the footage, when it is all the same.
    pub footage_size: Option<(u32, u32)>,
    pub frames: i64,
    pub length: String,
    pub start: String,
    pub nominal: i64,
    pub start_frame: i64,
    pub drop: bool,
    pub tracks: Vec<Vec<Block>>,
    pub media: Option<MediaView>,
    pub shots: Option<ShotsView>,
    pub reference: Option<RefView>,
    pub color: ColorView,
    pub items: Vec<Item>,
    pub out: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct SeqView {
    pub name: String,
    pub file: String,
    pub nested: bool,
    pub empty: bool,
    pub length: String,
    pub risky: usize,
    /// Clips without their file; 0 while working offline on purpose.
    pub missing: usize,
    pub reference: bool,
    /// Cuts or pictures that do not match the reference.
    pub off: usize,
}
/// The new shots: the clips on one side, the files on the other.
#[derive(Clone, Debug, Serialize)]
pub struct ShotsView {
    pub folders: Vec<String>,
    pub replaced: usize,
    pub rows: Vec<ShotRow>,
    pub files: Vec<FileView>,
}
#[derive(Clone, Debug, Serialize)]
pub struct ShotRow {
    pub track: usize,
    pub clip: usize,
    pub name: String,
    pub plate: String,
    pub cut: i64,
    pub tc: String,
    pub frames: i64,
    /// Index into `files`; also in `versions` (newest first) and `could`.
    pub file: Option<usize>,
    pub versions: Vec<usize>,
    pub could: Vec<usize>,
    pub by_hand: bool,
    /// `new`, `check` (its place is an assumption), `unclear` or `original`.
    pub state: &'static str,
    pub note: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct FileView {
    pub path: String,
    pub label: String,
    pub version: Option<u32>,
    pub frames: i64,
    pub size: String,
    /// How many clips show it.
    pub used: usize,
}
/// What is known about the colour of every file, and what can be chosen.
#[derive(Clone, Debug, Serialize)]
pub struct ColorView {
    /// The show's own config, if one is open.
    pub config: Option<String>,
    pub view: String,
    /// Files whose space nobody knows.
    pub unknown: usize,
    pub files: Vec<ColorFile>,
    pub spaces: Vec<Entry>,
    pub views: Vec<Entry>,
}
#[derive(Clone, Debug, Serialize)]
pub struct ColorFile {
    pub path: String,
    pub folder: String,
    pub name: String,
    pub space: Option<String>,
    pub why: String,
    pub hint: Option<String>,
    pub by_hand: bool,
    /// A reference movie.
    pub movie: bool,
}
/// One clip on the small timeline.
#[derive(Clone, Debug, Serialize)]
pub struct Block {
    pub from: i64,
    pub to: i64,
    pub cut: i64,
    pub name: String,
    pub tc: String,
    /// `ok`, `change`, `risky` or `missing`.
    pub state: &'static str,
    pub enabled: bool,
    /// Shows a new file.
    pub new: bool,
    /// No picture: a file that is not linked, or a title.
    pub offline: bool,
    pub source: String,
    pub source_tc: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct MediaView {
    pub path: String,
    pub linked: usize,
    pub total: usize,
}
#[derive(Clone, Debug, Serialize)]
pub struct RefView {
    pub path: String,
    /// False when the movie runs at another frame rate.
    pub compared: bool,
    pub ok: usize,
    pub total: usize,
    pub fps: String,
}
/// One line of the checks: `risky`, `change`, `missing` or `reference`.
#[derive(Clone, Debug, Serialize)]
pub struct Item {
    pub kind: &'static str,
    /// 1-based picture track; 0 when it is not about one clip.
    pub track: usize,
    pub frame: i64,
    pub tc: String,
    pub clip: String,
    pub what: String,
    pub action: String,
}

/// A frame rate as people write it: 23.98 and 47.95 are 24000/1001 and 48000/1001.
pub fn typed_rate(v: f64) -> FrameRate {
    let base = v.round();
    if base >= 10.0 && (v - base * 1000.0 / 1001.0).abs() < 0.007 { FrameRate::new(base as i64 * 1000, 1001) } else { FrameRate::from_f64(v) }
}

fn same_rate(movie: Option<FrameRate>, edit: FrameRate) -> bool {
    movie.is_some_and(|r| (r.as_f64() - edit.as_f64()).abs() < 0.001)
}

pub fn safe(name: &str) -> String {
    let n: String = name.chars().map(|c| if c.is_alphanumeric() || "-_.".contains(c) { c } else { '_' }).collect();
    if n.is_empty() { "edit".into() } else { n }
}

fn absolute(p: &Path) -> Result<String> {
    std::path::absolute(p).map(|p| p.to_string_lossy().into_owned()).map_err(|e| e.to_string())
}

fn write_new(path: &Path, text: &str) -> Result<()> {
    use std::io::Write;
    std::fs::OpenOptions::new().write(true).create_new(true).open(path).and_then(|mut f| f.write_all(text.as_bytes())).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// The first `v###` folder that does not exist yet, created.
fn next_version(parent: &Path) -> Result<(PathBuf, String)> {
    std::fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    for n in 1..10_000 {
        let v = format!("v{n:03}");
        match std::fs::create_dir(parent.join(&v)) {
            Ok(()) => return Ok((parent.join(&v), v)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("cannot create {}: {e}", parent.join(&v).display())),
        }
    }
    Err("too many versions".into())
}

/// Keep the edit exactly as it was received; a changed file with the same name is kept beside it.
fn keep_received(edit: &Path, root: &Path) -> Result<()> {
    let dir = root.join("_received");
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let bytes = std::fs::read(edit).map_err(|e| e.to_string())?;
    let name = edit.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    for n in 1..10_000 {
        let target = dir.join(if n == 1 { name.clone() } else { format!("{n}_{name}") });
        match std::fs::read(&target) {
            Ok(old) if old == bytes => return Ok(()),
            Ok(_) => continue,
            Err(_) => {
                use std::io::Write;
                return std::fs::OpenOptions::new().write(true).create_new(true).open(&target).and_then(|mut f| f.write_all(&bytes)).map_err(|e| format!("cannot write {}: {e}", target.display()));
            }
        }
    }
    Ok(())
}
