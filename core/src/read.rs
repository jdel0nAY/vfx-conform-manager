//! Every format in, one [`Edit`] out.
use crate::Result;
use crate::model::*;
use craft_aaf::model as aaf;
use craft_timeline::edl::{self, Channel, Transition as EdlTransition};
use craft_timeline::fx::Standard;
use craft_timeline::interchange as ix;
use craft_timeline::{Format, FrameRate, Report, Tick};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// What the user (or the reference movie) knows and the file may not say.
#[derive(Clone, Debug, Default)]
pub struct ReadOptions {
    pub rate: Option<FrameRate>,
    pub size: Option<(u32, u32)>,
}

pub fn read_edit(path: &Path, opts: &ReadOptions) -> Result<Edit> {
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|s| s.to_string_lossy().to_lowercase());
    let base = path.parent().map(|p| p.to_string_lossy().into_owned());
    match ext.as_deref() {
        Some("prproj") => crate::prproj::read(&bytes, base.as_deref()),
        Some("aep" | "aepx") => crate::aep::read(&bytes),
        Some("avb" | "drp") => Err("Avid and Resolve project files are not read; export an XML, AAF or EDL from the app".into()),
        _ => read_bytes(&bytes, ext.as_deref(), &name, base.as_deref(), opts),
    }
}

pub fn read_bytes(bytes: &[u8], ext: Option<&str>, name: &str, base: Option<&str>, opts: &ReadOptions) -> Result<Edit> {
    if craft_aaf::aaf::sniff(bytes) {
        return read_aaf(bytes);
    }
    let format = craft_timeline::detect_text(bytes, ext).ok_or("not an EDL, XML, AAF or OTIO file")?;
    let text = craft_timeline::decode_text(bytes);
    let mut edit = match format {
        Format::Edl => read_edl(&text, name, opts)?,
        _ => read_interchange(&text, format, name, base)?,
    };
    edit.format = format.name().into();
    if edit.sequences.iter().all(|s| s.tracks.iter().all(|t| t.clips.is_empty())) {
        return Err(format!("this {} has no picture clips{}", format.name(), if edit.notes.is_empty() { String::new() } else { format!(": {}", edit.notes.join("; ")) }));
    }
    Ok(edit)
}

pub(crate) fn notes(report: Report) -> Vec<String> {
    report.entries.into_iter().map(|e| if e.count > 1 { format!("{} (x{})", e.message, e.count) } else { e.message }).collect()
}

// ------------------------------------------------------------------------------------------- EDL

fn read_edl(text: &str, name: &str, opts: &ReadOptions) -> Result<Edit> {
    // Avid writes the full path as `* FROM CLIP:`; the reader knows the same thing as `SOURCE FILE`.
    let text: String = text
        .lines()
        .map(|l| match l.trim_start().strip_prefix("* FROM CLIP:") {
            Some(rest) => format!("* SOURCE FILE:{rest}\n"),
            None => format!("{l}\n"),
        })
        .collect();
    let mut report = Report::default();
    let list = edl::parse(&text, &mut report);
    let rate = opts.rate.unwrap_or_else(|| edl::guess_rate(&list));
    let (width, height) = opts.size.unwrap_or((1920, 1080));
    // Record timecodes count one way for the whole list; an FCM line further down is about its source.
    let drop = list.events.first().is_some_and(|e| e.df) || list.events.iter().flat_map(|e| &e.lines).any(|l| l.tcs[2].df || l.tcs[3].df);
    let mixed_fcm = list.events.windows(2).any(|w| w[0].df != w[1].df);
    let picture = |l: &&edl::Line| l.chans.contains(&Channel::V);
    let start = list.events.iter().flat_map(|e| e.lines.iter().filter(picture).map(|l| l.tcs[2].frames(rate, drop))).min().unwrap_or(0);
    let mut edit = Edit { rate_guessed: opts.rate.is_none(), size_guessed: opts.size.is_none(), ..Default::default() };
    let mut media: HashMap<String, usize> = HashMap::new();
    let mut clips: Vec<Clip> = Vec::new();
    let mut audio = 0;
    let mut mismatched = 0;
    for ev in &list.events {
        audio += ev.lines.iter().filter(|l| !l.chans.contains(&Channel::V)).count();
        let lines: Vec<&edl::Line> = ev.lines.iter().filter(picture).collect();
        for (i, l) in lines.iter().enumerate() {
            let tc = |k: usize| l.tcs[k].frames(rate, if k < 2 { ev.df } else { drop });
            let (rec_in, mut rec_out) = (tc(2) - start, tc(3) - start);
            let incoming = l.trans != EdlTransition::Cut;
            let mut fade_in = 0;
            let black = |l: &edl::Line| l.reel.eq_ignore_ascii_case("BL") || l.reel.eq_ignore_ascii_case("BLACK");
            if incoming && l.dur > 0 {
                // Coming up from black leaves the shot before alone.
                let from_black = i.checked_sub(1).is_some_and(|p| black(lines[p]));
                if !from_black
                    && let Some(prev) = clips.iter_mut().rev().find(|c| c.rec_out == rec_in)
                {
                    prev.extend_tail(l.dur, rate);
                }
                fade_in = l.dur;
            }
            let (src_in, src_out) = (tc(0), tc(1));
            if rec_out <= rec_in {
                continue;
            }
            // A black event only ends or starts a fade; a gap shows the same thing.
            if black(l) {
                if let Some(prev) = clips.last_mut().filter(|c| fade_in > 0 && c.rec_out == rec_in + l.dur) {
                    prev.fade_out = l.dur;
                }
                continue;
            }
            let to = incoming && (ev.to_clip.is_some() || lines.len() > 1);
            let name = if to { ev.to_clip.as_ref() } else { ev.from_clip.as_ref() };
            let name = name.cloned().unwrap_or_else(|| l.reel.clone());
            let path = if lines.len() == 1 || ev.files.len() == lines.len() { ev.files.get(i).or(ev.files.first()).cloned() } else { None };
            let m2 = ev.m2.iter().find(|(r, _)| r.eq_ignore_ascii_case(&l.reel)).map(|(_, fps)| *fps);
            let (src_len, rec_len) = ((src_out - src_in).abs(), rec_out - rec_in);
            let mut clip = blank_clip(&name, 0, rec_in, rec_out);
            match m2 {
                Some(fps) if fps.abs() < 0.001 => clip.hold = true,
                Some(fps) => {
                    clip.speed = if (fps.abs() - rate.as_f64()).abs() < 0.051 { 1.0 } else { fps.abs() / rate.as_f64() };
                    clip.reverse = fps < 0.0 || src_out < src_in;
                }
                None if src_len != rec_len && src_len > 0 => {
                    if src_len == 1 && rec_len > 1 {
                        clip.hold = true;
                    } else {
                        clip.speed = src_len as f64 / rec_len as f64;
                        mismatched += 1;
                    }
                }
                None => {}
            }
            clip.src_tc = Some(src_in.min(src_out));
            clip.reel = Some(l.reel.clone()).filter(|r| !r.eq_ignore_ascii_case("AX"));
            clip.fade_in = fade_in;
            clip.transition = match l.trans {
                EdlTransition::Cut => None,
                EdlTransition::Dissolve => Some("Cross Dissolve".into()),
                EdlTransition::Wipe(n) => Some(format!("Wipe {n:03}")),
                _ => Some("Key".into()),
            };
            if let Some(e) = &ev.effect
                && !e.to_ascii_uppercase().contains("DISSOLVE")
            {
                clip.effects.push(e.clone());
            }
            let key = format!("{}|{}|{}", l.reel, name, path.as_deref().unwrap_or("")).to_lowercase();
            clip.media = *media.entry(key).or_insert_with(|| {
                let mut m = Media::new(MediaKind::File, &name);
                m.path = path.clone();
                m.reel = clip.reel.clone();
                edit.media.push(m);
                edit.media.len() - 1
            });
            // An event that ends in a fade already covers it; a clip can never run backwards.
            rec_out = rec_out.max(rec_in + 1);
            clip.rec_out = rec_out;
            clips.push(clip);
        }
    }
    clips.sort_by_key(|c| c.rec_in);
    edit.notes = notes(report);
    if mixed_fcm {
        edit.notes.push("the list switches between drop-frame and non-drop-frame; the record side is read one way throughout".into());
    }
    if mismatched > 0 {
        edit.notes.push(format!("{mismatched} event(s) have a different source and record length and no speed line (M2); the speed was worked out from the lengths"));
    }
    let sequence_name = list.title.filter(|t| !t.is_empty()).unwrap_or_else(|| name.into());
    // One list is one track; overlapping events (a list of several layers) go to tracks above.
    let mut tracks: Vec<Track> = Vec::new();
    for c in clips {
        let body = c.rec_in + c.fade_in;
        let i = tracks.iter().position(|t| t.clips.last().is_none_or(|p| p.rec_out - if c.fade_in > 0 { c.fade_in } else { 0 } <= c.rec_in && p.rec_in < body)).unwrap_or(tracks.len());
        if i == tracks.len() {
            tracks.push(Track { enabled: true, clips: Vec::new() });
        }
        tracks[i].clips.push(c);
    }
    edit.sequences.push(Sequence { name: sequence_name, rate, width, height, start_tc: start, drop, tracks, audio_clips: audio, nested: false });
    Ok(edit)
}

pub(crate) fn blank_clip(name: &str, media: usize, rec_in: i64, rec_out: i64) -> Clip {
    Clip {
        name: name.into(),
        reel: None,
        media,
        rec_in,
        rec_out,
        cut: rec_in,
        fade_in: 0,
        fade_out: 0,
        transition: None,
        src_in: None,
        src_tc: None,
        speed: 1.0,
        reverse: false,
        hold: false,
        ramp: false,
        enabled: true,
        fit: false,
        motion: Motion::default(),
        effects: Vec::new(),
        shot: None,
    }
}

// -------------------------------------------------------------------- XML, FCPXML, OpenTimelineIO

const FOREIGN: &str = "foreign:";

/// The standard effects, plus every other name kept as a "foreign" effect on its clip, so a problem
/// can be reported on the shot that has it instead of once for the whole file.
struct KeepNames;

impl ix::Catalog for KeepNames {
    fn effect(&self, id: &str) -> Option<ix::EffectDef> {
        match id.strip_prefix(FOREIGN) {
            Some(name) => self.effect_by_name(name),
            None => Standard.effect(id),
        }
    }
    fn effect_by_name(&self, name: &str) -> Option<ix::EffectDef> {
        Standard.effect_by_name(name).or_else(|| {
            Some(ix::EffectDef {
                id: format!("{FOREIGN}{name}"),
                name: name.into(),
                kind: ix::EffectKind::VideoTransition,
                category: String::new(),
                intrinsic: false,
                params: Vec::new(),
            })
        })
    }
    fn intrinsic(&self, kind: ix::TrackKind) -> Vec<ix::EffectInstance> {
        Standard.intrinsic(kind)
    }
}

fn read_interchange(text: &str, format: Format, name: &str, base: Option<&str>) -> Result<Edit> {
    let cleaned;
    let text = if format == Format::Fcp7Xml {
        if !text.contains("<xmeml") {
            return Err("this XML is not a Final Cut Pro or Premiere timeline".into());
        }
        cleaned = crate::retime::from_apps(&without_empty_effects(text));
        cleaned.as_str()
    } else {
        text
    };
    let opts = ix::ImportOptions { base_dir: base, name: Some(name), catalog: &KeepNames, namespace: "vcm" };
    let mut report = Report::default();
    let imported = match format {
        Format::Fcp7Xml => craft_timeline::fcp7::import(text, &opts, &mut report),
        Format::Fcpxml => craft_timeline::fcpxml::import(text, &opts, &mut report),
        Format::Otio => craft_timeline::otio::import(text, &opts, &mut report),
        _ => return Err("not a text timeline".into()),
    }
    .map_err(|e| e.to_string())?;
    let p = &imported.project;
    let ramps = if format == Format::Fcp7Xml { ramped_clips(text) } else { HashSet::new() };
    let mut edit = Edit { notes: notes(report), ..Default::default() };
    // Sequences first, so a nested one can be named by index; the ones a user picks come first.
    let mut order: Vec<ix::ItemId> = imported.sequences.clone();
    order.extend(p.items.iter().filter(|(id, i)| i.as_sequence().is_some() && !imported.sequences.contains(id)).map(|(id, _)| *id));
    let index: HashMap<ix::ItemId, usize> = order.iter().enumerate().map(|(i, id)| (*id, i)).collect();
    let mut media: HashMap<ix::ItemId, usize> = HashMap::new();
    for (n, id) in order.iter().enumerate() {
        let (Some(item), Some(seq)) = (p.item(*id), p.sequence(*id)) else { continue };
        let rate = seq.settings.frame_rate;
        let mut tracks = Vec::new();
        for t in &seq.video_tracks {
            let mut clips: Vec<Clip> = Vec::new();
            let mut ids: HashMap<ix::ClipId, usize> = HashMap::new();
            for ti in &t.items {
                let rec_in = nearest(rate, ti.start);
                let rec_out = nearest(rate, ti.end());
                if rec_out <= rec_in {
                    edit.notes.push(format!("clip \"{}\" is shorter than a frame; skipped", ti.name));
                    continue;
                }
                let m = *media.entry(ti.item).or_insert_with(|| {
                    edit.media.push(ix_media(p, ti.item, &index));
                    edit.media.len() - 1
                });
                let mut c = blank_clip(&ti.name, m, rec_in, rec_out);
                let src = ti.frame_hold.unwrap_or(ti.source_in);
                c.src_in = Some(src);
                c.hold = ti.frame_hold.is_some();
                c.speed = if (ti.speed - 1.0).abs() < 1e-4 { 1.0 } else { ti.speed.abs() };
                c.reverse = ti.reverse;
                c.enabled = ti.enabled;
                c.fit = ti.scale_to_frame;
                let file = &edit.media[m];
                c.reel = file.reel.clone();
                c.src_tc = file.start_tc.map(|tc| tc + nearest(file.rate.unwrap_or(rate), src));
                c.ramp = ramps.contains(&ti.name) || ti.effect(craft_timeline::fx::TIME_REMAP).is_some_and(|e| e.is_animated());
                read_motion(ti, &mut c);
                // A freeze as the applications write one, however they counted it.
                if !c.hold && !c.reverse && crate::retime::frozen(c.speed, c.len() as f64) && c.motion.all().all(|a| a.keys.is_empty()) {
                    (c.hold, c.speed) = (true, 1.0);
                }
                ids.insert(ti.id, clips.len());
                clips.push(c);
            }
            for tr in &t.transitions {
                let (start, end) = (nearest(rate, tr.start), nearest(rate, tr.end()));
                let name = tr.effect.effect.strip_prefix(FOREIGN).map(String::from).unwrap_or_else(|| {
                    ix::Catalog::effect(&Standard, &tr.effect.effect).map(|d| d.name).unwrap_or_else(|| tr.effect.effect.clone())
                });
                let from = tr.from.and_then(|i| ids.get(&i)).copied();
                let to = tr.to.and_then(|i| ids.get(&i)).copied();
                join_cut(&mut clips, from, to, start, end, name, rate);
            }
            tracks.push(Track { enabled: t.enabled, clips });
        }
        edit.sequences.push(Sequence {
            name: item.name.clone(),
            rate,
            width: seq.settings.width,
            height: seq.settings.height,
            start_tc: seq.start_timecode,
            drop: seq.settings.drop_frame,
            tracks,
            audio_clips: seq.audio_tracks.iter().map(|t| t.items.len()).sum(),
            nested: n >= imported.sequences.len(),
        });
    }
    Ok(edit)
}

/// Put a transition from `start` to `end` between two clips of a track, or at one's edge: both run
/// for its whole length.
pub(crate) fn join_cut(clips: &mut [Clip], from: Option<usize>, to: Option<usize>, start: i64, end: i64, name: String, rate: FrameRate) {
    if let Some(i) = to {
        let head = clips[i].rec_in - start;
        clips[i].extend_head(head, rate);
        clips[i].fade_in = end - start;
        clips[i].transition = Some(name);
    }
    if let Some(o) = from {
        let tail = end - clips[o].rec_out;
        clips[o].extend_tail(tail, rate);
        if to.is_none() {
            clips[o].fade_out = end - start;
        }
    }
}

pub(crate) fn nearest(rate: FrameRate, t: Tick) -> i64 {
    rate.frame_at(rate.snap_nearest(t))
}

fn ix_media(p: &ix::Project, id: ix::ItemId, index: &HashMap<ix::ItemId, usize>) -> Media {
    if let Some(n) = index.get(&id) {
        return Media::new(MediaKind::Nested(*n), &p.item(id).map(|i| i.name.clone()).unwrap_or_default());
    }
    let Some(item) = p.item(id) else { return Media::new(MediaKind::Generator("missing item".into()), "missing item") };
    let Some((_, clip, _)) = p.resolve_media(id) else {
        let what = if let ix::ItemKind::Uncarried { what, .. } = &item.kind { what.clone() } else { item.name.clone() };
        return Media::new(MediaKind::Generator(what), &item.name);
    };
    let (kind, path) = match &clip.media {
        ix::MediaRef::File { path } => (MediaKind::File, Some(path.clone())),
        ix::MediaRef::Generator(ix::Generator::BlackVideo) => (MediaKind::Black, None),
        ix::MediaRef::Generator(ix::Generator::ColorMatte { color }) => (MediaKind::Color(*color), None),
        ix::MediaRef::Generator(g) => (MediaKind::Generator(g.label()), None),
    };
    let mut m = Media::new(kind, &clip.info.name);
    m.path = path;
    m.reel = ["Tape Name", "Reel", "Reel Name"].iter().find_map(|k| item.metadata.get(*k)).filter(|r| !r.is_empty()).cloned();
    m.start_tc = clip.info.start_timecode;
    m.rate = Some(clip.frame_rate());
    m.duration = Some(clip.info.duration).filter(|d| *d > Tick::ZERO);
    m.size = clip.info.video.as_ref().map(|v| (v.width, v.height)).filter(|s| s.0 > 0 && s.1 > 0);
    let file = m.path.as_deref().unwrap_or(&m.name);
    let one_frame = m.duration.is_none_or(|d| d <= m.rate.unwrap_or_default().frame_duration());
    m.still = clip.info.kind == ix::MediaKind::Still || (crate::media::is_image(file) && (one_frame || crate::media::numbered(file).is_none()));
    m
}

fn read_motion(ti: &ix::TrackItem, c: &mut Clip) {
    use craft_timeline::fx::{MOTION, OPACITY, TIME_REMAP};
    let number = |e: &ix::EffectInstance, id: &str| -> Option<Anim> { e.param(id).and_then(|p| anim(p, |v| v.as_f64().map(|n| [n, n]))) };
    let point = |e: &ix::EffectInstance, id: &str| -> Option<Anim> { e.param(id).and_then(|p| anim(p, |v| v.as_vec2().filter(|p| p.x.is_finite() && p.y.is_finite()).map(|p| [p.x, p.y]))) };
    for e in &ti.effects {
        match e.effect.as_str() {
            MOTION if e.enabled => {
                let is_default = |a: &Anim, d: f64| a.keys.is_empty() && a.value == [d, d];
                c.motion.position = point(e, "position");
                c.motion.anchor = point(e, "anchor");
                c.motion.rotation = number(e, "rotation").filter(|a| !is_default(a, 0.0));
                c.motion.scale = number(e, "scale").filter(|a| !is_default(a, 100.0));
                if e.param("uniform_scale").and_then(|p| p.value.as_bool()) == Some(false)
                    && let Some(w) = number(e, "scale_width")
                {
                    let s = c.motion.scale.get_or_insert(Anim { value: [100.0; 2], keys: vec![], eased: false });
                    s.value[0] = w.value[0];
                }
            }
            OPACITY if e.enabled => {
                c.motion.opacity = number(e, "opacity").filter(|a| !(a.keys.is_empty() && a.value[0] == 100.0));
                c.motion.blend = e.param("blend").and_then(|p| p.value.as_f64()).filter(|v| *v != 0.0).map(|v| BLEND_NUMBERS.iter().position(|n| f64::from(*n) == v).map_or("other", |i| BLENDS[i]).into());
            }
            MOTION | OPACITY | TIME_REMAP => {}
            other if e.enabled => c.effects.push(other.strip_prefix(FOREIGN).unwrap_or(other).into()),
            _ => {}
        }
    }
}

fn anim(p: &ix::Param, get: impl Fn(&ix::ParamValue) -> Option<[f64; 2]>) -> Option<Anim> {
    let keys: Vec<_> = p.keyframes.iter().filter_map(|k| get(&k.value).map(|v| (k.time, v))).collect();
    let eased = p.keyframes.iter().any(|k| k.interp != ix::Interpolation::Linear);
    let value = get(&p.value).or(keys.first().map(|k| k.1))?;
    Some(Anim { value, keys, eased })
}

/// The numbers craft-timeline gives the modes of [`BLENDS`].
pub(crate) const BLEND_NUMBERS: [u32; 10] = [2, 3, 7, 8, 10, 12, 13, 14, 19, 21];

/// Resolve writes a Crop of zero on every clip, and Premiere a Distort that does nothing. Leave those
/// out, so an effect that is reported is one that does something.
fn without_empty_effects(text: &str) -> String {
    let opts = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let Ok(doc) = roxmltree::Document::parse_with_options(text, opts) else { return text.into() };
    let child = |n: roxmltree::Node, tag: &str| n.children().find(|c| c.has_tag_name(tag)).and_then(|c| c.text()).unwrap_or("").trim().to_string();
    let zero = |s: String| s.parse::<f64>().is_ok_and(|v| v == 0.0);
    let mut out = text.to_string();
    let empty: Vec<_> = doc
        .descendants()
        .filter(|n| n.has_tag_name("filter"))
        .filter(|f| {
            let Some(e) = f.children().find(|c| c.has_tag_name("effect")) else { return false };
            let params: Vec<_> = e.children().filter(|p| p.has_tag_name("parameter")).collect();
            let still = params.iter().all(|p| p.children().filter(|k| k.has_tag_name("keyframe")).all(|k| zero(child(k, "value"))));
            match child(e, "effectid").to_lowercase().as_str() {
                "crop" => still && !params.is_empty() && params.iter().all(|p| zero(child(*p, "value"))),
                "deformation" => still && params.iter().filter(|p| child(**p, "parameterid") == "aspect").all(|p| zero(child(*p, "value"))) && params.iter().all(|p| child(*p, "parameterid") == "aspect"),
                _ => false,
            }
        })
        .map(|f| f.range())
        .collect();
    for r in empty.into_iter().rev() {
        out.replace_range(r, "");
    }
    out
}

/// Names of the clips whose Final Cut XML describes a speed ramp. The reader only says that the file
/// has some.
fn ramped_clips(text: &str) -> HashSet<String> {
    let opts = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let Ok(doc) = roxmltree::Document::parse_with_options(text, opts) else { return HashSet::new() };
    let child = |n: roxmltree::Node, tag: &str| n.children().find(|c| c.has_tag_name(tag)).and_then(|c| c.text()).unwrap_or("").trim().to_string();
    doc.descendants()
        .filter(|n| n.has_tag_name("effect") && child(*n, "effectid") == "timeremap")
        .filter(|e| {
            e.children().filter(|p| p.has_tag_name("parameter")).any(|p| {
                let id = child(p, "parameterid");
                let keys: HashSet<String> = p.children().filter(|k| k.has_tag_name("keyframe")).map(|k| child(k, "value")).collect();
                (id == "variablespeed" && !matches!(child(p, "value").to_ascii_lowercase().as_str(), "" | "0" | "false")) || (id == "speed" && keys.len() > 1)
            })
        })
        .filter_map(|e| e.ancestors().find(|a| a.has_tag_name("clipitem")).map(|c| child(c, "name")))
        .collect()
}

// ------------------------------------------------------------------------------------------- AAF

fn read_aaf(bytes: &[u8]) -> Result<Edit> {
    let mut report = Report::default();
    let doc = craft_aaf::aaf::read(bytes, &mut report).map_err(|e| format!("cannot read this AAF: {e}"))?;
    let mut edit = Edit { format: "AAF".into(), notes: notes(report), ..Default::default() };
    let tops = doc.compositions.len();
    for s in &doc.sources {
        let kind = match s.nested {
            Some(n) => MediaKind::Nested(tops + n),
            None => MediaKind::File,
        };
        let mut m = Media::new(kind, &s.name);
        m.path = s.path.clone();
        m.start_tc = s.start_tc;
        m.rate = Some(s.frame_rate);
        m.duration = Some(s.length).filter(|d| *d > Tick::ZERO);
        m.size = (s.width > 0 && s.height > 0).then_some((s.width, s.height));
        edit.media.push(m);
    }
    for (n, comp) in doc.compositions.iter().chain(&doc.nested).enumerate() {
        let rate = comp.rate;
        let mut tracks = Vec::new();
        for t in comp.tracks.iter().filter(|t| t.kind == aaf::CKind::Picture) {
            tracks.push(Track { enabled: true, clips: aaf_track(t, &doc, rate) });
        }
        let audio_clips = comp.tracks.iter().filter(|t| t.kind == aaf::CKind::Sound).flat_map(|t| &t.items).filter(|i| matches!(i, aaf::CItem::Clip(_))).count();
        edit.sequences.push(Sequence {
            name: comp.name.clone(),
            rate,
            width: if comp.width > 0 { comp.width } else { 1920 },
            height: if comp.height > 0 { comp.height } else { 1080 },
            start_tc: comp.start_tc,
            drop: comp.drop,
            tracks,
            audio_clips,
            nested: n >= tops,
        });
        edit.size_guessed |= comp.width == 0;
    }
    if edit.sequences.iter().all(|s| s.tracks.iter().all(|t| t.clips.is_empty())) {
        return Err(format!("this AAF has no picture clips{}", if edit.notes.is_empty() { String::new() } else { format!(": {}", edit.notes.join("; ")) }));
    }
    Ok(edit)
}

fn aaf_track(t: &aaf::CTrack, doc: &aaf::Document, rate: FrameRate) -> Vec<Clip> {
    let mut clips: Vec<Clip> = Vec::new();
    let mut pos = Tick::ZERO;
    let mut pending: Option<(&aaf::CTransition, i64, bool)> = None;
    for item in &t.items {
        match item {
            aaf::CItem::Transition(tr) => {
                // A transition overlaps both neighbours: the next segment starts where it starts.
                pos = pos - tr.len;
                let touches = clips.last().is_some_and(|c| c.rec_out == nearest(rate, pos + tr.len));
                pending = Some((tr, nearest(rate, pos), touches));
            }
            aaf::CItem::Filler(len) => {
                if let Some((tr, _, true)) = pending.take()
                    && let Some(last) = clips.last_mut()
                {
                    last.fade_out = nearest(rate, tr.len);
                }
                pos = pos + *len;
            }
            aaf::CItem::Clip(c) => {
                let (rec_in, rec_out) = (nearest(rate, pos), nearest(rate, pos + c.len));
                pos = pos + c.len;
                if rec_out <= rec_in {
                    continue;
                }
                let mut clip = blank_clip(&c.name, c.source, rec_in, rec_out);
                clip.src_in = Some(c.start);
                if let Some(s) = doc.sources.get(c.source) {
                    clip.src_tc = s.start_tc.map(|tc| tc + nearest(s.tc_rate, c.start));
                    if clip.name.is_empty() {
                        clip.name = s.name.clone();
                    }
                }
                if let Some((tr, _, _)) = pending.take() {
                    clip.fade_in = nearest(rate, tr.len);
                    clip.cut = rec_in + nearest(rate, tr.cut);
                    clip.transition = Some(if tr.effect == "cross_dissolve" { "Cross Dissolve".into() } else { tr.effect.clone() });
                }
                clips.push(clip);
            }
        }
    }
    clips
}
