//! `vcm`: the engine of VFX Conform Manager from the command line.
use std::path::{Path, PathBuf};
use vcm_core::job::Job;
use vcm_core::refcheck::Bars;
use vcm_core::*;

const HELP: &str = "VFX Conform Manager (engine)

  vcm list  EDIT...                   sequences in the files
  vcm check EDIT... [options]         what will change or break, before anything is written
  vcm ae       EDIT... [options]      a script that builds the edit in After Effects
  vcm premiere EDIT... [options]      an XML to import in Premiere
  vcm resolve  EDIT... [options]      an XML and a script that imports and checks it in Resolve
  vcm export   EDIT... [options]      movies: the edit in one piece and each shot with handles
  vcm compare SENT RETURNED [--seq N,M]  is the edit that came back the same? Names every difference
  vcm colors [WORD]                   color spaces and views; * marks the usual ones
  vcm prep  EDIT... [options]         a clean conform package: EDLs, XML, shot list, reference movies

EDIT is an EDL, Final Cut or Premiere XML, FCPXML, AAF or OTIO file, or a Premiere (.prproj) or After
Effects (.aep, .aepx) project. Give several to work on them together, such as one list per reel.

  --for APP        for `check`: ae (default), premiere or resolve; each has its own risks
  --seq N,N        which sequences, as numbered by `list` (default: the first), or `all`
  --media PATH     folder with the footage, or any file in it; leave out to work offline
  --shots FOLDER   folder with VFX renders, comps or graded shots to put over the footage; repeat it,
                   a later folder goes over an earlier one
  --ref MOVIE      the editor's reference movie; repeat it for several sequences, each movie goes to
                   the sequence it is named after
  --ref-bars T,B   pixels of burn-in bars to ignore at the top and bottom of that movie
  --fps N          frame rate, for a list that does not say (24, 23.976, 25, 29.97 ...)
  --size WxH       picture size, for a file that does not say
  --out FOLDER     where to write (default: EDITNAME_conform next to the edit)
  --color PATH=SPACE  the color space of a file, or of everything in a folder; repeat it. Without it
                   the files' own tags and names decide, and what nobody can tell is reported
  --view VIEW      what to look through (default: Rec.1886 Rec.709, ACES 2.0 SDR), or `off`
  --ocio FILE      the show's own OpenColorIO config instead of the built-in ACES ones
  --show-all       for `ae`: a config with every color space and view, not only the usual ones
  --what LIST      for `export`: stringout, shots or both (default stringout,shots)
  --codec LIST     for `export`: h264, prores or both (default h264); prores is ProRes 4444
  --prefix TEXT    shot name prefix for prep and export (default SH)
  --handles N      frames before and after each shot: checked by prep, written by export (default 8)
  --format FILE    the production's settings from EGGZ (eggz-conform.json): shot prefix, step and digits,
                   handles, frame rate, size, the show's OpenColorIO config. Anything given as an option
                   wins over the file; a file that is missing or not understood stops the run. Without
                   --format a file named eggz-conform.json next to the first edit is used

Footage and received files are only read. Existing files are never overwritten.";

struct Args {
    command: String,
    edits: Vec<PathBuf>,
    refs: Vec<String>,
    shots: Vec<PathBuf>,
    colors: Vec<String>,
    options: std::collections::HashMap<String, String>,
}

fn args() -> Result<Args> {
    let mut it = std::env::args().skip(1);
    let command = it.next().unwrap_or_else(|| "help".into());
    if matches!(command.as_str(), "help" | "--help" | "-h") {
        println!("{HELP}");
        std::process::exit(0);
    }
    if command == "colors" {
        let list = color::Library::built_in()?;
        let word = it.collect::<Vec<_>>().join(" ").to_lowercase();
        for (title, entries) in [("COLOR SPACES (a display as a source means its inverse)", &list.spaces), ("VIEWS", &list.views)] {
            println!("{title}");
            entries.iter().filter(|e| e.id.to_lowercase().contains(&word)).for_each(|e| println!("  {} {}", if e.short { "*" } else { " " }, e.id));
        }
        std::process::exit(0);
    }
    let mut it = it.peekable();
    let mut edits: Vec<PathBuf> = Vec::new();
    while let Some(e) = it.next_if(|a| !a.starts_with("--")) {
        edits.push(e.into());
    }
    if edits.is_empty() {
        return Err("give an edit file; see `vcm help`".into());
    }
    let (mut refs, mut shots, mut colors) = (Vec::new(), Vec::new(), Vec::new());
    let mut options = std::collections::HashMap::new();
    while let Some(k) = it.next() {
        if k == "--show-all" {
            options.insert("show-all".to_string(), String::new());
            continue;
        }
        let name = k.strip_prefix("--").filter(|n| ["seq", "for", "media", "shots", "ref", "ref-bars", "fps", "size", "out", "prefix", "handles", "what", "codec", "color", "view", "ocio", "format"].contains(n)).ok_or(format!("unknown option {k}; see `vcm help`"))?;
        let value = it.next().ok_or(format!("{k} needs a value"))?;
        match name {
            "ref" => refs.push(value),
            "shots" => shots.push(value.into()),
            "color" => colors.push(value),
            _ => { options.insert(name.to_string(), value); }
        }
    }
    Ok(Args { command, edits, refs, shots, colors, options })
}

fn rate(text: &str) -> Result<FrameRate> {
    let v: f64 = text.parse().ok().filter(|v| (1.0..=240.0).contains(v)).ok_or(format!("{text} is not a frame rate"))?;
    Ok(job::typed_rate(v))
}

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let mut a = args()?;
    // The production's settings: --format, else eggz-conform.json beside the first edit.
    let beside = a.edits.first().and_then(|e| e.parent()).map(|d| d.join("eggz-conform.json")).filter(|p| p.is_file());
    let format = match a.options.get("format").map(PathBuf::from).or(beside) {
        Some(p) => Some((p.clone(), format::read(&p)?)),
        None => None,
    };
    if let Some((p, f)) = &format {
        println!("Format: {}{}", p.display(), f.egg.as_ref().map(|e| format!(" ({e})")).unwrap_or_default());
        let mut set = |k: &str, v: Option<String>| {
            if let Some(v) = v {
                a.options.entry(k.to_string()).or_insert(v);
            }
        };
        set("prefix", f.prefix.clone());
        set("handles", f.handles.map(|h| h.to_string()));
        set("fps", f.fps.first().map(|r| r.to_string()));
        set("size", f.size.map(|(w, h)| format!("{w}x{h}")));
        set("ocio", f.ocio.clone());
    }
    let opt = |k: &str| a.options.get(k).map(String::as_str);
    let movie = a.refs.first().map(|p| media::probe(p).map(|i| (p.clone(), i))).transpose()?;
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
        let mut n = 0;
        for path in &a.edits {
            let edit = read_edit(path, &known)?;
            println!("{} ({})", path.display(), edit.format);
            for s in &edit.sequences {
                n += 1;
                println!("{n:>3}  {}{}  {}x{}  {}  {} track(s), {} clip(s), {} frames, from {}", s.name, if s.nested { "  (nested)" } else { "" }, s.width, s.height, preflight::fps(s.rate), s.tracks.len(), s.clips().count(), s.duration(), s.tc(0));
            }
        }
        return Ok(());
    }
    if a.command == "compare" {
        let [sent, back] = &a.edits[..] else { return Err("compare needs two edits: the one sent and the one that came back".into()) };
        let picks: Vec<Option<usize>> = match opt("seq") {
            Some(t) => t.split(',').map(|n| n.trim().parse::<usize>().ok().and_then(|n| n.checked_sub(1)).map(Some).ok_or("--seq needs two numbers from `vcm list`, like 1,3")).collect::<std::result::Result<_, _>>()?,
            None => vec![None, None],
        };
        let open = |p: &PathBuf, pick: Option<&Option<usize>>| -> Result<Job> {
            let mut j = Job::open(std::slice::from_ref(p), known.clone())?;
            if let Some(i) = pick.copied().flatten() {
                j.set_sequence(i)?;
            }
            Ok(j)
        };
        let (x, y) = (open(sent, picks.first())?, open(back, picks.get(1))?);
        let name = |j: &Job| j.edit.sequences[j.seq].name.clone();
        println!("{} ({}) against {} ({})", back.display(), name(&y), sent.display(), name(&x));
        let odd = compare::compare((&x.edit, x.seq), (&y.edit, y.seq));
        odd.iter().for_each(|d| println!("  {d}"));
        return if odd.is_empty() { println!("The same cut list."); Ok(()) } else { Err(format!("{} difference(s)", odd.len())) };
    }
    let app = match if a.command == "check" { opt("for").unwrap_or("ae") } else { &a.command } {
        "premiere" => App::Premiere,
        "resolve" => App::Resolve,
        "ae" | "prep" | "export" => App::Ae,
        other if a.command == "check" => return Err(format!("--for takes ae, premiere or resolve, not {other}")),
        other => return Err(format!("unknown command {other}; see `vcm help`")),
    };
    let on = |_: i64, _: i64| true;
    let mut job = Job::open(&a.edits, known)?;
    let seqs: Vec<usize> = match opt("seq") {
        Some("all") => job.main_sequences(),
        Some(list) => list.split(',').map(|n| n.trim().parse::<usize>().ok().and_then(|n| n.checked_sub(1)).ok_or("--seq needs numbers from `vcm list`, like 1,3")).collect::<std::result::Result<_, _>>()?,
        None if a.edits.len() > 1 => job.main_sequences(),
        None => vec![job.seq],
    };
    job.set_sequence(*seqs.first().ok_or("there is no sequence to work on")?)?;
    if let Some(p) = opt("ocio") {
        job.set_config(Some(p))?;
    }
    if let Some(v) = opt("view") {
        job.set_view(if v.eq_ignore_ascii_case("off") { color::OFF } else { v })?;
    }
    for c in &a.colors {
        let (place, space) = c.rsplit_once('=').ok_or(format!("--color needs PATH=SPACE, not {c}"))?;
        job.set_space(&[place.into()], Some(space))?;
    }
    if let Some(p) = opt("media") {
        job.set_media(Some(Path::new(p)))?;
    }
    let handles = opt("handles").unwrap_or("8").parse().ok().filter(|h| *h >= 0).ok_or("--handles needs a number")?;
    if !a.shots.is_empty() {
        job.set_shots(&a.shots, handles, &on)?;
    }
    if !a.refs.is_empty() {
        for lost in job.set_references(&a.refs, bars, &on)? {
            return Err(format!("{lost} is not named after any sequence; give it alone with --seq"));
        }
    }
    if let Some(p) = job.unused_choices().first() {
        return Err(format!("--color: no file in use at {p}"));
    }
    for i in &seqs {
        job.set_sequence(*i)?;
        println!("{}", job.report(*i, app));
        if let Some((_, f)) = &format {
            let s = &job.edit.sequences[*i];
            for n in f.notes(&s.name, s.rate, s.width, s.height) {
                println!("Format: {n}");
            }
        }
    }
    let (step, pad) = format.as_ref().map(|(_, f)| (f.step.unwrap_or(10), f.pad.unwrap_or(4))).unwrap_or((10, 4));
    let root = opt("out").map(PathBuf::from).unwrap_or_else(|| job.default_root());
    match a.command.as_str() {
        "ae" | "premiere" | "resolve" => {
            let w = job.write_for(app, &root, &seqs, a.options.contains_key("show-all"))?;
            println!("Wrote {}\n{}", w.dir.display(), match app {
                App::Ae => "In After Effects: File > Scripts > Run Script File, then pick the .jsx".to_string(),
                App::Premiere => "In Premiere: File > Import, then pick the .xml".to_string(),
                App::Resolve => format!("In Resolve, with a project open: Workspace > Console, pick Lua, then run\n  dofile([[{}]])", std::path::absolute(&w.file).unwrap_or(w.file).display().to_string().replace('\\', "/")),
            });
        }
        "export" => {
            let pick = |key: &str, default: &str, known: [&str; 2]| -> Result<[bool; 2]> {
                let list: Vec<&str> = opt(key).unwrap_or(default).split(',').map(str::trim).collect();
                match list.iter().find(|w| !known.contains(w)) {
                    Some(w) => Err(format!("--{key} takes {} or {}, not {w}", known[0], known[1])),
                    None => Ok(known.map(|k| list.contains(&k))),
                }
            };
            let [stringout, shots] = pick("what", "stringout,shots", ["stringout", "shots"])?;
            let [h264, prores] = pick("codec", "h264", ["h264", "prores"])?;
            let w = job.write_exports(&root, &seqs, &export::Options { stringout, shots, h264, prores, handles, prefix: opt("prefix").unwrap_or("SH").into(), step, pad }, &on)?;
            println!("{}\nWrote {}", w.summary, w.dir.display());
        }
        "prep" => {
            let options = prep::PrepOptions { prefix: opt("prefix").unwrap_or("SH").into(), handles, step, pad };
            let w = job.write_prep(&root, &seqs, &options, &on)?;
            print!("{}", w.summary);
            println!("\nWrote {}", w.dir.display());
        }
        _ => {}
    }
    Ok(())
}
