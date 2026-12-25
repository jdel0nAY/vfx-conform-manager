//! What a conform package contains besides pictures: EDLs, a Final Cut XML, a shot list.
use crate::Result;
use crate::model::*;
use craft_timeline::edl::{self, OutEvent, OutHeader, OutLine};
use craft_timeline::fx::Standard;
use craft_timeline::interchange as ix;
use craft_timeline::{FrameRate, Report, Tick};

pub(crate) fn start_of(m: &Media) -> Option<(i64, FrameRate)> {
    m.link.as_ref().and_then(|l| Some((l.probe.start_tc?, l.probe.rate?))).or(m.start_tc.zip(m.rate))
}

/// Source timecode at a sequence frame, in frames at the sequence rate; from zero when the file has none.
pub fn source_tc(edit: &Edit, s: &Sequence, c: &Clip, frame: i64) -> i64 {
    let m = &edit.media[c.media];
    let t = c.source_at(frame, s.rate).unwrap_or(Tick::ZERO);
    let (start, rate) = start_of(m).unwrap_or((0, m.rate.unwrap_or(s.rate)));
    let (n, base) = (nominal(rate), nominal(s.rate));
    let f = start + rate.frame_at(t);
    if n == base { f } else { f * base / n }
}

/// First and last source frame of the file that a clip uses, counted from 0.
pub fn source_frames(edit: &Edit, s: &Sequence, c: &Clip) -> (i64, i64) {
    let m = &edit.media[c.media];
    let rate = m.link.as_ref().and_then(|l| l.probe.rate).or(m.rate).unwrap_or(s.rate);
    let at = |f| rate.frame_at(c.source_at(f, s.rate).unwrap_or(Tick::ZERO));
    let (a, b) = (at(c.rec_in), at(c.rec_out - 1));
    (a.min(b), a.max(b))
}

pub fn file_label(edit: &Edit, c: &Clip) -> String {
    let m = &edit.media[c.media];
    m.link.as_ref().map(|l| l.path.as_str()).or(m.path.as_deref()).map(file_name).filter(|n| !n.is_empty()).unwrap_or(&m.name).to_string()
}

/// One CMX 3600 list for one track. Reel names use up to 32 characters.
pub fn edl(edit: &Edit, s: &Sequence, track: usize, title: &str) -> String {
    let clips = &s.tracks[track].clips;
    let mut events = Vec::new();
    for (i, c) in clips.iter().enumerate() {
        let next_fade = clips.get(i + 1).filter(|n| n.fade_in > 0 && n.rec_in < c.rec_out).map_or(0, |n| n.fade_in);
        let end = c.rec_out - next_fade - c.fade_out;
        let label = file_label(edit, c);
        let reel = edl::sanitize_reel(c.reel.as_deref().unwrap_or(stem(&label)), 32);
        let src_in = source_tc(edit, s, c, if c.reverse { end - 1 } else { c.rec_in });
        let used = if c.hold { 1 } else { ((end - c.rec_in) as f64 * c.speed).round() as i64 };
        let line = |reel: &str, trans: &str, dur, src, rec: (i64, i64)| OutLine { reel: reel.into(), chan: "V".into(), trans: trans.into(), dur, src, rec: (rec.0 + s.start_tc, rec.1 + s.start_tc) };
        let mut e = OutEvent::default();
        if c.fade_in > 0 {
            let previous = i.checked_sub(1).map(|p| &clips[p]).filter(|p| p.rec_out > c.rec_in);
            let from = match previous {
                Some(p) => {
                    let l = file_label(edit, p);
                    e.comments.push(format!("FROM CLIP NAME: {l}"));
                    let tc = source_tc(edit, s, p, c.rec_in);
                    line(&edl::sanitize_reel(p.reel.as_deref().unwrap_or(stem(&l)), 32), "C", None, (tc, tc), (c.rec_in, c.rec_in))
                }
                None => line("BL", "C", None, (0, 0), (c.rec_in, c.rec_in)),
            };
            e.lines.push(from);
            e.lines.push(line(&reel, "D", Some(c.fade_in), (src_in, src_in + used), (c.rec_in, end)));
            e.comments.push(format!("TO CLIP NAME: {label}"));
        } else {
            e.lines.push(line(&reel, "C", None, (src_in, src_in + used), (c.rec_in, end)));
            e.comments.push(format!("FROM CLIP NAME: {label}"));
        }
        if c.is_retimed() {
            let speed = if c.hold { 0.0 } else { c.speed * s.rate.as_f64() * if c.reverse { -1.0 } else { 1.0 } };
            e.m2 = Some((reel, speed, src_in));
        }
        if let Some(p) = edit.media[c.media].link.as_ref().map(|l| &l.path).or(edit.media[c.media].path.as_ref()) {
            e.comments.push(format!("SOURCE FILE: {p}"));
        }
        if let Some(shot) = &c.shot {
            e.locators.push((s.start_tc + c.cut, "GREEN".into(), shot.clone()));
        }
        events.push(e);
        if c.fade_out > 0 {
            let tc = source_tc(edit, s, c, end);
            let from = line(&edl::sanitize_reel(c.reel.as_deref().unwrap_or(stem(&label)), 32), "C", None, (tc, tc), (end, end));
            let to = line("BL", "D", Some(c.fade_out), (0, c.fade_out), (end, c.rec_out));
            events.push(OutEvent { lines: vec![from, to], comments: vec![format!("FROM CLIP NAME: {label}")], ..Default::default() });
        }
    }
    edl::write(&OutHeader { title: title.into(), rate: s.rate, drop_frame: s.drop, reel_len: 32 }, &events)
}

/// A Final Cut Pro 7 XML, the timeline format Premiere and Resolve both import.
pub fn xml(edit: &Edit, s: &Sequence, title: &str) -> Result<(String, Vec<String>)> {
    let mut p = ix::Project::new(title);
    let mut items = vec![None; edit.media.len()];
    let mut seq = ix::Sequence::new(ix::SequenceSettings { width: s.width, height: s.height, frame_rate: s.rate, drop_frame: s.drop, ..Default::default() });
    seq.start_timecode = s.start_tc;
    let catalog = Standard;
    let at = |f: i64| s.rate.tick_of(f);
    for (ti, t) in s.tracks.iter().enumerate() {
        let mut track = ix::Track::new(ix::TrackId(p.alloc_id()), ix::TrackKind::Video, format!("V{}", ti + 1));
        let mut ids = Vec::new();
        for (i, c) in t.clips.iter().enumerate() {
            let item = *items[c.media].get_or_insert_with(|| {
                let kind = ix::ItemKind::Media(Box::new(media_clip(edit, c.media, s)));
                p.add_item(&edit.media[c.media].name, ix::Label::Iris, kind, None)
            });
            let mut c = c.clone();
            // Back to the editor's view: clips meet at the cut and the dissolve lies over it.
            let next_fade = t.clips.get(i + 1).filter(|n| n.fade_in > 0 && n.rec_in < c.rec_out).map(|n| n.cut);
            if c.fade_in > 0 {
                c.extend_head(c.rec_in - c.cut, s.rate);
            }
            if let Some(cut) = next_fade {
                c.extend_tail(cut - c.rec_out, s.rate);
            }
            let id = ix::ClipId(p.alloc_id());
            let mut effects = ix::Catalog::intrinsic(&catalog, ix::TrackKind::Video);
            for e in &mut effects {
                for (name, a, two) in [("position", &c.motion.position, true), ("anchor", &c.motion.anchor, true), ("scale", &c.motion.scale, false), ("rotation", &c.motion.rotation, false), ("opacity", &c.motion.opacity, false)] {
                    if let (Some(a), Some(param)) = (a, e.params.get_mut(name)) {
                        let value = |v: [f64; 2]| if two { ix::ParamValue::Vec2(ix::Vec2::new(v[0], v[1])) } else { ix::ParamValue::Float(v[0]) };
                        param.value = value(a.value);
                        param.keyframes = a.keys.iter().map(|(t, v)| ix::Keyframe::new(*t, value(*v))).collect();
                    }
                }
            }
            let source_in = c.src_in.unwrap_or(Tick::ZERO);
            track.items.push(ix::TrackItem {
                id,
                item,
                name: c.shot.as_ref().map(|n| format!("{n} {}", c.name)).unwrap_or_else(|| c.name.clone()),
                label: ix::Label::Iris,
                start: at(c.rec_in),
                duration: at(c.rec_out) - at(c.rec_in),
                source_in,
                speed: if c.hold { 1.0 } else { c.speed },
                reverse: c.reverse,
                enabled: true,
                link: None,
                group: None,
                effects,
                markers: Vec::new(),
                gain_db: 0.0,
                frame_hold: c.hold.then_some(source_in),
                scale_to_frame: c.fit,
                source_channels: Vec::new(),
                ext: None,
            });
            ids.push(id);
        }
        for (i, c) in t.clips.iter().enumerate() {
            let mut add = |start: i64, len: i64, from: Option<ix::ClipId>, to: Option<ix::ClipId>, align| {
                if let Some(d) = ix::Catalog::effect(&catalog, "cross_dissolve") {
                    track.transitions.push(ix::Transition { id: ix::TransitionId(p.alloc_id()), effect: d.instance(), start: at(start), duration: at(start + len) - at(start), from, to, align, reverse: false, ext: None });
                }
            };
            if c.fade_in > 0 {
                let from = i.checked_sub(1).filter(|p| t.clips[*p].rec_out > c.rec_in).map(|p| ids[p]);
                let align = if c.cut == c.rec_in { ix::TransitionAlign::StartAtCut } else if c.cut == c.rec_in + c.fade_in { ix::TransitionAlign::EndAtCut } else { ix::TransitionAlign::CenterAtCut };
                add(c.rec_in, c.fade_in, from, Some(ids[i]), align);
            }
            if c.fade_out > 0 {
                add(c.rec_out - c.fade_out, c.fade_out, Some(ids[i]), None, ix::TransitionAlign::EndAtCut);
            }
        }
        seq.video_tracks.push(track);
    }
    let id = p.add_item(title, ix::Label::Forest, ix::ItemKind::Sequence(Box::new(seq)), None);
    let mut report = Report::default();
    let opts = ix::ExportOptions { relative_to: None, name: Some(title), catalog: &catalog, namespace: "vcm", xmeml_version: 4, fcpxml_version: Default::default() };
    let text = craft_timeline::fcp7::export(&p, id, &opts, &mut report).map_err(|e| e.to_string())?;
    let mut lost: Vec<String> = report.entries.into_iter().map(|e| e.message).collect();
    for (_, c) in s.clips().filter(|(_, c)| !edit.media[c.media].is_file()) {
        lost.push(format!("{} at {} is a nest or a colour, not a file; it is an offline clip in the XML and EDL", c.name, s.tc(c.rec_in)));
    }
    Ok((text, lost))
}

fn media_clip(edit: &Edit, media: usize, s: &Sequence) -> ix::MediaClip {
    let m = &edit.media[media];
    let probe = m.link.as_ref().map(|l| &l.probe);
    let rate = probe.and_then(|p| p.rate).or(m.rate).unwrap_or(s.rate);
    let (width, height) = probe.map(|p| (p.width, p.height)).filter(|x| x.0 > 0).or(m.size).unwrap_or((s.width, s.height));
    let used = edit.sequences.iter().flat_map(|q| q.clips().map(move |(_, c)| (q.rate, c))).filter(|(_, c)| c.media == media).map(|(r, c)| c.src_in.unwrap_or(Tick::ZERO) + c.span(r)).max().unwrap_or(Tick::ZERO);
    let duration = probe.and_then(|p| p.frames).map(|f| rate.tick_of(f)).or(m.duration).unwrap_or(Tick::ZERO).max(used);
    let path = m.link.as_ref().map(|l| l.path.clone()).or(m.path.clone()).unwrap_or_else(|| m.name.clone());
    ix::MediaClip {
        media: ix::MediaRef::File { path },
        info: ix::MediaInfo {
            name: file_label_of(m),
            kind: if m.still { ix::MediaKind::Still } else { ix::MediaKind::Movie },
            duration,
            video: Some(ix::VideoStreamInfo { width, height, frame_rate: rate, par: (1, 1) }),
            audio_streams: Vec::new(),
            start_timecode: start_of(m).map(|x| x.0),
        },
        interpret_frame_rate: None,
        markers: Vec::new(),
        offline: m.link.is_none(),
    }
}

fn file_label_of(m: &Media) -> String {
    m.link.as_ref().map(|l| l.path.as_str()).or(m.path.as_deref()).map(file_name).filter(|n| !n.is_empty()).unwrap_or(&m.name).to_string()
}

/// One row a shot, for a spreadsheet.
pub fn shot_list(edit: &Edit, s: &Sequence, handles: i64) -> String {
    let mut out = String::from("shot,track,file,record in,record out,frames,source in,source out,speed %,handles head,handles tail,handles ok,notes\n");
    let mut rows: Vec<(usize, &Clip)> = s.clips().collect();
    rows.sort_by_key(|(t, c)| (c.cut, *t));
    for (t, c) in rows {
        let (first, last) = source_frames(edit, s, c);
        let m = &edit.media[c.media];
        let total = m.link.as_ref().and_then(|l| l.probe.frames).or_else(|| Some(m.rate?.frame_at(m.duration?)));
        let (head, tail) = (first, total.map(|n| n - 1 - last));
        let (head, tail) = if c.reverse { (tail, Some(head)) } else { (Some(head), tail) };
        let known = m.link.is_some() && !m.still;
        let ok = if m.still { "still" } else if !known { "offline" } else if head.is_some_and(|h| h >= handles) && tail.is_some_and(|t| t >= handles) { "yes" } else { "NO" };
        let tc = |f| timecode(source_tc(edit, s, c, f), s.rate, s.drop);
        let mut notes: Vec<String> = c.effects.iter().map(|e| format!("effect: {e}")).collect();
        for (on, text) in [(c.ramp, "speed ramp"), (c.hold && !m.still, "freeze frame"), (c.reverse, "reverse"), (c.motion.all().next().is_some(), "repositioned"), (c.motion.blend, "blending mode")] {
            if on {
                notes.push(text.into());
            }
        }
        if let Some(tr) = &c.transition {
            notes.push(format!("{tr} in, {} frames", c.fade_in));
        }
        let number = |v: Option<i64>| if known { v.map(|n| n.to_string()).unwrap_or_default() } else { String::new() };
        let row = [
            c.shot.clone().unwrap_or_default(),
            format!("V{}", t + 1),
            file_label(edit, c),
            s.tc(c.rec_in),
            s.tc(c.rec_out),
            c.len().to_string(),
            tc(c.rec_in),
            tc(c.rec_out - 1),
            if c.hold { "0".into() } else { format!("{}{:.2}", if c.reverse { "-" } else { "" }, c.speed * 100.0) },
            number(head),
            number(tail),
            ok.into(),
            notes.join("; "),
        ];
        out.push_str(&row.map(|v| csv(&v)).join(","));
        out.push('\n');
    }
    out
}

fn csv(v: &str) -> String {
    // A leading = + or @ would run as a formula in a spreadsheet.
    let v = if v.starts_with(['=', '+', '@']) { format!("'{v}") } else { v.to_string() };
    if v.contains([',', '"', '\n']) { format!("\"{}\"", v.replace('"', "\"\"")) } else { v }
}
