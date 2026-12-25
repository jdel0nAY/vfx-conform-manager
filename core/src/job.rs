//! One edit being worked on: open it, choose a sequence, point at footage and a reference movie, then
//! write. The command line and the window both sit on this, so they cannot disagree.
use crate::preflight::{Flag, Level, fps};
use crate::refcheck::{self, Bars, CutState, RefReport};
use crate::*;
use serde::Serialize;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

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

pub struct Job {
    pub path: PathBuf,
    asked: ReadOptions,
    /// As read, before any linking.
    received: Edit,
    pub edit: Edit,
    pub seq: usize,
    media: Option<PathBuf>,
    link: Option<link::LinkReport>,
    notes: Vec<String>,
    movie: Option<Movie>,
    cuts: Option<RefReport>,
    pictures: Vec<(Clip, f64)>,
    pub flags: Vec<Flag>,
}

/// A linked shot below this likeness does not show what the movie shows.
const ALIKE: f64 = 0.6;

impl Job {
    /// `asked` is what the person said about the file; it is only used where the file is silent.
    pub fn open(path: &Path, asked: ReadOptions) -> Result<Job> {
        let received = read_edit(path, &asked)?;
        let seq = received.sequences.iter().position(|s| !s.nested && s.duration() > 0).or(received.sequences.iter().position(|s| s.duration() > 0)).ok_or("this file has no picture edit in it")?;
        let mut job = Job { path: path.into(), asked, edit: received.clone(), received, seq, media: None, link: None, notes: vec![], movie: None, cuts: None, pictures: vec![], flags: vec![] };
        job.refresh()?;
        Ok(job)
    }
    pub fn set_sequence(&mut self, seq: usize) -> Result<()> {
        let s = self.received.sequences.get(seq).ok_or(format!("there is no sequence {}", seq + 1))?;
        if s.duration() == 0 {
            return Err(format!("the sequence \"{}\" has no picture", s.name));
        }
        self.seq = seq;
        self.refresh()
    }
    /// A folder, or any file in it. `None` works offline.
    pub fn set_media(&mut self, place: Option<&Path>) -> Result<()> {
        let before = std::mem::replace(&mut self.media, place.map(Into::into));
        self.refresh().inspect_err(|_| self.media = before)
    }
    /// The editor's movie, with the height of its burn-in bars if it has any.
    pub fn set_reference(&mut self, movie: Option<(&str, Bars)>, tick: Progress) -> Result<()> {
        let Some((path, bars)) = movie else {
            self.movie = None;
            return self.refresh();
        };
        let probe = media::probe(path)?;
        // The movie knows the frame rate and size when the list does not say.
        if (self.received.rate_guessed || self.received.size_guessed) && probe.rate.is_some() {
            let known = ReadOptions { rate: self.asked.rate.or(probe.rate), size: self.asked.size.or(Some((probe.width, probe.height.saturating_sub(bars.top + bars.bottom)))) };
            self.received = read_edit(&self.path, &known)?;
            self.seq = self.seq.min(self.received.sequences.len() - 1);
        }
        let rate = self.received.sequences[self.seq].rate;
        let frames = if same_rate(probe.rate, rate) { refcheck::thumbnails(path, rate, bars, probe.frames.unwrap_or(0), tick)? } else { vec![] };
        self.movie = Some(Movie { path: path.into(), probe, bars, frames });
        self.refresh()
    }
    /// Say the frame rate or size the file does not state.
    pub fn set_known(&mut self, asked: ReadOptions) -> Result<()> {
        self.received = read_edit(&self.path, &asked)?;
        self.asked = asked;
        self.refresh()
    }

    fn refresh(&mut self) -> Result<()> {
        let mut edit = self.received.clone();
        let link = self.media.as_deref().map(|m| link::link(&mut edit, m, &media::probe)).transpose()?;
        self.notes = link::settle_offline(&mut edit);
        self.link = link;
        self.flags = preflight::check(&edit, self.seq);
        self.cuts = None;
        self.pictures.clear();
        let s = &edit.sequences[self.seq];
        if let Some(m) = self.movie.as_ref().filter(|m| !m.frames.is_empty() && same_rate(m.probe.rate, s.rate)) {
            let hint = m.probe.start_tc.map(|tc| s.start_tc - tc).filter(|o| *o >= 0 && *o < m.frames.len() as i64);
            let r = refcheck::compare(s, &m.frames, hint);
            if self.media.is_some() {
                self.pictures = refcheck::pictures(&edit, s, &m.frames, r.offset);
            }
            self.cuts = Some(r);
        }
        self.edit = edit;
        Ok(())
    }

    fn sequence(&self) -> &Sequence {
        &self.edit.sequences[self.seq]
    }
    /// File name of the edit, safe to use in new file names.
    pub fn name(&self) -> String {
        safe(&self.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default())
    }
    /// Where things go unless told otherwise: `EDITNAME_conform`, beside the edit.
    pub fn default_root(&self) -> PathBuf {
        self.path.with_file_name(format!("{}_conform", self.name()))
    }

    /// Everything known so far, as text.
    pub fn report(&self) -> String {
        let mut t = String::new();
        let s = self.sequence();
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
        let count = |l| self.flags.iter().filter(|f| f.level == l).count();
        let _ = writeln!(t, "\nCheck for After Effects: {} risky, {} will change", count(Level::Risky), count(Level::WillChange));
        for f in &self.flags {
            let place = if f.track == 0 { "whole edit".into() } else { format!("V{} {} {}", f.track, s.tc(f.frame), f.clip) };
            let _ = writeln!(t, "  {}  {place}: {}. {}", if f.level == Level::Risky { "RISKY " } else { "change" }, f.what, f.action);
        }
        let Some(m) = &self.movie else { return t };
        let Some(r) = &self.cuts else {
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
            let _ = writeln!(t, "  the movie also jumps at {} place(s) the edit does not cut: {}{}", r.extra.len(), r.extra.iter().take(12).map(|f| s.tc(*f)).collect::<Vec<_>>().join(" "), if r.extra.len() > 12 { " ..." } else { "" });
        }
        if self.movie_short() > 0 {
            let _ = writeln!(t, "  the movie ends {} frames before the edit", self.movie_short());
        }
        if self.media.is_some() {
            let bad: Vec<_> = self.pictures.iter().filter(|x| x.1 < ALIKE).collect();
            let _ = writeln!(t, "  picture: {} of {} linked shots look like the movie", self.pictures.len() - bad.len(), self.pictures.len());
            bad.iter().for_each(|(c, v)| { let _ = writeln!(t, "  DIFFERENT {} {} (likeness {v:.2})", s.tc(c.cut), c.name); });
        }
        t
    }
    fn movie_short(&self) -> i64 {
        self.cuts.as_ref().map_or(0, |r| (self.sequence().duration() - (r.movie_frames - r.offset)).max(0))
    }

    /// The script that builds the edit in After Effects.
    pub fn write_ae(&self, root: &Path) -> Result<Written> {
        let mut edit = self.edit.clone();
        for l in edit.media.iter_mut().filter_map(|m| m.link.as_mut()) {
            l.path = absolute(Path::new(&l.path))?;
        }
        let offset = self.cuts.as_ref().map_or(0, |r| r.offset);
        let reference = self.movie.as_ref().map(|m| absolute(Path::new(&m.path)).map(|path| ae::Reference { path, offset })).transpose()?;
        let script = ae::script(&edit, self.seq, reference.as_ref())?;
        keep_received(&self.path, root)?;
        let (dir, version) = next_version(&root.join("AfterEffects"))?;
        let name = self.name();
        let file = dir.join(format!("{name}_{version}_build.jsx"));
        write_new(&file, &script)?;
        write_new(&dir.join(format!("{name}_{version}_check.txt")), &self.report())?;
        Ok(Written { dir, file, version, summary: String::new() })
    }

    /// The clean conform package. A run that fails or is stopped leaves no half package behind.
    pub fn write_prep(&self, root: &Path, options: &prep::PrepOptions, tick: Progress) -> Result<Written> {
        let options = prep::PrepOptions { prefix: safe(&options.prefix), ..options.clone() };
        let (clean, changes) = prep::prepare(&self.edit, self.seq, &options);
        let s = &clean.sequences[0];
        if s.duration() == 0 {
            return Err("nothing is left after cleaning; every clip was hidden, switched off or a title".into());
        }
        keep_received(&self.path, root)?;
        let (dir, version) = next_version(&root.join("Prep"))?;
        let done = self.fill_prep(&dir, &version, &clean, &changes, &options, tick);
        if done.is_err() {
            // This folder was made a moment ago, by this call.
            let _ = std::fs::remove_dir_all(&dir);
        }
        done
    }

    fn fill_prep(&self, dir: &Path, version: &str, clean: &Edit, changes: &[prep::Change], options: &prep::PrepOptions, tick: Progress) -> Result<Written> {
        let s = &clean.sequences[0];
        let shots = s.clips().filter(|(_, c)| c.shot.as_ref().is_some_and(|n| !n.contains("_L"))).count();
        let mut t = format!("\nPrep: {shots} shot(s) on {} track(s), {} change(s)\n", s.tracks.len(), changes.len());
        changes.iter().for_each(|c| { let _ = writeln!(t, "  {} {}: {}", s.tc(c.frame), c.clip, c.what); });
        let title = format!("{}_{version}", self.name());
        for i in 0..s.tracks.len() {
            write_new(&dir.join(format!("{title}_V{}.edl", i + 1)), &write::edl(clean, s, i, &format!("{title}_V{}", i + 1)))?;
        }
        let (xml, lost) = write::xml(clean, s, &title)?;
        lost.iter().for_each(|l| { let _ = writeln!(t, "  XML: {l}"); });
        write_new(&dir.join(format!("{title}.xml")), &xml)?;
        write_new(&dir.join(format!("{title}_shots.csv")), &write::shot_list(clean, s, options.handles))?;
        let offset = self.cuts.as_ref().map_or(0, |r| r.offset);
        let picture = match &self.movie {
            Some(m) if m.bars == Bars::default() && same_rate(m.probe.rate, s.rate) => Some(render::Picture::Movie { path: &m.path, offset }),
            _ if clean.media.iter().any(|m| m.link.is_some()) => Some(render::Picture::Footage),
            _ => None,
        };
        match picture {
            Some(p) => {
                let _ = writeln!(t, "  reference movies made from {}", if matches!(p, render::Picture::Footage) { "the footage (no repositions, effects or sound)" } else { "the editor's movie" });
                let (c, b) = (dir.join(format!("{title}_REF_clean.mp4")), dir.join(format!("{title}_REF_data.mp4")));
                render::reference(clean, s, &p, &render::Outputs { clean: &c, burnin: &b, title: &title }, tick)?;
            }
            None => t.push_str("  no reference movie: give the footage or the editor's movie to get one\n"),
        }
        write_new(&dir.join(format!("{title}_report.txt")), &format!("{}{t}", self.report()))?;
        Ok(Written { dir: dir.into(), file: dir.into(), version: version.into(), summary: t })
    }

    /// What a window needs to draw.
    pub fn view(&self) -> View {
        let s = self.sequence();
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
        for f in &self.flags {
            items.push(Item { kind: level(f.level), track: f.track, frame: f.frame, tc: if f.track > 0 { s.tc(f.frame) } else { String::new() }, clip: f.clip.clone(), what: f.what.clone(), action: f.action.clone() });
        }
        if let Some(r) = &self.cuts {
            for c in &r.cuts {
                let (what, action) = match c.state {
                    CutState::Ok => continue,
                    CutState::Off(d) => (format!("Movie cuts {} frame{} {}", d.abs(), if d.abs() == 1 { "" } else { "s" }, if d > 0 { "later" } else { "earlier" }), "Look at this cut before going on"),
                    CutState::NotSeen => ("No visible change in the movie at this cut".into(), "Two similar shots, or a cut the movie does not have"),
                };
                items.push(Item { kind: "reference", track: 0, frame: c.frame, tc: s.tc(c.frame), clip: c.shot.clone(), what, action: action.into() });
            }
            for (c, _) in self.pictures.iter().filter(|p| p.1 < ALIKE) {
                items.push(Item { kind: "reference", track: 0, frame: c.cut, tc: s.tc(c.cut), clip: c.name.clone(), what: "Linked picture does not look like the movie".into(), action: "Wrong take, slipped shot, resize, grade or temp VFX".into() });
            }
            if self.movie_short() > 0 {
                items.push(Item { kind: "reference", track: 0, frame: r.movie_frames - r.offset, tc: s.tc(r.movie_frames - r.offset), clip: String::new(), what: format!("The movie ends {} frames before the edit", self.movie_short()), action: String::new() });
            }
        }
        let tracks = s.tracks.iter().enumerate().map(|(t, track)| {
            let clips = track.clips.iter().map(|c| {
                let m = &self.edit.media[c.media];
                let mut state = if self.link.is_some() && m.is_file() && m.link.is_none() { "missing" } else { "ok" };
                for i in items.iter().filter(|i| i.track == t + 1 && i.frame == c.cut) {
                    if i.kind == "risky" || (i.kind == "change" && state == "ok") {
                        state = i.kind;
                    }
                }
                Block { from: c.rec_in, to: c.rec_out, cut: c.cut, name: c.name.clone(), tc: s.tc(c.cut), state, enabled: c.enabled && track.enabled, source: write::file_label(&self.edit, c), source_tc: timecode(write::source_tc(&self.edit, s, c, c.cut.clamp(c.rec_in, c.rec_out - 1)), s.rate, s.drop) }
            });
            clips.collect()
        });
        View {
            path: self.path.display().to_string(),
            file: self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            format: self.edit.format.clone(),
            sequences: self.edit.sequences.iter().map(|s| SeqView { name: s.name.clone(), nested: s.nested, empty: s.duration() == 0 }).collect(),
            seq: self.seq,
            size: format!("{}x{}", s.width, s.height),
            fps: fps(s.rate),
            rate_guessed: self.edit.rate_guessed,
            size_guessed: self.edit.size_guessed,
            frames: s.duration(),
            length: timecode(s.duration(), s.rate, false),
            start: s.tc(0),
            nominal: nominal(s.rate),
            start_frame: s.start_tc,
            drop: s.drop,
            tracks: tracks.collect(),
            media: self.link.as_ref().zip(self.media.as_ref()).map(|(l, p)| MediaView { path: p.display().to_string(), linked: l.linked.len(), total: l.linked.len() + l.missing.len() + l.ambiguous.len() }),
            reference: self.movie.as_ref().map(|m| {
                let ok = self.cuts.as_ref().map_or(0, |r| r.count(|c| *c == CutState::Ok));
                RefView { path: m.path.clone(), compared: self.cuts.is_some(), ok, total: self.cuts.as_ref().map_or(0, |r| r.cuts.len()), fps: m.probe.rate.map(fps).unwrap_or_default() }
            }),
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
    pub size: String,
    pub fps: String,
    pub rate_guessed: bool,
    pub size_guessed: bool,
    pub frames: i64,
    pub length: String,
    pub start: String,
    pub nominal: i64,
    pub start_frame: i64,
    pub drop: bool,
    pub tracks: Vec<Vec<Block>>,
    pub media: Option<MediaView>,
    pub reference: Option<RefView>,
    pub items: Vec<Item>,
    pub out: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct SeqView {
    pub name: String,
    pub nested: bool,
    pub empty: bool,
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
