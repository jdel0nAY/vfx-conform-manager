//! Is the edit that came back the same edit? Two cut lists side by side: what plays when, from which
//! source frame, how fast, and where the picture sits. How it was built does not matter: a dissolve
//! on one track and a fade over two layers are the same, and so are "fit to the frame" and its
//! scale, or a nest and the clips in it.
use crate::ae::comp_frame;
use crate::model::*;
use crate::write::{file_label, fit_of, size_of, source_frames, source_tc, start_of};
use craft_timeline::FrameRate;

/// One clip that plays, in plain numbers.
struct Row<'a> {
    c: &'a Clip,
    track: usize,
    /// The file, the nest or the colour.
    what: String,
    /// First and last source frame.
    source: (i64, i64),
    /// A still or a colour: every frame is the same.
    endless: bool,
}

fn rows<'a>(edit: &'a Edit, s: &'a Sequence) -> Vec<Row<'a>> {
    let mut out: Vec<Row> = Vec::new();
    for (track, t) in s.tracks.iter().enumerate().filter(|(_, t)| t.enabled) {
        for c in t.clips.iter().filter(|c| c.enabled) {
            let m = &edit.media[c.media];
            let what = match m.kind {
                // Titles and adjustment layers have no source to compare, and no format carries them.
                MediaKind::Generator(_) => continue,
                MediaKind::Black => "black".into(),
                MediaKind::Color(c) => format!("color {:.2} {:.2} {:.2}", c[0], c[1], c[2]),
                MediaKind::Nested(n) => edit.sequences.get(n).map_or_else(|| m.name.clone(), |s| s.name.clone()),
                MediaKind::File => file_label(edit, c),
            };
            let endless = m.still || matches!(m.kind, MediaKind::Black | MediaKind::Color(_));
            out.push(Row { c, track, what, source: source_frames(edit, s, c), endless });
        }
    }
    out.sort_by_key(|r| (r.c.rec_in, r.track));
    out
}

/// Every difference between sequence `a` and what became of it, in words. Empty: the same cut list.
pub fn compare(a: (&Edit, usize), b: (&Edit, usize)) -> Vec<String> {
    let (s, t) = (&a.0.sequences[a.1], &b.0.sequences[b.1]);
    let mut out = Vec::new();
    if s.rate != t.rate {
        return vec![format!("runs at {}, was {}", crate::preflight::fps(t.rate), crate::preflight::fps(s.rate))];
    }
    if (s.width, s.height) != (t.width, t.height) {
        out.push(format!("the picture is {}x{}, was {}x{}", t.width, t.height, s.width, s.height));
    }
    if s.start_tc != t.start_tc {
        out.push(format!("starts at {}, was {}", t.tc(0), s.tc(0)));
    }
    // A nest on one side only: the other has it opened into its clips.
    let nests = |e: &Edit, s: &Sequence| {
        let mut n: Vec<(i64, String)> = rows(e, s).iter().filter(|r| matches!(e.media[r.c.media].kind, MediaKind::Nested(_))).map(|r| (r.c.rec_in, r.what.to_lowercase())).collect();
        n.sort();
        n
    };
    let (open_s, open_t);
    let (s, t) = if nests(a.0, s) == nests(b.0, t) {
        (s, t)
    } else {
        (open_s, open_t) = (crate::prep::opened(a.0, a.1), crate::prep::opened(b.0, b.1));
        (&open_s, &open_t)
    };
    let (mine, mut theirs) = (rows(a.0, s), rows(b.0, t).into_iter().map(Some).collect::<Vec<_>>());
    let mut pairs = Vec::new();
    for r in &mine {
        // The clip of the same file that overlaps this one the most.
        let shared = |o: &Row| r.c.rec_out.min(o.c.rec_out) - r.c.rec_in.max(o.c.rec_in);
        let best = theirs.iter().enumerate().filter_map(|(i, o)| Some((i, o.as_ref()?))).filter(|(_, o)| o.what.eq_ignore_ascii_case(&r.what) && shared(o) > 0).max_by_key(|(i, o)| (shared(o), -(o.track as i64 - r.track as i64).abs(), -(*i as i64)));
        let at = format!("{} {}", s.tc(r.c.cut), r.what);
        let Some(i) = best.map(|b| b.0) else {
            out.push(format!("{at}: missing"));
            continue;
        };
        let o = theirs[i].take().expect("only free clips are offered");
        differences((a.0, s, r), (b.0, t, &o)).into_iter().for_each(|d| out.push(format!("{at}: {d}")));
        pairs.push((r, o));
    }
    for o in theirs.into_iter().flatten() {
        out.push(format!("{} {}: was not there", t.tc(o.c.cut), o.what));
    }
    // What covers what.
    for (i, (r, o)) in pairs.iter().enumerate() {
        for (q, p) in &pairs[i + 1..] {
            let over = |x: &Row, y: &Row| x.c.rec_in < y.c.rec_out && y.c.rec_in < x.c.rec_out;
            if over(r, q) && over(o, p) && r.track != q.track && o.track != p.track && (r.track < q.track) != (o.track < p.track) {
                out.push(format!("{} {} and {} have changed places, front to back", s.tc(q.c.rec_in), r.what, q.what));
            }
        }
    }
    out
}

fn differences((e, s, r): (&Edit, &Sequence, &Row), (f_, t, o): (&Edit, &Sequence, &Row)) -> Vec<String> {
    let mut out = Vec::new();
    let (c, d) = (r.c, o.c);
    let range = |s: &Sequence, c: &Clip| format!("{} to {}", s.tc(c.rec_in), s.tc(c.rec_out));
    if (c.rec_in, c.rec_out) != (d.rec_in, d.rec_out) {
        out.push(format!("plays {}, was {}", range(t, d), range(s, c)));
    } else if !r.endless && !o.endless {
        // Formats round odd rates: 29.845 becomes 30, and then the same moment has another frame number.
        let per = |e: &Edit, s: &Sequence, c: &Clip| crate::write::rate_of(&e.media[c.media], s).as_f64();
        let k = per(e, s, c) / per(f_, t, d);
        // A cut list does not know where a file starts, only the timecode it uses.
        let start = |e: &Edit, c: &Clip| start_of(&e.media[c.media]).map(|x| x.0);
        if let (Some(a), Some(b)) = (start(e, c), start(f_, d))
            && a != b
        {
            let tc = |e: &Edit, s: &Sequence, c: &Clip| [c.rec_in, c.rec_out - 1].map(|f| timecode(source_tc(e, s, c, f), s.rate, s.drop));
            let (was, is) = (tc(e, s, c), tc(f_, t, d));
            if was != is {
                out.push(format!("shows source {} to {}, was {} to {}", is[0], is[1], was[0], was[1]));
            }
            return finish(out, (e, s, r), (f_, t, o));
        }
        let there = if (k - 1.0).abs() < 1e-6 { o.source } else { ((o.source.0 as f64 * k).round() as i64, (o.source.1 as f64 * k).round() as i64) };
        if r.source != there {
            out.push(format!("shows source frames {} to {}, was {} to {}", there.0, there.1, r.source.0, r.source.1));
        }
    }
    finish(out, (e, s, r), (f_, t, o))
}

/// Speed, blending mode and where the picture sits.
fn finish(mut out: Vec<String>, (e, s, r): (&Edit, &Sequence, &Row), (f_, t, o): (&Edit, &Sequence, &Row)) -> Vec<String> {
    let (c, d) = (r.c, o.c);
    let endless = r.endless || o.endless;
    let speed = |c: &Clip| if c.hold { 0.0 } else if c.reverse { -c.speed } else { c.speed } * 100.0;
    // A clip of one frame has no speed.
    if !endless && c.len() > 1 && (speed(c) - speed(d)).abs() > 0.05 {
        out.push(format!("plays at {:.2}%, was {:.2}%", speed(d), speed(c)));
    }
    if c.motion.blend != d.motion.blend {
        let name = |b: &Option<String>| b.clone().unwrap_or("normal".into());
        out.push(format!("blending mode {}, was {}", name(&d.motion.blend), name(&c.motion.blend)));
    }
    let (from, to) = (c.rec_in.max(d.rec_in), c.rec_out.min(d.rec_out) - 1);
    let frames: Vec<i64> = [0, 1, 2, 3, 4].iter().map(|i| from + (to - from) * i / 4).collect();
    let checks: [(&str, usize, f64); 6] = [("position", 0, 1.0), ("position", 1, 1.0), ("scale", 2, 0.3), ("scale", 3, 0.3), ("rotation", 4, 0.1), ("opacity", 5, 2.0)];
    for (name, i, near) in checks {
        let off = frames.iter().map(|f| (*f, pose(e, s, c, *f)[i], pose(f_, t, d, *f)[i])).find(|(_, a, b)| (a - b).abs() > near);
        if let Some((f, a, b)) = off
            && !out.iter().any(|o| o.starts_with(name))
        {
            out.push(format!("{name} {b:.1} at {}, was {a:.1}", s.tc(f)));
        }
    }
    out
}

/// Centre of the picture, scale of width and height, rotation and opacity at a frame.
fn pose(edit: &Edit, s: &Sequence, c: &Clip, f: i64) -> [f64; 6] {
    let at = |a: &Option<Anim>, d: [f64; 2]| a.as_ref().map_or(d, |a| value(a, c, f, s.rate));
    let m = &edit.media[c.media];
    let fit = fit_of(edit, s, c);
    let scale = at(&c.motion.scale, [100.0; 2]).map(|v| v * fit);
    let turn = at(&c.motion.rotation, [0.0; 2])[0];
    let mut centre = at(&c.motion.position, [f64::from(s.width) / 2.0, f64::from(s.height) / 2.0]);
    if let (Some(a), Some((w, h))) = (&c.motion.anchor, size_of(edit, m).or(matches!(m.kind, MediaKind::Black | MediaKind::Color(_)).then_some((s.width, s.height)))) {
        let a = value(a, c, f, s.rate);
        let (x, y) = ((f64::from(w) / 2.0 - a[0]) * scale[0] / 100.0, (f64::from(h) / 2.0 - a[1]) * scale[1] / 100.0);
        let (sin, cos) = turn.to_radians().sin_cos();
        centre = [centre[0] + x * cos - y * sin, centre[1] + x * sin + y * cos];
    }
    let mut opacity = at(&c.motion.opacity, [100.0; 2])[0];
    if c.fade_in > 0 && f < c.rec_in + c.fade_in {
        opacity *= (f - c.rec_in) as f64 / c.fade_in as f64;
    }
    if c.fade_out > 0 && f >= c.rec_out - c.fade_out {
        opacity *= (c.rec_out - f) as f64 / c.fade_out as f64;
    }
    [centre[0], centre[1], scale[0], scale[1], turn, opacity]
}

/// An animated value at sequence frame `f`: straight lines between keys, held outside them.
pub(crate) fn value(a: &Anim, c: &Clip, f: i64, rate: FrameRate) -> [f64; 2] {
    let mut keys: Vec<(f64, [f64; 2])> = a.keys.iter().map(|(t, v)| (comp_frame(c, *t, rate), *v)).collect();
    keys.sort_by(|a, b| a.0.total_cmp(&b.0));
    let f = f as f64;
    match keys.iter().position(|k| k.0 > f) {
        None => keys.last().map_or(a.value, |k| k.1),
        Some(0) => keys[0].1,
        Some(i) => {
            let ((t0, v0), (t1, v1)) = (keys[i - 1], keys[i]);
            let u = (f - t0) / (t1 - t0);
            [v0[0] + (v1[0] - v0[0]) * u, v0[1] + (v1[1] - v0[1]) * u]
        }
    }
}
