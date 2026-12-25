//! `vcm`: the engine of VFX Conform Manager from the command line.
use std::path::{Path, PathBuf};
use vcm_core::job::Job;
use vcm_core::refcheck::Bars;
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
    if a.command == "list" {
        let edit = read_edit(&a.edit, &known)?;
        println!("{} ({})", a.edit.display(), edit.format);
        for (i, s) in edit.sequences.iter().enumerate() {
            println!("{:>3}  {}{}  {}x{}  {}  {} track(s), {} clip(s), {} frames, from {}", i + 1, s.name, if s.nested { "  (nested)" } else { "" }, s.width, s.height, preflight::fps(s.rate), s.tracks.len(), s.clips().count(), s.duration(), s.tc(0));
        }
        return Ok(());
    }
    if !["check", "ae", "prep"].contains(&a.command.as_str()) {
        return Err(format!("unknown command {}; see `vcm help`", a.command));
    }
    let on = |_: i64, _: i64| true;
    let mut job = Job::open(&a.edit, known)?;
    if let Some(n) = opt("seq") {
        let n: usize = n.parse().map_err(|_| "--seq needs a number")?;
        job.set_sequence(n.checked_sub(1).ok_or("--seq counts from 1")?)?;
    }
    if let Some(p) = opt("media") {
        job.set_media(Some(Path::new(p)))?;
    }
    if let Some((p, _)) = &movie {
        job.set_reference(Some((p, bars)), &on)?;
    }
    print!("{}", job.report());
    let root = opt("out").map(PathBuf::from).unwrap_or_else(|| job.default_root());
    match a.command.as_str() {
        "ae" => {
            let w = job.write_ae(&root)?;
            println!("\nWrote {}\nIn After Effects: File > Scripts > Run Script File, then pick the .jsx", w.dir.display());
        }
        "prep" => {
            let options = prep::PrepOptions { prefix: opt("prefix").unwrap_or("SH").into(), handles: opt("handles").unwrap_or("8").parse().map_err(|_| "--handles needs a number")? };
            let w = job.write_prep(&root, &options, &on)?;
            print!("{}", w.summary);
            println!("\nWrote {}", w.dir.display());
        }
        _ => {}
    }
    Ok(())
}
