//! `vcm`: the engine of VFX Conform Manager from the command line.
use std::path::{Path, PathBuf};
use vcm_core::preflight::Level;
use vcm_core::refcheck::{Bars, CutState};
use vcm_core::*;

const HELP: &str = "VFX Conform Manager (engine)

  vcm list  EDIT                      sequences in the file
  vcm check EDIT [options]            what will change or break, before anything is written
  vcm ae    EDIT [options]            a script that builds the edit in After Effects
  vcm prep  EDIT [options]            a clean conform package: EDLs, XML, shot list, reference movies

EDIT is an EDL, Final Cut or Premiere XML, FCPXML, AAF or OTIO file.

  --seq N          which sequence, as numbered by `list` (default 1)
  --media PATH     folder with the footage, or any file in it; leave out to work offline
  --ref MOVIE      the editor's reference movie
  --ref-bars T,B   pixels of burn-in bars to ignore at the top and bottom of that movie
  --fps N          frame rate, for a list that does not say (24, 23.976, 25, 29.97 ...)
  --size WxH       picture size, for a file that does not say
  --out FOLDER     where to write (default: EDITNAME_conform next to the edit)
  --prefix TEXT    shot name prefix for prep (default SH)
  --handles N      handles to check for in the shot list (default 8)

Footage and received files are only read. Existing files are never overwritten.";

struct Args {
    command: String,
    edit: PathBuf,
    options: std::collections::HashMap<String, String>,
}

fn args() -> Result<Args> {
    let mut it = std::env::args().skip(1);
    let command = it.next().unwrap_or_else(|| "help".into());
    if matches!(command.as_str(), "help" | "--help" | "-h") {
        println!("{HELP}");
        std::process::exit(0);
    }
    let edit = it.next().ok_or("give an edit file; see `vcm help`")?;
    let mut options = std::collections::HashMap::new();
    while let Some(k) = it.next() {
        let name = k.strip_prefix("--").filter(|n| ["seq", "media", "ref", "ref-bars", "fps", "size", "out", "prefix", "handles"].contains(n)).ok_or(format!("unknown option {k}; see `vcm help`"))?;
        options.insert(name.to_string(), it.next().ok_or(format!("{k} needs a value"))?);
    }
    Ok(Args { command, edit: edit.into(), options })
}

fn rate(text: &str) -> Result<FrameRate> {
    let v: f64 = text.parse().ok().filter(|v| (1.0..=240.0).contains(v)).ok_or(format!("{text} is not a frame rate"))?;
    Ok(FrameRate::from_f64(v))
}

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let a = args()?;
    let opt = |k: &str| a.options.get(k).map(String::as_str);
    let movie = opt("ref").map(|p| media::probe(p).map(|i| (p.to_string(), i))).transpose()?;
    let size = opt("size").map(|t| t.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))).ok_or(format!("{t} is not a size like 1920x1080"))).transpose()?;
    let bars = match opt("ref-bars") {
        Some(t) => t.split_once(',').and_then(|(x, y)| Some(Bars { top: x.parse().ok()?, bottom: y.parse().ok()? })).ok_or(format!("{t} is not TOP,BOTTOM"))?,
        None => Bars::default(),
    };
    let known = ReadOptions {
        rate: opt("fps").map(rate).transpose()?.or(movie.as_ref().and_then(|m| m.1.rate)),
        size: size.or(movie.as_ref().map(|m| (m.1.width, m.1.height.saturating_sub(bars.top + bars.bottom)))),
    };
    let mut edit = read_edit(&a.edit, &known)?;
    if a.command == "list" {
        println!("{} ({})", a.edit.display(), edit.format);
        for (i, s) in edit.sequences.iter().enumerate() {
            println!("{:>3}  {}{}  {}x{}  {}  {} track(s), {} clip(s), {} frames, from {}", i + 1, s.name, if s.nested { "  (nested)" } else { "" }, s.width, s.height, preflight::fps(s.rate), s.tracks.len(), s.clips().count(), s.duration(), s.tc(0));
        }
        return Ok(());
    }
    if !["check", "ae", "prep"].contains(&a.command.as_str()) {
        return Err(format!("unknown command {}; see `vcm help`", a.command));
    }
    let n: usize = opt("seq").unwrap_or("1").parse().map_err(|_| "--seq needs a number")?;
    let seq = n.checked_sub(1).filter(|i| *i < edit.sequences.len()).ok_or(format!("there is no sequence {n}; see `vcm list`"))?;
    if edit.sequences[seq].duration() == 0 {
        return Err(format!("the sequence \"{}\" has no picture", edit.sequences[seq].name));
    }
    let mut report = Text::default();
    let s = &edit.sequences[seq];
    report.line(format!("{} | {} | {}x{} | {} | {} frames from {}", edit.format, s.name, s.width, s.height, preflight::fps(s.rate), s.duration(), s.tc(0)));

    if let Some(folder) = opt("media") {
        let r = link::link(&mut edit, Path::new(folder), &media::probe)?;
        report.head(format!("Footage: {} linked, {} missing, {} unclear", r.linked.len(), r.missing.len(), r.ambiguous.len()));
        for (m, f) in r.linked.iter().filter(|(m, f)| !file_name(f).eq_ignore_ascii_case(m)) {
            report.line(format!("  by name   {m} -> {f}"));
        }
        r.missing.iter().for_each(|m| report.line(format!("  missing   {m}")));
        for (m, files) in &r.ambiguous {
            report.line(format!("  unclear   {m} could be:"));
            files.iter().for_each(|f| report.line(format!("              {f}")));
        }
        r.notes.iter().for_each(|m| report.line(format!("  note      {m}")));
    } else {
        report.head("Footage: offline".into());
    }
    let offline = link::settle_offline(&mut edit);
    offline.iter().for_each(|m| report.line(format!("  note      {m}")));

    let flags = preflight::check(&edit, seq);
    let count = |l| flags.iter().filter(|f| f.level == l).count();
    report.head(format!("Check for After Effects: {} risky, {} will change", count(Level::Risky), count(Level::WillChange)));
    for f in &flags {
        let place = if f.track == 0 { "whole edit".into() } else { format!("V{} {} {}", f.track, edit.sequences[seq].tc(f.frame), f.clip) };
        report.line(format!("  {}  {place}: {}. {}", if f.level == Level::Risky { "RISKY " } else { "change" }, f.what, f.action));
    }

    let mut offset = 0;
    if let Some((path, info)) = &movie {
        let s = &edit.sequences[seq];
        if info.rate.is_some_and(|r| (r.as_f64() - s.rate.as_f64()).abs() > 0.001) {
            report.head(format!("Reference: runs at {}, the edit at {}; its cuts cannot be compared frame by frame", info.rate.map(preflight::fps).unwrap_or_default(), preflight::fps(s.rate)));
        } else {
            let frames = refcheck::thumbnails(path, s.rate, bars)?;
            let hint = info.start_tc.map(|tc| s.start_tc - tc).filter(|o| *o >= 0 && *o < frames.len() as i64);
            let r = refcheck::compare(s, &frames, hint);
            offset = r.offset;
            report.head(format!("Reference: {} of {} cuts on the frame, {} off, {} with no visible change (edit starts at movie frame {})", r.count(|c| *c == CutState::Ok), r.cuts.len(), r.count(|c| matches!(c, CutState::Off(_))), r.count(|c| *c == CutState::NotSeen), r.offset));
            for c in &r.cuts {
                match c.state {
                    CutState::Ok => {}
                    CutState::Off(d) => report.line(format!("  OFF {d:+}    {} {}", s.tc(c.frame), c.shot)),
                    CutState::NotSeen => report.line(format!("  no change {} {}", s.tc(c.frame), c.shot)),
                }
            }
            if !r.extra.is_empty() {
                report.line(format!("  the movie also jumps at {} place(s) the edit does not cut: {}{}", r.extra.len(), r.extra.iter().take(12).map(|f| s.tc(*f)).collect::<Vec<_>>().join(" "), if r.extra.len() > 12 { " ..." } else { "" }));
            }
            if frames.len() as i64 - r.offset < s.duration() {
                report.line(format!("  the movie ends {} frames before the edit", s.duration() - (frames.len() as i64 - r.offset)));
            }
            if opt("media").is_some() {
                let shots = refcheck::pictures(&edit, s, &frames, r.offset);
                let bad: Vec<_> = shots.iter().filter(|x| x.1 < 0.6).collect();
                report.line(format!("  picture: {} of {} linked shots look like the movie", shots.len() - bad.len(), shots.len()));
                bad.iter().for_each(|(c, v)| report.line(format!("  DIFFERENT {} {} (likeness {v:.2})", s.tc(c.cut), c.name)));
            }
        }
    }
    if a.command == "check" {
        return Ok(());
    }

    let name = safe(&a.edit.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
    let root = opt("out").map(PathBuf::from).unwrap_or_else(|| a.edit.with_file_name(format!("{name}_conform")));
    keep_received(&a.edit, &root)?;
    if a.command == "ae" {
        let reference = movie.as_ref().map(|(p, _)| absolute(Path::new(p)).map(|path| ae::Reference { path, offset })).transpose()?;
        for l in edit.media.iter_mut().filter_map(|m| m.link.as_mut()) {
            l.path = absolute(Path::new(&l.path))?;
        }
        let script = ae::script(&edit, seq, reference.as_ref())?;
        let (dir, version) = next_version(&root.join("AfterEffects"))?;
        write(&dir.join(format!("{name}_{version}_build.jsx")), &script)?;
        write(&dir.join(format!("{name}_{version}_check.txt")), &report.0)?;
        println!("\nWrote {}\nIn After Effects: File > Scripts > Run Script File, then pick the .jsx", dir.display());
        return Ok(());
    }

    let options = prep::PrepOptions { prefix: safe(opt("prefix").unwrap_or("SH")), handles: opt("handles").unwrap_or("8").parse().map_err(|_| "--handles needs a number")? };
    let (clean, changes) = prep::prepare(&edit, seq, &options);
    let s = &clean.sequences[0];
    if s.duration() == 0 {
        return Err("nothing is left after cleaning; every clip was hidden, switched off or a title".into());
    }
    report.head(format!("Prep: {} shot(s) on {} track(s), {} change(s)", s.clips().filter(|(_, c)| c.shot.as_ref().is_some_and(|n| !n.contains("_L"))).count(), s.tracks.len(), changes.len()));
    changes.iter().for_each(|c| report.line(format!("  {} {}: {}", s.tc(c.frame), c.clip, c.what)));
    let (dir, version) = next_version(&root.join("Prep"))?;
    let title = format!("{name}_{version}");
    for t in 0..s.tracks.len() {
        write(&dir.join(format!("{title}_V{}.edl", t + 1)), &write::edl(&clean, s, t, &format!("{title}_V{}", t + 1)))?;
    }
    let (xml, lost) = write::xml(&clean, s, &title)?;
    lost.iter().for_each(|l| report.line(format!("  XML: {l}")));
    write(&dir.join(format!("{title}.xml")), &xml)?;
    write(&dir.join(format!("{title}_shots.csv")), &write::shot_list(&clean, s, options.handles))?;
    let picture = match &movie {
        Some((path, info)) if bars == Bars::default() && info.rate.is_some_and(|r| (r.as_f64() - s.rate.as_f64()).abs() < 0.001) => Some(render::Picture::Movie { path, offset }),
        _ if clean.media.iter().any(|m| m.link.is_some()) => Some(render::Picture::Footage),
        _ => None,
    };
    match picture {
        Some(p) => {
            report.line(format!("  reference movies made from {}", if matches!(p, render::Picture::Footage) { "the footage (no repositions, effects or sound)" } else { "the editor's movie" }));
            let (c, b) = (dir.join(format!("{title}_REF_clean.mp4")), dir.join(format!("{title}_REF_data.mp4")));
            render::reference(&clean, s, &p, &render::Outputs { clean: &c, burnin: &b, title: &title })?;
        }
        None => report.line("  no reference movie: give the footage or the editor's movie to get one".into()),
    }
    write(&dir.join(format!("{title}_report.txt")), &report.0)?;
    println!("\nWrote {}", dir.display());
    Ok(())
}

/// Lines that are both printed and kept.
#[derive(Default)]
struct Text(String);

impl Text {
    fn line(&mut self, t: String) {
        println!("{t}");
        self.0.push_str(&t);
        self.0.push('\n');
    }
    fn head(&mut self, t: String) {
        self.line(format!("\n{t}"));
    }
}

fn safe(name: &str) -> String {
    let n: String = name.chars().map(|c| if c.is_alphanumeric() || "-_.".contains(c) { c } else { '_' }).collect();
    if n.is_empty() { "edit".into() } else { n }
}

fn absolute(p: &Path) -> Result<String> {
    std::path::absolute(p).map(|p| p.to_string_lossy().into_owned()).map_err(|e| e.to_string())
}

fn write(path: &Path, text: &str) -> Result<()> {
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
