//! Compare the reference movie with the edit. It only reports; it never changes the edit.
use crate::Result;
use crate::media::Frames;
use crate::model::*;
use craft_timeline::FrameRate;

const W: usize = 64;
const H: usize = 36;

/// Pixels to cut off the movie before looking at it (bars that hold burn-ins).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bars {
    pub top: u32,
    pub bottom: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum CutState {
    Ok,
    /// The movie cuts this many frames later (or earlier, negative).
    Off(i64),
    /// No picture change here: two similar shots, or a missing cut.
    NotSeen,
}

#[derive(Clone, Debug)]
pub struct CutCheck {
    pub frame: i64,
    pub shot: String,
    pub state: CutState,
}

#[derive(Clone, Debug, Default)]
pub struct RefReport {
    /// Movie frame that shows sequence frame 0.
    pub offset: i64,
    pub movie_frames: i64,
    pub cuts: Vec<CutCheck>,
    /// Jumps in the movie where a see-through layer, such as dust or a glow, starts or ends.
    pub layers: Vec<i64>,
    /// Cuts in the movie, in sequence frames, that the edit does not have.
    pub extra: Vec<i64>,
}

impl RefReport {
    pub fn count(&self, f: impl Fn(&CutState) -> bool) -> usize {
        self.cuts.iter().filter(|c| f(&c.state)).count()
    }
}

/// Small grey pictures of the whole movie.
pub fn thumbnails(path: &str, rate: FrameRate, bars: Bars, total: i64, tick: crate::job::Progress) -> Result<Vec<Vec<u8>>> {
    let crop = if bars == Bars::default() { String::new() } else { format!("crop=iw:ih-{}:0:{},", bars.top + bars.bottom, bars.top) };
    let mut r = Frames::open(path, false, rate, 0, &format!("{crop}scale={W}:{H}:flags=area,format=gray"), "gray", W * H)?;
    let mut out = Vec::new();
    let mut buf = Vec::new();
    while r.next(&mut buf) {
        out.push(buf.clone());
        if out.len() % 24 == 0 && !tick(out.len() as i64, total) {
            return Err(crate::job::STOPPED.into());
        }
    }
    if out.is_empty() { Err(format!("no picture could be read from {path}")) } else { Ok(out) }
}

fn difference(a: &[u8], b: &[u8]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x.abs_diff(*y) as u64).sum::<u64>() as f64 / a.len() as f64
}

/// Frames where the picture jumps: a change that stands well above the changes around it.
pub fn find_cuts(frames: &[Vec<u8>]) -> Vec<i64> {
    let d: Vec<f64> = std::iter::once(0.0).chain(frames.windows(2).map(|w| difference(&w[0], &w[1]))).collect();
    (1..d.len())
        .filter(|&i| {
            let around = (i.saturating_sub(4)..(i + 5).min(d.len())).filter(|&j| j != i).map(|j| d[j]).fold(0.0, f64::max);
            d[i] > 2.5 && d[i] > 2.0 * around
        })
        .map(|i| i as i64)
        .collect()
}

/// Whether the picture becomes another picture at `f`, even next to a flash or fast action that
/// hides the jump from [`find_cuts`].
fn changes_at(frames: &[Vec<u8>], f: i64) -> bool {
    let Some(i) = usize::try_from(f).ok().filter(|i| *i > 0 && *i < frames.len()) else { return false };
    difference(&frames[i - 1], &frames[i]) > 2.5 && likeness(&frames[i - 1], &frames[i]) < 0.75
}

/// Whether the shots below still show. An offline file is taken as solid, or no cut could be checked offline.
/// `alpha`: whether a file with transparency counts, for a CG render can fill the picture and have it.
fn see_through(edit: &Edit, c: &Clip, alpha: bool) -> bool {
    let m = &edit.media[c.media];
    let cuts_out = |e: &String| ["matte", "mask", "key", "extract", "choker"].iter().any(|w| e.to_lowercase().contains(w));
    matches!(m.kind, MediaKind::Generator(_)) || (alpha && m.link.as_ref().is_some_and(|l| l.probe.alpha)) || c.motion.blend.is_some() || c.motion.opacity.is_some() || c.effects.iter().any(cuts_out)
}

/// The hard cuts of a sequence: where the topmost solid picture changes shot.
pub fn edit_cuts(edit: &Edit, seq: &Sequence) -> Vec<(i64, String)> {
    cuts_with(edit, seq, true)
}

fn cuts_with(edit: &Edit, seq: &Sequence, alpha: bool) -> Vec<(i64, String)> {
    let top = |f: i64| seq.tracks.iter().enumerate().rev().filter(|(_, t)| t.enabled).find_map(|(ti, t)| t.clips.iter().position(|c| c.enabled && c.rec_in <= f && f < c.rec_out && !see_through(edit, c, alpha)).map(|ci| (ti, ci)));
    let mut points: Vec<i64> = seq.clips().flat_map(|(_, c)| [c.rec_in, c.rec_out]).filter(|f| *f > 0 && *f < seq.duration()).collect();
    points.sort();
    points.dedup();
    points
        .into_iter()
        .filter_map(|f| {
            let (a, b) = (top(f - 1), top(f));
            let clip = b.map(|(t, c)| &seq.tracks[t].clips[c]);
            let soft = clip.is_some_and(|c| c.rec_in == f && c.fade_in > 0) || a.is_some_and(|(t, c)| seq.tracks[t].clips[c].rec_out == f && seq.tracks[t].clips[c].fade_out > 0);
            (a != b && !soft).then(|| (f, clip.map(|c| c.shot.clone().unwrap_or_else(|| c.name.clone())).unwrap_or_else(|| "gap".into())))
        })
        .collect()
}

/// Line the movie up with the edit and compare every cut. `hint` is the offset the timecodes give.
pub fn compare(edit: &Edit, seq: &Sequence, frames: &[Vec<u8>], hint: Option<i64>) -> RefReport {
    let movie = find_cuts(frames);
    let mut cuts = edit_cuts(edit, seq);
    // A layer with transparency may fill the picture or not: its cuts count only where the movie shows them.
    let maybe: Vec<_> = cuts_with(edit, seq, false).into_iter().filter(|c| !cuts.iter().any(|s| s.0 == c.0)).collect();
    let unsure = |f: i64| maybe.iter().any(|c| c.0 == f);
    cuts.extend(maybe.iter().cloned());
    cuts.sort_by_key(|c| c.0);
    // An adjustment layer comes through switched off, but it did change the picture.
    let edge = |f: i64| seq.tracks.iter().flat_map(|t| t.clips.iter().map(move |c| (t.enabled && c.enabled, c))).any(|(on, c)| (on || matches!(edit.media[c.media].kind, MediaKind::Generator(_))) && (c.rec_in == f || c.rec_out == f));
    let mut present = vec![false; frames.len() + 1];
    movie.iter().for_each(|f| present[*f as usize] = true);
    let hits = |o: i64| cuts.iter().filter(|(f, _)| usize::try_from(f + o).ok().and_then(|i| present.get(i)).copied().unwrap_or(false)).count();
    let seen = |f: i64, o: i64| movie.binary_search(&(f + o)).is_ok() || changes_at(frames, f + o);
    let all = |o: i64| cuts.iter().filter(|(f, _)| seen(*f, o)).count();
    // The timecode (or the first frame) is believed unless another position is clearly better, so a
    // movie with few cuts or flashing pictures is not slid around.
    let hint = hint.unwrap_or(0);
    let (mut offset, mut best) = (hint, hits(hint));
    for m in &movie {
        for (f, _) in &cuts {
            let h = hits(m - f);
            if h > best {
                (best, offset) = (h, m - f);
            }
        }
    }
    if all(offset) < all(hint) + 2.max(cuts.len() / 5) {
        offset = hint;
    }
    // With a clear jump right beside the cut, what changes at `f` is the cut only if it stands out from
    // the rest: a flash can follow a cut, and fast action can follow a cut that is a frame off.
    let step = |i: i64| usize::try_from(i).ok().filter(|i| *i > 0 && *i < frames.len()).map_or(0.0, |i| difference(&frames[i - 1], &frames[i]));
    let action = |f: i64| {
        let beside = movie.iter().map(|m| m - offset).find(|m| *m != f && (m - f).abs() <= 2 && !edge(*m) && !cuts.iter().any(|c| c.0 == *m));
        beside.is_some_and(|m| (f - 4..f + 5).filter(|i| *i != f && *i != m).any(|i| step(f + offset) <= 2.0 * step(i + offset)))
    };
    let at = |f: i64| movie.binary_search(&(f + offset)).is_ok() || (changes_at(frames, f + offset) && !action(f));
    let exact: Vec<i64> = cuts.iter().map(|c| c.0).filter(|f| at(*f)).collect();
    let mut taken = exact.clone();
    let checks = cuts
        .iter()
        .map(|(f, shot)| {
            let state = if at(*f) {
                CutState::Ok
            } else {
                let near = movie.iter().map(|m| m - offset).filter(|m| (m - f).abs() <= if unsure(*f) { 2 } else { 12 } && !taken.contains(m) && !edge(*m)).min_by_key(|m| (m - f).abs());
                match near {
                    Some(m) => {
                        taken.push(m);
                        CutState::Off(m - f)
                    }
                    None => CutState::NotSeen,
                }
            };
            CutCheck { frame: *f, shot: shot.clone(), state }
        })
        .filter(|c| c.state != CutState::NotSeen || !unsure(c.frame))
        .collect();
    let (layers, extra) = movie.iter().map(|m| m - offset).filter(|f| *f > 0 && *f < seq.duration() && !taken.contains(f)).partition(|f| edge(*f));
    RefReport { offset, movie_frames: frames.len() as i64, cuts: checks, layers, extra }
}

/// How alike two small pictures are, from -1 to 1, whatever their brightness and contrast.
pub fn likeness(a: &[u8], b: &[u8]) -> f64 {
    let mean = |v: &[u8]| v.iter().map(|x| *x as f64).sum::<f64>() / v.len() as f64;
    let (ma, mb) = (mean(a), mean(b));
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        let (x, y) = (*x as f64 - ma, *y as f64 - mb);
        ab += x * y;
        aa += x * x;
        bb += y * y;
    }
    if aa < 1.0 || bb < 1.0 { if (ma - mb).abs() < 8.0 { 1.0 } else { 0.0 } } else { ab / (aa * bb).sqrt() }
}

/// Whether each linked shot shows the same picture as the movie, looked at in the middle of the shot.
/// Reframed, graded or temp-comped shots can fail this and still be right.
pub fn pictures(edit: &Edit, seq: &Sequence, frames: &[Vec<u8>], offset: i64) -> Vec<(Clip, f64)> {
    let middle = |c: &Clip| (c.rec_in + c.fade_in + c.rec_out - c.fade_out) / 2;
    let on: Vec<(usize, &Clip)> = seq.tracks.iter().enumerate().filter(|(_, t)| t.enabled).flat_map(|(i, t)| t.clips.iter().map(move |c| (i, c))).filter(|(_, c)| c.enabled).collect();
    // A shot with another layer over it at that moment cannot be judged from the movie.
    let covered = |t: usize, at: i64| on.iter().any(|(u, o)| *u > t && o.rec_in <= at && at < o.rec_out);
    let shots: Vec<&Clip> = on.iter().filter(|(t, c)| edit.media[c.media].link.is_some() && !covered(*t, middle(c))).map(|(_, c)| *c).collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let found = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while let Some((i, c)) = shots.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)).map(|c| (c.rec_in, *c)) {
                    let at = middle(c);
                    let Some(l) = &edit.media[c.media].link else { continue };
                    let rate = l.probe.rate.unwrap_or(seq.rate);
                    let source = if edit.media[c.media].still { 0 } else { rate.frame_at(c.source_at(at, seq.rate).unwrap_or_default()) };
                    let Some(movie) = usize::try_from(at + offset).ok().and_then(|f| frames.get(f)) else { continue };
                    let fit = format!("scale={}:{}:force_original_aspect_ratio=decrease,pad={}:{}:-1:-1:black,scale={W}:{H}:flags=area,format=gray", seq.width, seq.height, seq.width, seq.height);
                    let mut buf = Vec::new();
                    let alike = Frames::open(&l.path, l.sequence, rate, source.max(0), &fit, "gray", W * H).is_ok_and(|mut r| r.next(&mut buf)).then(|| likeness(&buf, movie)).unwrap_or(0.0);
                    if let Ok(mut v) = found.lock() {
                        v.push((i, c.clone(), alike));
                    }
                }
            });
        }
    });
    let mut v = found.into_inner().unwrap_or_default();
    v.sort_by_key(|x| x.0);
    v.into_iter().map(|(_, c, a)| (c, a)).collect()
}
