//! Turn any edit into the clean one a conform wants: nests opened, hidden and switched-off clips gone,
//! as few layers as the picture really needs, every shot named. Nothing disappears without a line in
//! the report.
use crate::model::*;
use craft_timeline::Tick;

#[derive(Clone, Debug)]
pub struct PrepOptions {
    /// Shot names are `<prefix>_0010`, `<prefix>_0020`, ...
    pub prefix: String,
    /// Handles asked for in the shot list, in frames.
    pub handles: i64,
    /// Shot numbers go up by this much: 10, 20, 30 ...
    pub step: i64,
    /// Digits in a shot number: `SH_0010` is 4.
    pub pad: usize,
}

impl Default for PrepOptions {
    fn default() -> Self {
        PrepOptions { prefix: "SH".into(), handles: 8, step: 10, pad: 4 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub frame: i64,
    pub clip: String,
    pub what: String,
}

/// A clean copy of sequence `seq` as the only sequence of a new edit (nests that must stay come along).
pub fn prepare(edit: &Edit, seq: usize, opts: &PrepOptions) -> (Edit, Vec<Change>) {
    let mut out = edit.clone();
    let mut changes = Vec::new();
    let s = &edit.sequences[seq];
    let mut layers: Vec<Vec<Clip>> = open_nests(edit, seq, &mut changes, 0);
    for layer in &mut layers {
        layer.retain(|c| {
            let why = match &edit.media[c.media].kind {
                _ if !c.enabled => "switched off in the edit; left out",
                MediaKind::Generator(_) => "title or generator; left out, it is in the reference movie",
                MediaKind::Black => "black; left out, the gap shows the same",
                _ => return true,
            };
            changes.push(Change { frame: c.rec_in, clip: c.name.clone(), what: why.into() });
            false
        });
    }
    let layers = drop_hidden(edit, s, layers, &mut changes);
    let mut tracks = compact(layers);
    name_shots(&mut tracks, opts);
    let clean = Sequence { tracks: tracks.into_iter().map(|clips| Track { enabled: true, clips }).collect(), ..s.clone() };
    out.sequences[seq] = clean;
    out.sequences.swap(0, seq);
    // Swapping moved two sequences; the nests that stayed must still point at the right one.
    for m in &mut out.media {
        if let MediaKind::Nested(n) = &mut m.kind {
            *n = if *n == 0 { seq } else if *n == seq { 0 } else { *n };
        }
    }
    let clean = &out.sequences[0];
    let offline_above = clean.tracks.iter().skip(1).flat_map(|t| &t.clips).filter(|c| out.media[c.media].is_file() && out.media[c.media].link.is_none()).count();
    if offline_above > 0 {
        changes.push(Change { frame: 0, clip: String::new(), what: format!("{offline_above} upper-layer clip(s) are offline, so what they hide is not known; the layers are kept. Link the footage for a flatter result") });
    }
    changes.sort_by_key(|c| c.frame);
    (out, changes)
}

/// Sequence `seq` with its plain nests opened into their clips, which is how Resolve imports one.
pub(crate) fn opened(edit: &Edit, seq: usize) -> Sequence {
    let tracks = open_nests(edit, seq, &mut Vec::new(), 0).into_iter().map(|clips| Track { enabled: true, clips }).collect();
    Sequence { tracks, ..edit.sequences[seq].clone() }
}

fn open_nests(edit: &Edit, seq: usize, changes: &mut Vec<Change>, depth: usize) -> Vec<Vec<Clip>> {
    let s = &edit.sequences[seq];
    let mut out = Vec::new();
    for t in &s.tracks {
        let mut here: Vec<Vec<Clip>> = vec![Vec::new()];
        for c in &t.clips {
            let mut c = c.clone();
            c.enabled &= t.enabled;
            let nest = match edit.media[c.media].kind {
                MediaKind::Nested(n) if c.enabled => n,
                _ => {
                    here[0].push(c);
                    continue;
                }
            };
            let inner = &edit.sequences[nest];
            let plain = !c.is_retimed() && c.effects.is_empty() && c.motion.all().next().is_none() && c.motion.blend.is_none() && c.fade_in == 0 && c.fade_out == 0;
            if depth > 16 || inner.rate != s.rate || !plain || (inner.width, inner.height) != (s.width, s.height) {
                changes.push(Change { frame: c.rec_in, clip: c.name.clone(), what: "nested sequence with its own speed, size or effects; kept as a nest, ask for it rendered or opened".into() });
                here[0].push(c);
                continue;
            }
            changes.push(Change { frame: c.rec_in, clip: c.name.clone(), what: "nested sequence; opened".into() });
            let from = s.rate.frame_at(s.rate.snap_nearest(c.src_in.unwrap_or(Tick::ZERO)));
            for (i, layer) in open_nests(edit, nest, changes, depth + 1).into_iter().enumerate() {
                if here.len() <= i {
                    here.push(Vec::new());
                }
                for ic in layer {
                    let (a, b) = (ic.rec_in.max(from), ic.rec_out.min(from + c.len()));
                    if a < b {
                        let mut piece = cut(&ic, a, b, s);
                        let shift = c.rec_in - from;
                        piece.rec_in += shift;
                        piece.rec_out += shift;
                        piece.cut += shift;
                        here[i].push(piece);
                    }
                }
            }
        }
        out.extend(here);
    }
    out
}

/// The part of a clip between two frames.
fn cut(c: &Clip, a: i64, b: i64, s: &Sequence) -> Clip {
    let mut p = c.clone();
    if b < c.rec_out {
        p.extend_tail(b - c.rec_out, s.rate);
        p.fade_out = 0;
    }
    if a > c.rec_in {
        p.extend_head(c.rec_in - a, s.rate);
        p.fade_in = (c.rec_in + c.fade_in - a).max(0);
        // Part of a dissolve is not a dissolve any more.
        if p.fade_in < c.fade_in {
            p.fade_in = 0;
            p.transition = None;
        }
        p.cut = p.cut.max(a);
    }
    p.cut = p.cut.clamp(p.rec_in, p.rec_out);
    p
}

/// Whether a clip hides everything below it.
fn covers_frame(edit: &Edit, s: &Sequence, c: &Clip) -> bool {
    let m = &edit.media[c.media];
    if matches!(m.kind, MediaKind::Color(_)) {
        return c.effects.is_empty() && c.motion.blend.is_none() && c.motion.all().next().is_none();
    }
    // Only a file that was looked at is known to be solid; a nest or an offline clip may not be.
    let Some(p) = m.link.as_ref().map(|l| &l.probe).filter(|p| m.is_file() && !p.alpha && p.width > 0 && p.height > 0) else { return false };
    let same_shape = (p.width as f64 / p.height as f64 - s.width as f64 / s.height as f64).abs() < 0.01;
    let fills = if c.fit { same_shape } else { p.width >= s.width && p.height >= s.height };
    let grown = c.motion.scale.as_ref().is_none_or(|a| a.keys.is_empty() && a.value[0] >= 100.0 && a.value[1] >= 100.0);
    // An effect may be a key or a mask.
    fills && grown && c.effects.is_empty() && c.motion.blend.is_none() && c.motion.opacity.is_none() && c.motion.position.is_none() && c.motion.rotation.is_none()
}

fn drop_hidden(edit: &Edit, s: &Sequence, layers: Vec<Vec<Clip>>, changes: &mut Vec<Change>) -> Vec<Vec<Clip>> {
    let mut covered: Vec<(i64, i64)> = Vec::new();
    let mut out = Vec::new();
    for layer in layers.into_iter().rev() {
        let mut kept = Vec::new();
        let mut covers = Vec::new();
        for c in layer {
            let mut parts = vec![(c.rec_in, c.rec_out)];
            for (a, b) in &covered {
                parts = parts.iter().flat_map(|(x, y)| [(*x, (*y).min(*a)), ((*x).max(*b), *y)]).filter(|(x, y)| x < y).collect();
            }
            if parts.is_empty() {
                changes.push(Change { frame: c.rec_in, clip: c.name.clone(), what: "completely hidden by a layer above; left out".into() });
            } else if parts != [(c.rec_in, c.rec_out)] {
                changes.push(Change { frame: c.rec_in, clip: c.name.clone(), what: "partly hidden by a layer above; only the visible part is kept".into() });
            }
            if covers_frame(edit, s, &c) {
                covers.push((c.rec_in + c.fade_in, c.rec_out - c.fade_out));
            }
            kept.extend(parts.into_iter().map(|(a, b)| cut(&c, a, b, s)));
        }
        covered.extend(covers.into_iter().filter(|(a, b)| a < b));
        out.push(kept);
    }
    out.reverse();
    out
}

/// Move every clip to the lowest track where it still sits above what it covers.
fn compact(layers: Vec<Vec<Clip>>) -> Vec<Vec<Clip>> {
    let mut tracks: Vec<Vec<Clip>> = Vec::new();
    for layer in layers {
        for c in layer {
            let dissolves_over = |p: &Clip| c.fade_in > 0 && p.rec_in < c.rec_in && p.rec_out == c.rec_in + c.fade_in;
            let below = tracks
                .iter()
                .rposition(|t| t.iter().any(|p| p.rec_in < c.rec_out && c.rec_in < p.rec_out && !dissolves_over(p)))
                .map_or(0, |i| i + 1)
                // A dissolve stays on the track of the shot it comes from, or above it.
                .max(tracks.iter().rposition(|t| t.iter().any(dissolves_over)).unwrap_or(0));
            if below == tracks.len() {
                tracks.push(Vec::new());
            }
            tracks[below].push(c);
        }
    }
    tracks.iter_mut().for_each(|t| t.sort_by_key(|c| c.rec_in));
    tracks
}

fn name_shots(tracks: &mut [Vec<Clip>], opts: &PrepOptions) {
    let (prefix, step, pad) = (opts.prefix.as_str(), opts.step.max(1), opts.pad.max(1));
    // A shot is a clip with nothing under its middle; what sits above it is a layer of that shot.
    let mut order: Vec<(i64, usize, usize)> = tracks.iter().enumerate().flat_map(|(t, v)| v.iter().enumerate().map(move |(i, c)| (c.cut, t, i))).collect();
    order.sort();
    let middle = |c: &Clip| (c.cut + c.rec_out) / 2;
    let base = |t: usize, i: usize| {
        let m = middle(&tracks[t][i]);
        (0..t).find_map(|b| tracks[b].iter().position(|c| c.cut <= m && m < c.rec_out).map(|j| (b, j)))
    };
    let bases: Vec<_> = order.iter().map(|&(_, t, i)| base(t, i)).collect();
    let mut names = std::collections::HashMap::new();
    let mut n = 0;
    for (&(_, t, i), b) in order.iter().zip(&bases) {
        if b.is_none() {
            n += step;
            names.insert((t, i), format!("{prefix}_{n:0pad$}"));
        }
    }
    let mut layers = std::collections::HashMap::new();
    for (&(_, t, i), b) in order.iter().zip(&bases) {
        if let Some(b) = b {
            // The clip below may itself be a layer; its name leads back to the shot.
            let shot = names.get(b).cloned().unwrap_or_else(|| format!("{prefix}_{:0pad$}", 0));
            let shot = shot.split("_L").next().unwrap_or(&shot).to_string();
            let k = layers.entry(shot.clone()).or_insert(1);
            *k += 1;
            names.insert((t, i), format!("{shot}_L{k:02}"));
        }
    }
    for ((t, i), name) in names {
        tracks[t][i].shot = Some(name);
    }
}
