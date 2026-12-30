//! Premiere projects (`.prproj`). craft-prproj reads the structure: sequences, tracks, clips, media
//! and transitions. What it leaves out is read here from the same XML: reverse, freezes, speed
//! ramps, opacity, anchor, fit, multicam picks, and what the project knows about each file.
//!
//! A clip has its own clock: it starts at `InPoint` and runs at the playback speed. Played forward
//! that clock is the media time; reversed, it counts back from the end of the media.
use crate::Result;
use crate::model::*;
use crate::read::{blank_clip, join_cut, nearest, notes};
use craft_prproj::{Item, Report};
use craft_timeline::{FrameRate, Tick};
use roxmltree::Node;
use std::collections::HashMap;
use std::io::Read;

const TICKS: f64 = 254_016_000_000.0;
/// The blending modes other formats have too, by the number scripts use.
const BLEND: [(i64, &str); 10] = [(3, "darken"), (17, "multiply"), (11, "lighten"), (22, "screen"), (14, "add"), (19, "overlay"), (23, "softlight"), (8, "hardlight"), (5, "difference"), (25, "subtract")];
/// `VideoTimeDisplayFormat` of 29.97 and 59.94 drop-frame.
const DROP: [&str; 2] = ["102", "106"];

pub(crate) fn read(bytes: &[u8], base: Option<&str>) -> Result<Edit> {
    let mut report = Report::default();
    let doc = craft_prproj::read(bytes, base, &mut report).map_err(|e| format!("cannot read this Premiere project: {e}"))?;
    let text = if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(bytes).take(craft_prproj::MAX_DOCUMENT_BYTES as u64).read_to_end(&mut out).map_err(|e| e.to_string())?;
        craft_timeline::decode_text(&out)
    } else {
        craft_timeline::decode_text(bytes)
    };
    let xml = roxmltree::Document::parse(&text).map_err(|e| format!("cannot read this Premiere project: {e}"))?;
    let x = Objects::new(&xml);
    let mut edit = Edit { format: "Premiere project".into(), notes: notes(report), ..Default::default() };

    // The sequences a user picks come first, the ones only used inside another after them.
    let inside = |uid: &str| doc.sequences.iter().any(|s| s.object_uid != uid && s.tracks.iter().flat_map(|t| &t.items).any(|i| i.nested_sequence.as_deref() == Some(uid)));
    let (mut order, nested): (Vec<_>, Vec<_>) = doc.sequences.iter().partition(|s| !inside(&s.object_uid));
    let tops = order.len();
    order.extend(nested);
    let index: HashMap<&str, usize> = order.iter().enumerate().map(|(i, s)| (s.object_uid.as_str(), i)).collect();
    let mut media: HashMap<String, usize> = HashMap::new();
    let mut cameras: Vec<(usize, usize)> = Vec::new();
    for (n, s) in order.iter().enumerate() {
        let rate = s.frame_rate.unwrap_or_default();
        if s.frame_rate.is_none() {
            edit.notes.push(format!("sequence \"{}\" does not say its frame rate; {} is used", s.name, rate.as_f64()));
        }
        let node = x.by_id.get(s.object_uid.as_str()).copied();
        let property = |name: &str| node.and_then(|n| n.descendants().find(|d| d.has_tag_name(name))).and_then(|d| d.text()).map(str::trim);
        let mut video: Vec<_> = s.tracks.iter().filter(|t| t.kind == "video").collect();
        video.sort_by_key(|t| t.index);
        let mut tracks = Vec::new();
        for t in video {
            let mut clips: Vec<Clip> = Vec::new();
            let mut joins: Vec<Join> = Vec::new();
            let mut items: Vec<_> = t.items.iter().collect();
            items.sort_by_key(|i| i.start);
            for item in items {
                let (rec_in, rec_out) = (nearest(rate, item.start), nearest(rate, item.end));
                if rec_out <= rec_in {
                    edit.notes.push(format!("clip \"{}\" is shorter than a frame; skipped", item.label));
                    continue;
                }
                let placed = Placed::new(&x, item);
                let m = media_of(&x, item, &placed, &index, &mut media, &mut cameras, order.len(), &mut edit);
                let mut c = blank_clip(&item.label, m, rec_in, rec_out);
                c.enabled = !item.disabled;
                c.fit = placed.text(placed.video, "ScaleToFramePolicy") == Some("1");
                let clock = timing(&x, item, &placed, &edit.media[m], &mut c, rate);
                components(&x, &placed, &edit.media[m], (s.width, s.height), clock, rate, &mut c);
                if item.adjustment_layer.is_some() {
                    if c.effects.is_empty() {
                        continue;
                    }
                    c.enabled = false;
                }
                let file = &edit.media[m];
                c.reel = file.reel.clone();
                c.src_tc = file.start_tc.zip(c.src_in).map(|(tc, src)| tc + nearest(file.rate.unwrap_or(rate), src));
                for tr in &item.transitions {
                    let edge = if tr.head { item.start } else { item.end };
                    let start = tr.start.unwrap_or(if tr.head { edge } else { edge - tr.duration });
                    let known = (!tr.object_id.is_empty()).then(|| joins.iter_mut().find(|j| j.id == tr.object_id)).flatten();
                    let j = match known {
                        Some(j) => j,
                        None => {
                            joins.push(Join { id: tr.object_id.clone(), from: None, to: None, start: nearest(rate, start), end: nearest(rate, tr.end.unwrap_or(start + tr.duration)), name: tr.name.clone() });
                            joins.last_mut().expect("just pushed")
                        }
                    };
                    *(if tr.head { &mut j.to } else { &mut j.from }) = Some(clips.len());
                }
                clips.push(c);
            }
            for j in joins {
                join_cut(&mut clips, j.from, j.to, j.start, j.end, j.name, rate);
            }
            tracks.push(Track { enabled: !t.muted, clips });
        }
        edit.sequences.push(Sequence {
            name: s.name.clone(),
            rate,
            width: s.width,
            height: s.height,
            start_tc: property("MZ.ZeroPoint").and_then(|t| t.parse().ok()).map_or(0, |t| nearest(rate, Tick(t))),
            drop: property("MZ.Sequence.VideoTimeDisplayFormat").is_some_and(|f| DROP.contains(&f)),
            tracks,
            audio_clips: s.tracks.iter().filter(|t| t.kind == "audio").map(|t| t.items.len()).sum(),
            nested: n >= tops,
        });
    }
    // A multicam clip plays one track of its sequence: a copy with only that one on.
    for (from, camera) in cameras {
        let mut s = edit.sequences[from].clone();
        s.name = format!("{} (camera {})", s.name, camera + 1);
        s.nested = true;
        for (i, t) in s.tracks.iter_mut().enumerate() {
            t.enabled = i == camera;
        }
        edit.sequences.push(s);
    }
    if edit.sequences.is_empty() {
        return Err("this Premiere project has no sequences".into());
    }
    Ok(edit)
}

struct Join {
    id: String,
    from: Option<usize>,
    to: Option<usize>,
    start: i64,
    end: i64,
    name: String,
}

/// The objects of a project by `ObjectID` or `ObjectUID`; they all sit directly under the root.
struct Objects<'a, 'i> {
    by_id: HashMap<&'a str, Node<'a, 'i>>,
}

impl<'a, 'i> Objects<'a, 'i> {
    fn new(doc: &'a roxmltree::Document<'i>) -> Self {
        let by_id = doc.root_element().children().filter_map(|n| n.attribute("ObjectID").or(n.attribute("ObjectUID")).map(|id| (id, n))).collect();
        Objects { by_id }
    }
    /// The object that `node` points to.
    fn follow(&self, node: Option<Node<'a, 'i>>) -> Option<Node<'a, 'i>> {
        let n = node?;
        self.by_id.get(n.attribute("ObjectRef").or(n.attribute("ObjectURef"))?).copied()
    }
}

/// The element at `path`, one tag per level.
fn at<'a, 'i>(node: Option<Node<'a, 'i>>, path: &str) -> Option<Node<'a, 'i>> {
    path.split('/').try_fold(node?, |n, tag| n.children().find(|c| c.has_tag_name(tag)))
}

/// The records behind one clip on a track.
struct Placed<'a, 'i> {
    item: Option<Node<'a, 'i>>,
    master: Option<Node<'a, 'i>>,
    video: Option<Node<'a, 'i>>,
    clip: Option<Node<'a, 'i>>,
    source: Option<Node<'a, 'i>>,
    media: Option<Node<'a, 'i>>,
    stream: Option<Node<'a, 'i>>,
}

impl<'a, 'i> Placed<'a, 'i> {
    fn new(x: &Objects<'a, 'i>, item: &Item) -> Self {
        let node = x.by_id.get(item.object_id.as_str()).copied();
        let sub = x.follow(at(node, "ClipTrackItem/SubClip"));
        let video = x.follow(at(sub, "Clip"));
        let clip = at(video, "Clip");
        let source = x.follow(at(clip, "Source"));
        let media = x.follow(at(source, "MediaSource/Media"));
        Placed { item: node, master: x.follow(at(sub, "MasterClip")), video, clip, source, media, stream: x.follow(at(media, "VideoStream")) }
    }
    fn text(&self, node: Option<Node<'a, 'i>>, path: &str) -> Option<&'a str> {
        at(node, path).and_then(|n| n.text()).map(str::trim).filter(|t| !t.is_empty())
    }
    fn ticks(&self, node: Option<Node<'a, 'i>>, path: &str) -> Option<Tick> {
        self.text(node, path)?.parse().ok().map(Tick)
    }
    /// A still, a matte or another picture without an end.
    fn endless(&self) -> bool {
        self.text(self.media, "Infinite") == Some("true")
    }
}

#[allow(clippy::too_many_arguments)]
fn media_of(x: &Objects, item: &Item, p: &Placed, index: &HashMap<&str, usize>, known: &mut HashMap<String, usize>, cameras: &mut Vec<(usize, usize)>, sequences: usize, edit: &mut Edit) -> usize {
    let nested = item.nested_sequence.as_deref().and_then(|uid| index.get(uid)).copied();
    let camera = nested.filter(|_| p.text(p.clip, "IsMulticam") == Some("true")).and_then(|n| Some((n, p.text(p.clip, "SelectedTrackIndex")?.parse().ok()?)));
    let of_file = || p.media.and_then(|m| m.attribute("ObjectUID").or(m.attribute("ObjectID"))).map(String::from).or_else(|| item.media_path.clone());
    let (key, kind) = if item.adjustment_layer.is_some() {
        ("adjustment".into(), MediaKind::Generator("Adjustment layer".into()))
    } else if let Some((n, track)) = camera {
        let at = cameras.iter().position(|c| *c == (n, track)).unwrap_or_else(|| {
            cameras.push((n, track));
            cameras.len() - 1
        });
        (format!("camera {n} {track}"), MediaKind::Nested(sequences + at))
    } else if let Some(n) = nested {
        (format!("sequence {n}"), MediaKind::Nested(n))
    } else if let Some(g) = &item.synthetic {
        let kind = match g.code.as_str() {
            "BLAK" => MediaKind::Black,
            "COLR" => matte(p).map_or_else(|| MediaKind::Generator("Color Matte".into()), MediaKind::Color),
            _ => MediaKind::Generator(item.label.clone()),
        };
        (format!("generated {}", g.media), kind)
    } else if item.graphic || item.text.is_some() {
        (format!("graphic {}", item.object_id), MediaKind::Generator(item.label.clone()))
    } else {
        (of_file().unwrap_or_else(|| format!("clip {}", item.object_id)), MediaKind::File)
    };
    if let Some(m) = known.get(&key) {
        return *m;
    }
    let file = kind == MediaKind::File;
    let name = p.text(p.master, "Name").unwrap_or(&item.label);
    let mut m = Media::new(kind, name);
    if file {
        let own = p.ticks(p.stream, "FrameRate");
        let set = p.ticks(p.stream, "OveriddenFrameRate").filter(|_| p.text(p.stream, "IsFrameRateOverridden") == Some("true"));
        let per_frame = |t: Tick| (t.0 > 0).then(|| FrameRate::from_f64(TICKS / t.0 as f64));
        m.path = item.media_path.clone().or_else(|| p.text(p.media, "RelativePath").map(String::from));
        m.still = p.endless();
        m.rate = set.or(own).filter(|_| !m.still).and_then(per_frame);
        m.duration = p.ticks(p.stream, "Duration").filter(|_| !m.still);
        m.size = p.text(p.stream, "FrameRect").and_then(|r| {
            let v: Vec<u32> = r.split(',').filter_map(|v| v.trim().parse().ok()).collect();
            (v.len() == 4 && v[2] > v[0] && v[3] > v[1]).then(|| (v[2] - v[0], v[3] - v[1]))
        });
        let tc = p.ticks(p.media, "AlternateStart").filter(|_| p.text(p.media, "UseAlternateStart") == Some("true"));
        m.start_tc = tc.zip(m.rate).map(|(t, r)| nearest(r, t));
        m.reel = p.text(x.follow(at(p.master, "LoggingInfo")), "TapeName").map(String::from);
        if set.is_some() && set != own {
            edit.notes.push(format!("\"{name}\" is set to play at {} fps in Premiere (Interpret Footage), not at the rate of the file", m.rate.map_or(0.0, |r| r.as_f64())));
        }
    }
    edit.media.push(m);
    known.insert(key, edit.media.len() - 1);
    edit.media.len() - 1
}

/// The colour of a Color Matte: red, green, blue in the importer's own eight bytes.
fn matte(p: &Placed) -> Option<[f32; 4]> {
    use base64::Engine;
    let text: String = p.text(p.media, "ImporterPrefs")?.split_whitespace().collect();
    let b = base64::engine::general_purpose::STANDARD.decode(text).ok()?;
    (b.len() == 8 && b[3..] == [0, 1, 0, 0, 0]).then(|| [b[0] as f32 / 255.0, b[1] as f32 / 255.0, b[2] as f32 / 255.0, 1.0])
}

/// What turns a time on the clip's clock, where its keys are, into the media time of our clip.
struct Clock {
    start: f64,
    speed: f64,
    rec_in: f64,
}

/// Fill in what plays and how fast.
fn timing(x: &Objects, item: &Item, p: &Placed, m: &Media, c: &mut Clip, rate: FrameRate) -> Clock {
    let start = p.ticks(p.clip, "InPoint").unwrap_or(item.source_in);
    c.speed = if (item.speed.abs() - 1.0).abs() < 1e-6 || item.speed == 0.0 { 1.0 } else { item.speed.abs() };
    let clock = Clock { start: start.0 as f64, speed: c.speed, rec_in: item.start.0 as f64 };
    if p.endless() {
        (c.src_in, c.speed) = (Some(Tick::ZERO), 1.0);
        return clock;
    }
    let len = c.span(rate);
    c.src_in = Some(start);
    if crate::retime::frozen(c.speed, c.len() as f64) {
        (c.hold, c.speed) = (true, 1.0);
        return clock;
    }
    if let Some(mode) = p.text(p.video, "FrameHold").filter(|m| *m != "0") {
        c.hold = true;
        c.speed = 1.0;
        match p.ticks(p.video, "FrameHoldStart").filter(|_| mode == "4") {
            Some(t) => c.src_in = Some(t),
            None => c.effects.push("Frame Hold (its frame is not certain)".into()),
        }
        return clock;
    }
    if let Some(curve) = x.follow(at(x.follow(at(p.clip, "TimeRemapping")), "Keyframes")).and_then(|k| p.text(Some(k), "Keyframes")) {
        let keys: Vec<(f64, f64)> = curve.split(';').filter_map(|k| {
            let mut f = k.split(',');
            Some((f.next()?.trim().parse().ok()?, f.next()?.trim().parse::<f64>().ok()? * TICKS))
        }).collect();
        if keys.len() > 1 {
            ramp(c, &keys, start.0 as f64, len.0 as f64, rate);
            return clock;
        }
    }
    if p.text(p.clip, "PlayBackwards") == Some("true") {
        c.reverse = true;
        let whole = p.ticks(p.source, "OriginalDuration").filter(|_| matches!(m.kind, MediaKind::Nested(_))).or(m.duration);
        c.src_in = whole.map(|d| d - start - len);
        if whole.is_none() {
            c.effects.push("Reverse (the length of the media is not known, so neither is the frame)".into());
        }
    }
    clock
}

/// A speed ramp keeps its first and last frame at one constant speed, unless that is all it was.
fn ramp(c: &mut Clip, keys: &[(f64, f64)], from: f64, len: f64, rate: FrameRate) {
    let shown = |t: f64| {
        let i = keys.iter().rposition(|k| k.0 <= t).unwrap_or(0).min(keys.len() - 2);
        let (a, b) = (keys[i], keys[i + 1]);
        a.1 + (t - a.0) * (b.1 - a.1) / (b.0 - a.0).max(1.0)
    };
    let (first, last) = (shown(from), shown(from + len));
    let n = c.len();
    let frame = rate.frame_duration().0 as f64;
    c.ramp = (0..n).any(|i| {
        let u = i as f64 / n as f64;
        (shown(from + len * u) - (first + (last - first) * u)).abs() > frame / 2.0
    });
    c.hold = !c.ramp && (last - first).abs() < frame / 2.0;
    c.reverse = !c.hold && last < first;
    let played = rate.tick_of(n).0 as f64;
    c.speed = if c.hold || last == first { 1.0 } else { (last - first).abs() / played };
    c.src_in = Some(Tick(first.min(last).round() as i64));
}

/// Position, scale, rotation, anchor and opacity, and the names of everything else on the clip.
fn components(x: &Objects, p: &Placed, m: &Media, frame: (u32, u32), clock: Clock, rate: FrameRate, c: &mut Clip) {
    // From the clip's clock to our media time, by way of the sequence.
    let origin = rate.tick_of(c.rec_in).0 as f64;
    let time = |t: f64| {
        let along = (t - clock.start) / clock.speed + clock.rec_in - origin;
        let (src, speed) = (c.src_in.unwrap_or(Tick::ZERO).0 as f64, c.speed);
        Tick(if c.hold {
            src + along
        } else if c.reverse {
            src + (rate.tick_of(c.len()).0 as f64 - along) * speed
        } else {
            src + along * speed
        }.round() as i64)
    };
    let step = rate.frame_duration().0 as f64 * clock.speed / 100.0;
    let mut motion = Motion::default();
    let mut effects = Vec::new();
    for e in chain(x, x.follow(at(p.item, "ClipTrackItem/ComponentOwner/Components"))) {
        let own = at(Some(e), "Component");
        let on = p.text(own, "Bypass") != Some("true");
        let name = p.text(own, "DisplayName").or(p.text(Some(e), "MatchName")).unwrap_or("Effect");
        let params: Vec<_> = at(own, "Params").into_iter().flat_map(|l| l.children()).filter_map(|r| x.follow(Some(r))).collect();
        let raw = |id: &str| params.iter().copied().find(|n| p.text(Some(*n), "ParameterID") == Some(id));
        let get = |id: &str| raw(id).and_then(|n| anim(p, n, step, &time));
        if at(own, "SubComponents").is_some_and(|s| s.children().any(|c| c.is_element())) && on {
            effects.push(format!("Mask on {name}"));
        }
        match p.text(Some(e), "MatchName") {
            _ if !on => {}
            Some("AE.ADBE Motion") => {
                let moved = |a: &Anim, d: f64| !a.keys.is_empty() || a.value.iter().any(|v| (v - d).abs() > 1e-6);
                let sized = |a: Anim, (w, h): (u32, u32)| {
                    let by = |v: [f64; 2]| [v[0] * w as f64, v[1] * h as f64];
                    Anim { value: by(a.value), keys: a.keys.into_iter().map(|(t, v)| (t, by(v))).collect(), eased: a.eased }
                };
                motion.position = get("1").filter(|a| moved(a, 0.5)).map(|a| sized(a, frame));
                if let Some(a) = get("6").filter(|a| moved(a, 0.5)) {
                    match m.size.or(if let MediaKind::Nested(_) = m.kind { Some(frame) } else { None }) {
                        Some(size) => motion.anchor = Some(sized(a, size)),
                        None => effects.push("Anchor point (the size of the media is not known)".into()),
                    }
                    motion.position.get_or_insert(Anim { value: [frame.0 as f64 / 2.0, frame.1 as f64 / 2.0], keys: vec![], eased: false });
                }
                let even = raw("4").is_none_or(|n| still_value(p, n) != Some("false"));
                let height = get("2");
                motion.scale = if even { height } else { height.zip(get("3")).map(|(h, w)| both(&w, &h)) }.filter(|a| moved(a, 100.0));
                motion.rotation = get("5").filter(|a| moved(a, 0.0));
                if ["8", "9", "10", "11"].iter().filter_map(|id| get(id)).any(|a| moved(&a, 0.0)) {
                    effects.push("Crop".into());
                }
            }
            Some("AE.ADBE Opacity") => {
                motion.opacity = get("1").filter(|a| !a.keys.is_empty() || a.value[0] != 100.0);
                // Two menus say the same: 3 is the one in the panel (0 is Normal), 2 has the numbers scripts use.
                let menu = |id: &str| raw(id).and_then(|n| still_value(p, n)).and_then(|v| v.parse::<f64>().ok()).map(|v| v as i64);
                motion.blend = menu("3").filter(|v| *v != 0).map(|_| menu("2").and_then(|v| BLEND.iter().find(|b| b.0 == v)).map_or("other", |b| b.1).into());
            }
            _ if p.text(own, "Intrinsic") == Some("true") => {}
            _ => effects.push(name.into()),
        }
    }
    let source = x.follow(p.master.and_then(|m| m.descendants().find(|n| n.has_tag_name("VideoComponentChain") && n.attribute("ObjectRef").is_some())));
    for e in chain(x, source) {
        let own = at(Some(e), "Component");
        if p.text(own, "Intrinsic") != Some("true") && p.text(own, "Bypass") != Some("true") {
            effects.push(format!("{} (on the source clip)", p.text(own, "DisplayName").unwrap_or("Effect")));
        }
    }
    if at(p.item, "SelectionComponents").is_some() {
        effects.push("Mask".into());
    }
    c.motion = motion;
    c.effects.extend(effects);
}

/// The components of a chain, in order.
fn chain<'a, 'i>(x: &Objects<'a, 'i>, chain: Option<Node<'a, 'i>>) -> Vec<Node<'a, 'i>> {
    at(chain, "ComponentChain/Components").into_iter().flat_map(|l| l.children()).filter_map(|r| x.follow(Some(r))).collect()
}

/// The value of a parameter that does not move: the second field of its start record. `CurrentValue`
/// is only what the panel last showed.
fn still_value<'a>(p: &Placed<'a, '_>, param: Node<'a, '_>) -> Option<&'a str> {
    p.text(Some(param), "StartKeyframe")?.split(',').nth(1)
}

/// A key is `time,value,mode,...`: mode 0 is a straight line to the next key, 4 holds, 5 eases.
fn anim<'a>(p: &Placed<'a, '_>, param: Node<'a, '_>, step: f64, time: &impl Fn(f64) -> Tick) -> Option<Anim> {
    let number = |s: &str| -> Option<[f64; 2]> {
        let v: Vec<f64> = s.split(':').map(|v| v.trim().parse().ok()).collect::<Option<_>>()?;
        match v[..] {
            [a] if a.is_finite() => Some([a, a]),
            [a, b] if a.is_finite() && b.is_finite() => Some([a, b]),
            _ => None,
        }
    };
    let raw: Vec<(f64, [f64; 2], &str)> = p.text(Some(param), "Keyframes").unwrap_or("").split(';').filter_map(|k| {
        let mut f = k.split(',');
        Some((f.next()?.trim().parse().ok()?, number(f.next()?)?, f.next().unwrap_or("0")))
    }).collect();
    let mut keys = Vec::new();
    for (i, k) in raw.iter().enumerate() {
        keys.push((time(k.0), k.1));
        // A held value stays until just before the next key.
        if let Some(next) = raw.get(i + 1).filter(|n| k.2 == "4" && n.1 != k.1) {
            keys.push((time(next.0 - step), k.1));
        }
    }
    keys.sort_by_key(|k| k.0);
    let eased = raw.len() > 1 && raw.iter().any(|k| k.2 == "5");
    let value = still_value(p, param).and_then(number).or(raw.first().map(|k| k.1))?;
    // One key is a value that does not move.
    if let [k] = &raw[..] {
        return Some(Anim { value: k.1, keys: vec![], eased: false });
    }
    Some(Anim { value, keys, eased })
}

/// Width and height animated apart, as one value.
fn both(w: &Anim, h: &Anim) -> Anim {
    let mut times: Vec<Tick> = w.keys.iter().chain(&h.keys).map(|k| k.0).collect();
    times.sort();
    times.dedup();
    let v = |a: &Anim, t: Tick| match a.keys.iter().position(|k| k.0 > t) {
        None => a.keys.last().map_or(a.value[0], |k| k.1[0]),
        Some(0) => a.keys[0].1[0],
        Some(i) => {
            let (from, to) = (a.keys[i - 1], a.keys[i]);
            from.1[0] + (to.1[0] - from.1[0]) * (t - from.0).0 as f64 / (to.0 - from.0).0 as f64
        }
    };
    Anim { value: [w.value[0], h.value[0]], keys: times.into_iter().map(|t| (t, [v(w, t), v(h, t)])).collect(), eased: w.eased || h.eased }
}
