//! Which colour space each file is in, and turning its pixels into what the chosen view shows.
//!
//! The conversions are OpenColorIO's. A choice is written by name: a colour space (`ARRI LogC4`), or a
//! display and view (`Rec.1886 Rec.709 - Display | ACES 1.0 - SDR Video`), which as a source means the
//! inverse of that view.
use crate::Result;
use crate::model::{Probe, file_name};
use ocio::{Config, CpuProcessor, DisplayViewTransform, Transform, TransformDirection};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

/// A picture that already looks right; it is shown and written untouched.
pub const AS_IS: &str = "As it is (graded Rec.709 or sRGB)";
/// A view that converts nothing.
pub const OFF: &str = "Off (files as they are)";
pub const ACES2: &str = "Rec.1886 Rec.709 - Display | ACES 2.0 - SDR 100 nits (Rec.709)";
pub const ACES1: &str = "Rec.1886 Rec.709 - Display | ACES 1.0 - SDR Video";
pub const PQ: &str = "Rec.2100-PQ - Display | ACES 2.0 - HDR 1000 nits (Rec.2020)";
pub const PQ_P3: &str = "ST2084-P3-D65 - Display | ACES 2.0 - HDR 1000 nits (P3 D65)";
pub const HLG: &str = "Rec.2100-HLG - Display | ACES 2.0 - HDR 1000 nits (P3 D65)";
const BUILT_IN: [&str; 2] = ["studio-config-v4.0.0_aces-v2.0_ocio-v2.5", "studio-config-v2.2.0_aces-v1.3_ocio-v2.4"];

/// What is offered before "Show all".
const SHORT_SPACES: [&str; 22] = [
    AS_IS, "ARRI LogC3 (EI800)", "ARRI LogC4", "S-Log3 S-Gamut3.Cine", "S-Log3 S-Gamut3", "V-Log V-Gamut", "CanonLog3 CinemaGamut D55", "Log3G10 REDWideGamutRGB", "BMDFilm WideGamut Gen5", "DaVinci Intermediate WideGamut", "Apple Log", "ACEScg", "ACEScct", "ACES2065-1", "Linear Rec.709 (sRGB)", "sRGB Encoded Rec.709 (sRGB)",
    ACES2, ACES1, "sRGB - Display | ACES 2.0 - SDR 100 nits (Rec.709)", "sRGB - Display | ACES 1.0 - SDR Video", PQ, HLG,
];
const SHORT_VIEWS: [&str; 6] = [ACES2, ACES1, "sRGB - Display | ACES 2.0 - SDR 100 nits (Rec.709)", "sRGB - Display | ACES 1.0 - SDR Video", "Rec.1886 Rec.709 - Display | Un-tone-mapped", OFF];

/// One entry of a menu.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Entry {
    pub id: String,
    pub group: &'static str,
    /// In the short list.
    pub short: bool,
}

/// One or more conversions in a row.
pub struct Chain(Vec<CpuProcessor>);

impl Chain {
    /// Red, green, blue, alpha; alpha stays.
    pub fn apply(&self, rgba: &mut [f32]) {
        let workers = std::thread::available_parallelism().map_or(1, |n| n.get());
        let part = (rgba.len() / 4).div_ceil(workers).max(4096) * 4;
        std::thread::scope(|s| {
            for piece in rgba.chunks_mut(part) {
                s.spawn(move || self.0.iter().for_each(|p| p.apply_rgba_slice(piece)));
            }
        });
    }
}

type Made = BTreeMap<(String, String), Arc<Chain>>;

/// The configs in use: the built-in ACES 2 and ACES 1 ones together, or the show's own.
pub struct Library {
    pub(crate) configs: Vec<Config>,
    pub spaces: Vec<Entry>,
    pub views: Vec<Entry>,
    /// The path of the show's own config; `None` with the built-in ones.
    pub(crate) own: Option<String>,
    /// Built-in names of spaces, and what the show's config calls them.
    same: HashMap<String, String>,
    /// Making a conversion takes a moment, so each is made once.
    made: Mutex<Made>,
}

impl Library {
    pub fn built_in() -> Result<Library> {
        BUILT_IN.iter().map(|n| Config::create_from_builtin_config(n)).collect::<std::result::Result<_, _>>().map(|c| Library::new(c, None)).map_err(|e| e.to_string())
    }
    pub fn open(path: &str) -> Result<Library> {
        let c = Config::create_from_file(path).map_err(|e| format!("cannot use {}: {e}", file_name(path)))?;
        if c.role_color_space("scene_linear").is_empty() {
            return Err(format!("{} has no scene_linear role, so its views cannot be used", file_name(path)));
        }
        // The show may call a space by another name; both sides list the names they know.
        let mut same = HashMap::new();
        for b in Library::built_in()?.configs {
            let all = b.color_spaces("");
            for i in 0..b.num_color_spaces() {
                let name = b.color_space_name_by_index(i).to_string();
                let aliases = all.color_space(&name).map(|x| x.aliases().to_vec()).unwrap_or_default();
                if let Some(x) = std::iter::once(&name).chain(&aliases).map(|n| c.canonical_name(n)).find(|n| !n.is_empty()) {
                    let x = x.to_string();
                    same.entry(name).or_insert(x);
                }
            }
        }
        let mut l = Library::new(vec![c], Some(path.into()));
        l.same = same;
        if l.views.len() < 2 { Err(format!("{} has no display to look through", file_name(path))) } else { Ok(l) }
    }
    fn new(configs: Vec<Config>, path: Option<String>) -> Library {
        let own = path.is_some();
        let mut spaces = vec![Entry { id: AS_IS.into(), group: "Already graded", short: true }];
        let mut views = Vec::new();
        let add = |list: &mut Vec<Entry>, id: String, group, short: &[&str]| {
            if !list.iter().any(|e| e.id == id) {
                list.push(Entry { short: own || short.contains(&id.as_str()), id, group });
            }
        };
        for c in &configs {
            for id in (0..c.num_color_spaces()).map(|i| c.color_space_name_by_index(i).to_string()) {
                let group = if own { "Color spaces" } else { group_of(&id) };
                add(&mut spaces, id, group, &SHORT_SPACES);
            }
        }
        for c in &configs {
            for (d, v) in (0..c.num_displays()).map(|i| c.display(i)).flat_map(|d| (0..c.num_views(&d)).map(|i| (d.clone(), c.view(&d, i))).collect::<Vec<_>>()) {
                let id = format!("{d} | {v}");
                let kind = |a, b, c| if v.starts_with("ACES 2") { a } else if v.starts_with("ACES 1") { b } else { c };
                add(&mut views, id.clone(), kind("ACES 2.0", "ACES 1.x", "Other views"), &SHORT_VIEWS);
                if v != "Raw" {
                    add(&mut spaces, id, kind("Inverse display, ACES 2.0", "Inverse display, ACES 1.x", "Inverse display, other"), &SHORT_SPACES);
                }
            }
        }
        views.push(Entry { id: OFF.into(), group: "No conversion", short: true });
        // The usual ones first, in the order above; menus group them.
        let rank = |short: &'static [&'static str]| move |e: &Entry| short.iter().position(|s| *s == e.id).unwrap_or(usize::MAX);
        if !own {
            spaces.sort_by_key(rank(&SHORT_SPACES));
            views.sort_by_key(rank(&SHORT_VIEWS));
        }
        Library { configs, spaces, views, own: path, same: HashMap::new(), made: Mutex::default() }
    }
    pub fn default_view(&self) -> &str {
        &self.views[0].id
    }
    /// The entry called `name`, forgiving capitals; an error lists what comes close.
    pub fn named<'a>(list: &'a [Entry], name: &str) -> Result<&'a str> {
        let plain = |t: &str| -> String { t.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect() };
        if let Some(e) = list.iter().find(|e| e.id == name).or_else(|| list.iter().find(|e| plain(&e.id) == plain(name))) {
            return Ok(&e.id);
        }
        let close: Vec<_> = list.iter().filter(|e| plain(&e.id).contains(&plain(name))).map(|e| e.id.as_str()).take(6).collect();
        Err(format!("there is no color space or view called \"{name}\"{}", if close.is_empty() { "; `vcm colors` lists them".into() } else { format!("; did you mean {}", close.join(", or ")) }))
    }
    /// From a file's space to a view; `None` when nothing has to change.
    pub fn chain(&self, space: &str, view: &str) -> Result<Option<Arc<Chain>>> {
        if space == AS_IS || view == OFF || space == view {
            return Ok(None);
        }
        let key = (space.to_string(), view.to_string());
        let mut made = self.made.lock().map_err(|_| "the color engine crashed")?;
        if let Some(c) = made.get(&key) {
            return Ok(Some(c.clone()));
        }
        let has_view = |c: &Config, id: &str| id.split_once(" | ").filter(|(d, v)| (0..c.num_views(d)).any(|i| c.view(d, i) == *v)).map(|(d, v)| (d.to_string(), v.to_string()));
        let find_view = |id: &str| self.configs.iter().find_map(|c| has_view(c, id).map(|x| (c, x))).ok_or(format!("there is no view called \"{id}\""));
        let through = |c: &Config, src: &str, (display, view): (String, String), direction| {
            let t = DisplayViewTransform { direction, src: src.into(), display, view, ..Default::default() };
            c.get_processor_for_transform(&Transform::DisplayView(t), TransformDirection::Forward).map(|p| p.default_cpu_processor()).map_err(|e| format!("{space}: {e}"))
        };
        let (to, name) = find_view(view)?;
        let steps = if to.has_color_space(space) {
            vec![through(to, space, name, TransformDirection::Forward)?]
        } else if let Some(from) = self.configs.iter().find(|c| c.has_color_space(space)) {
            let linear = from.get_processor(space, "scene_linear").map_err(|e| e.to_string())?;
            vec![linear.default_cpu_processor(), through(to, "scene_linear", name, TransformDirection::Forward)?]
        } else {
            // The built-in configs have the same scene_linear, ACEScg.
            let (from, source) = find_view(space)?;
            vec![through(from, "scene_linear", source, TransformDirection::Inverse)?, through(to, "scene_linear", name, TransformDirection::Forward)?]
        };
        let chain = Arc::new(Chain(steps));
        made.insert(key, chain.clone());
        Ok(Some(chain))
    }
    /// The view a movie is written through, and ffmpeg's name for its curve. A movie is Rec. 709, so an
    /// HDR or cinema view gives way to an ordinary one; `None` when a show's config has no other.
    pub fn movie_view<'a>(&'a self, view: &'a str) -> Option<(&'a str, &'static str)> {
        let ordinary = |v: &str| {
            let v = v.to_lowercase();
            !["pq", "hdr", "hlg", "2100", "2084", "nits", "p3", "dci", "2020", "xyz", "cinema"].iter().any(|w| v.contains(w)) || v.contains("sdr 100 nits (rec.709)")
        };
        let view = if view == OFF || ordinary(view) { view } else if self.own.is_some() { &self.views.iter().find(|e| e.id != OFF && ordinary(&e.id))?.id } else if view.contains("ACES 1") { ACES1 } else { ACES2 };
        let display = view.split(" | ").next().unwrap_or("").to_lowercase();
        Some((view, if display.contains("srgb") { "iec61966-2-1" } else if display.contains("gamma 2.2") { "bt470m" } else { "bt709" }))
    }
    /// What this library calls one of the built-in spaces.
    fn ours(&self, space: &str) -> Option<String> {
        self.same.get(space).cloned().or_else(|| self.spaces.iter().find(|e| e.id == space).map(|e| e.id.clone()))
    }
}

fn group_of(space: &str) -> &'static str {
    let s = space.to_lowercase();
    if s.starts_with("aces") || s.starts_with("adx") {
        "ACES"
    } else if s.starts_with("linear") {
        "Linear"
    } else if s.contains("log") || s.starts_with("bmdfilm") || s.starts_with("davinci") {
        "Camera log"
    } else if s.ends_with("- display") {
        "Display, no tone mapping"
    } else {
        "Other"
    }
}

/// A picture meant to be looked at directly, not a camera or working space.
pub fn graded(space: &str) -> bool {
    space == AS_IS || space.contains(" - Display")
}

/// What is known about one file's colour.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    /// `None`: nobody can tell, so the person is asked. Shown as it is until then.
    pub space: Option<String>,
    pub why: String,
    /// Offered first when asking.
    pub hint: Option<String>,
}

/// What names and camera notes call each space, letters and digits only.
const SURE: [(&str, &str); 32] = [
    ("logc4", "ARRI LogC4"), ("arrilogc4", "ARRI LogC4"), ("logc3", "ARRI LogC3 (EI800)"), ("arrilogc3", "ARRI LogC3 (EI800)"),
    ("slog3sgamut3cine", "S-Log3 S-Gamut3.Cine"), ("sgamut3cineslog3", "S-Log3 S-Gamut3.Cine"), ("slog3cine", "S-Log3 S-Gamut3.Cine"), ("sgamut3cine", "S-Log3 S-Gamut3.Cine"), ("slog3sgamut3", "S-Log3 S-Gamut3"), ("sgamut3slog3", "S-Log3 S-Gamut3"),
    ("vlogvgamut", "V-Log V-Gamut"), ("log3g10", "Log3G10 REDWideGamutRGB"), ("rwglog3g10", "Log3G10 REDWideGamutRGB"), ("applelog", "Apple Log"),
    ("davinciintermediate", "DaVinci Intermediate WideGamut"), ("bmdfilmgen5", "BMDFilm WideGamut Gen5"), ("acescg", "ACEScg"), ("linap1", "ACEScg"), ("acescct", "ACEScct"), ("acescc", "ACEScc"), ("aces20651", "ACES2065-1"), ("ap0", "ACES2065-1"),
    ("linrec709", "Linear Rec.709 (sRGB)"), ("linearrec709", "Linear Rec.709 (sRGB)"), ("linsrgb", "Linear Rec.709 (sRGB)"), ("linearsrgb", "Linear Rec.709 (sRGB)"), ("linrec2020", "Linear Rec.2020"),
    ("rec709", AS_IS), ("r709", AS_IS), ("bt709", AS_IS), ("srgb", AS_IS), ("rec1886", AS_IS),
];
/// Only likely, because the colours (gamut) or the version are not said.
const LIKELY: [(&str, &str); 9] = [("logc", "ARRI LogC3 (EI800)"), ("slog3", "S-Log3 S-Gamut3.Cine"), ("vlog", "V-Log V-Gamut"), ("clog2", "CanonLog2 CinemaGamut D55"), ("canonlog2", "CanonLog2 CinemaGamut D55"), ("clog3", "CanonLog3 CinemaGamut D55"), ("canonlog3", "CanonLog3 CinemaGamut D55"), ("aces", "ACES2065-1"), ("bmdfilm", "BMDFilm WideGamut Gen5")];
/// Says what kind of picture it is, not which.
const KIND: [(&str, &str); 31] = [
    ("log", "log"), ("slog", "log"), ("slog2", "log"), ("sgamut", "log"), ("sgamut3", "log"), ("dlog", "log"), ("dlogm", "log"), ("flog", "log"), ("flog2", "log"), ("nlog", "log"), ("clog", "log"), ("canonlog", "log"), ("redlogfilm", "log"), ("cineon", "log"), ("redlog", "log"), ("protune", "log"),
    ("linear", "linear"), ("lin", "linear"), ("scenelinear", "linear"),
    ("hdr", "HDR"), ("hdr10", "HDR"), ("pq", "HDR"), ("st2084", "HDR"), ("hlg", "HDR"), ("rec2100", "HDR"), ("rec2100pq", "HDR"), ("rec2100hlg", "HDR"),
    ("p3", "wide gamut"), ("displayp3", "wide gamut"), ("rec2020", "wide gamut"), ("bt2020", "wide gamut"),
];

/// HDR, log, linear, wide gamut or graded.
pub fn kind(space: &str) -> &'static str {
    let s = space.to_lowercase();
    if space == AS_IS {
        "graded"
    } else if ["2100", "hdr", "st2084", "hlg"].iter().any(|w| s.contains(w)) {
        "HDR"
    } else if s.contains("- display") {
        if s.contains("p3") || s.contains("rec.2020") { "wide gamut" } else { "graded" }
    } else if s.starts_with("linear") || s == "acescg" || s == "aces2065-1" {
        "linear"
    } else if s.contains("log") || s.starts_with("acescc") || s.starts_with("bmdfilm") || s.starts_with("davinci") || s.starts_with("adx") {
        "log"
    } else {
        "other"
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Said {
    Sure(&'static str),
    /// The word used, and what it usually means.
    Likely(&'static str, &'static str),
    Kind(&'static str),
}

impl Said {
    fn space(&self) -> Option<&'static str> {
        match self {
            Said::Sure(s) | Said::Likely(_, s) => Some(s),
            Said::Kind(_) => None,
        }
    }
    /// Whether two clues can both be true.
    fn fits(&self, other: &Said) -> bool {
        let plain = |t: &str| -> String { t.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect() };
        match (self, other) {
            (Said::Kind(a), Said::Kind(b)) => a == b || [*a, *b].contains(&"HDR") && [*a, *b].contains(&"wide gamut"),
            (Said::Kind(k), o) | (o, Said::Kind(k)) => o.space().is_some_and(|s| kind(s) == *k || *k == "wide gamut" && (kind(s) == "HDR" || s.contains("2020"))),
            (Said::Likely(w, a), o) | (o, Said::Likely(w, a)) => o.space().is_some_and(|b| *a == b || b != AS_IS && plain(b).contains(w)),
            (Said::Sure(a), Said::Sure(b)) => a == b,
        }
    }
    fn text(&self) -> String {
        match self {
            Said::Sure(s) | Said::Likely(_, s) => s.to_string(),
            Said::Kind(k) => format!("{k} of some kind"),
        }
    }
}

/// Every known word in a name, the longest at each place: up to six pieces between separators, joined.
fn words(text: &str) -> Vec<Said> {
    let lower = text.to_lowercase();
    let pieces: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric()).filter(|p| !p.is_empty()).collect();
    let mean = |w: &str| {
        let of = |list: &[(&'static str, &'static str)]| list.iter().find(|(n, _)| *n == w).copied();
        of(&SURE).map(|x| Said::Sure(x.1)).or_else(|| of(&LIKELY).map(|x| Said::Likely(x.0, x.1))).or_else(|| of(&KIND).map(|x| Said::Kind(x.1)))
    };
    let (mut out, mut at) = (Vec::new(), 0);
    while at < pieces.len() {
        let found = (at + 1..=(at + 6).min(pieces.len())).rev().find_map(|to| mean(&pieces[at..to].concat()).map(|m| (m, to)));
        at = found.as_ref().map_or(at + 1, |f| f.1);
        out.extend(found.map(|f| f.0));
    }
    out
}

/// Read a file's colour from what it says: its camera's notes, its tags, its name and its folder's.
/// Clues that disagree, or say only half, are asked about.
pub fn read(path: &str, p: &Probe) -> Reading {
    let c = &p.color;
    let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
    let ask = |why: String, hint: Option<&str>| Reading { space: None, why, hint: hint.map(Into::into) };
    let mut clues: Vec<(Said, &str)> = Vec::new();
    let notes = c.camera.iter().map(|(_, v)| v.as_str()).collect::<Vec<_>>().join(" ");
    let mut told = words(&notes);
    // ARRI writes LOG-C for LogC3 only; LogC4 is called by its name.
    if c.camera.iter().any(|(k, _)| k.contains("arri")) {
        told.iter_mut().filter(|s| matches!(s, Said::Likely("logc", _))).for_each(|s| *s = Said::Sure("ARRI LogC3 (EI800)"));
    }
    let strange = c.camera.iter().find(|(k, v)| (k.contains("gamma") || k.contains("gamut")) && v.chars().any(char::is_alphabetic) && words(v).is_empty());
    clues.extend(told.into_iter().map(|s| (s, "camera information in the file")));
    let tag = match (c.transfer.as_str(), c.primaries.as_str()) {
        // ffprobe calls every EXR linear; only its primaries say something.
        _ if ext == "exr" => match c.primaries.as_str() {
            "ap0" => Some((Said::Sure("ACES2065-1"), "ACES primaries in the EXR")),
            "ap1" => Some((Said::Sure("ACEScg"), "ACEScg primaries in the EXR")),
            "bt709" => Some((Said::Sure("Linear Rec.709 (sRGB)"), "Rec.709 primaries in the EXR")),
            "bt2020" => Some((Said::Sure("Linear Rec.2020"), "Rec.2020 primaries in the EXR")),
            _ => None,
        },
        // DPX files are often labelled by habit.
        _ if ext == "dpx" => None,
        ("smpte2084", "smpte432") => Some((Said::Sure(PQ_P3), "HDR (PQ, P3) tag in the file, taken as 1000 nits")),
        ("smpte2084", "bt2020") => Some((Said::Sure(PQ), "HDR (PQ) tag in the file, taken as 1000 nits")),
        ("arib-std-b67", "bt2020") => Some((Said::Sure(HLG), "HDR (HLG) tag in the file, taken as 1000 nits")),
        ("smpte2084", _) => Some((Said::Likely("pq", PQ), "HDR (PQ) tag in the file")),
        ("arib-std-b67", _) => Some((Said::Likely("hlg", HLG), "HDR (HLG) tag in the file")),
        ("bt709" | "smpte170m", "bt709") => Some((Said::Sure(AS_IS), "Rec.709 tag in the file")),
        ("iec61966-2-1", "bt709") => Some((Said::Sure(AS_IS), "sRGB tag in the file")),
        ("bt2020-10" | "bt2020-12" | "bt709", "bt2020") => Some((Said::Likely("rec2020", "Rec.1886 Rec.2020 - Display | ACES 1.0 - SDR Video"), "Rec.2020 tag in the file")),
        ("linear", "bt709") => Some((Said::Sure("Linear Rec.709 (sRGB)"), "linear tag in the file")),
        ("linear", "bt2020") => Some((Said::Sure("Linear Rec.2020"), "linear tag in the file")),
        (_, "smpte432" | "smpte431" | "bt2020") => Some((Said::Kind("wide gamut"), "tag in the file")),
        _ => None,
    };
    // Cameras put a Rec.709 tag on log; there the camera's own note is the better one.
    let habit = tag.as_ref().is_some_and(|t| t.0 == Said::Sure(AS_IS)) && clues.iter().any(|x| x.0.space().is_some_and(|s| s != AS_IS));
    clues.extend(tag.filter(|_| !habit));
    clues.extend(words(file_name(path)).into_iter().map(|s| (s, "file name")));
    clues.extend(words(path.rsplit(['/', '\\']).nth(1).unwrap_or("")).into_iter().map(|s| (s, "folder name")));
    // Offered first: what is not the ordinary Rec.709.
    let hint = clues.iter().filter_map(|x| x.0.space()).find(|s| *s != AS_IS);
    for (i, (a, from)) in clues.iter().enumerate() {
        if let Some((b, other)) = clues[i + 1..].iter().find(|x| !x.0.fits(a)) {
            return ask(if from == other { format!("the {from} says both {} and {}", a.text(), b.text()) } else { format!("{from}: {}, but {other}: {}", a.text(), b.text()) }, hint);
        }
    }
    if let Some((k, v)) = strange {
        return ask(format!("camera information this does not know: {k} {v}"), hint);
    }
    if let Some((Said::Sure(s), from)) = clues.iter().find(|x| matches!(x.0, Said::Sure(_))) {
        // A name alone can be about where the file came from.
        if from.ends_with("name") && (kind(s) == "linear" && ext != "exr" || *s == AS_IS && ext == "exr") {
            return ask(format!("{from}: {s}, which is unusual for {}", ext.to_uppercase()), Some(s));
        }
        return Reading { space: Some(s.to_string()), why: from.to_string(), hint: None };
    }
    if let Some((x, from)) = clues.iter().find(|x| x.0.space().is_some()).or(clues.first()) {
        return ask(format!("{from}: {}, but not exactly which", x.space().map_or(x.text(), |s| format!("probably {s}"))), x.space());
    }
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "psd" | "tga" => Reading { space: Some(AS_IS.into()), why: format!("usual for {}", ext.to_uppercase()), hint: None },
        "exr" => ask("this EXR does not name its colors".into(), Some("ACEScg")),
        "dpx" => ask("a DPX can be log or video".into(), None),
        _ => ask("nothing in the file says".into(), Some(AS_IS)),
    }
}

/// The colour side of a job: the library, the view, and what the person decided.
#[derive(Clone)]
pub struct Color {
    pub library: Arc<Library>,
    /// The show's own config, if any.
    pub config: Option<String>,
    pub view: String,
    /// File or folder, and its space. A file wins over its folder, a deeper folder over a higher one.
    pub choices: BTreeMap<String, String>,
}

/// One spelling for one place, however it was typed.
fn unify(path: &str) -> String {
    let full = std::path::absolute(path.replace('\\', "/")).map_or(path.into(), |p| p.to_string_lossy().into_owned());
    let same = full.replace('\\', "/").trim_end_matches('/').to_string();
    if cfg!(windows) { same.to_lowercase() } else { same }
}

/// Whether a file is the place, or in it; `place` is a key of [`Color::choices`].
pub fn inside(path: &str, place: &str) -> bool {
    let p = unify(path);
    p == place || p.starts_with(&format!("{place}/"))
}

impl Color {
    pub fn new() -> Result<Color> {
        let library = Library::built_in()?;
        Ok(Color { view: library.default_view().into(), library: Arc::new(library), config: None, choices: BTreeMap::new() })
    }
    /// `None` for the built-in config. Choices the new config does not have are dropped and returned.
    pub fn set_config(&mut self, path: Option<&str>) -> Result<Vec<String>> {
        let library = path.map_or_else(Library::built_in, Library::open)?;
        let gone: Vec<String> = self.choices.iter().filter(|(_, s)| !library.spaces.iter().any(|e| e.id == **s)).map(|(p, s)| format!("{p} ({s})")).collect();
        self.choices.retain(|_, s| library.spaces.iter().any(|e| e.id == *s));
        if !library.views.iter().any(|e| e.id == self.view) {
            self.view = library.default_view().into();
        }
        (self.library, self.config) = (Arc::new(library), path.map(Into::into));
        Ok(gone)
    }
    pub fn set_view(&mut self, view: &str) -> Result<()> {
        self.view = Library::named(&self.library.views, view)?.into();
        Ok(())
    }
    /// `None` goes back to what the file says, for a folder also for what was said about files in it.
    pub fn choose(&mut self, place: &str, space: Option<&str>) -> Result<()> {
        let place = unify(place);
        if let Some(s) = space {
            self.choices.insert(place, Library::named(&self.library.spaces, s)?.into());
            return Ok(());
        }
        let before = self.choices.len();
        self.choices.retain(|p, _| *p != place && !p.starts_with(&format!("{place}/")));
        match self.choices.keys().find(|p| place.starts_with(&format!("{p}/"))) {
            Some(above) if self.choices.len() == before => Err(format!("this was set for the folder {}; clear it there", file_name(above))),
            _ => Ok(()),
        }
    }
    /// `alone` leaves out what was said about its folder, for a reference movie lying among the footage.
    pub fn reading(&self, path: &str, p: &Probe, alone: bool) -> Reading {
        let full = unify(path);
        let mut at = full.as_str();
        while !at.is_empty() {
            if let Some(s) = self.choices.get(at) {
                return Reading { space: Some(s.clone()), why: if at == full { "your choice".into() } else { "your choice for the folder".into() }, hint: None };
            }
            at = if alone { "" } else { at.rfind('/').map_or("", |i| &at[..i]) };
        }
        let mut r = read(path, p);
        // The show's own config may not have it under this name.
        if let Some(s) = r.space.take() {
            r.space = self.library.ours(&s);
            if r.space.is_none() {
                r.why = format!("{s} ({}), which this config does not have under that name", r.why);
            }
        }
        r.hint = r.hint.and_then(|s| self.library.ours(&s));
        r
    }
}
