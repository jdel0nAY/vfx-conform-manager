//! Final Cut Pro XML as Premiere, Resolve and Hiero mean it, against the plain source frames the
//! reader and the writer of craft-timeline use. Two things differ:
//! - On a clip with another speed, `in`, `out`, `duration` and keyframe times count frames of the
//!   retimed clip: at 200% frame 30 shows source frame 60. A backwards clip counts from its end.
//! - A clip edge under a dissolve is -1, and `in` or `out` then reach over the whole dissolve.
//! - A dissolve says how far it goes, 0 to 1. Without that Premiere and Resolve both
//!   note 0 to 0, and Resolve holds the first clip until its end.
//! - Premiere writes the ticks of a retimed clip in source time, and the frames it adds under a
//!   dissolve are as many source frames as the dissolve has, not as many as it plays.
//! - Both take a speed of 0% for 100%, so a freeze is written as a clip too slow to leave its frame. (Marked
//!   as a still it moves in Premiere, and shows the first frame of the file in Resolve.)
//!
//! Seen in Premiere 26.0 and Resolve 19.1, 27 to 30 December 2026.
use roxmltree::Node;
use std::collections::HashMap;
use std::ops::Range;

const TICKS: f64 = 254_016_000_000.0;

fn child<'a, 'b>(n: Node<'a, 'b>, tag: &str) -> Option<Node<'a, 'b>> {
    n.children().find(|c| c.has_tag_name(tag))
}
fn word<'a>(n: Node<'a, '_>, tag: &str) -> Option<&'a str> {
    child(n, tag)?.text().map(str::trim)
}
fn number(n: Node, tag: &str) -> Option<f64> {
    word(n, tag)?.parse().ok()
}
fn rate(n: Node) -> Option<f64> {
    let r = child(n, "rate")?;
    let ntsc = word(r, "ntsc").is_some_and(|v| v.eq_ignore_ascii_case("true"));
    number(r, "timebase").filter(|b| *b > 0.0).map(|b| if ntsc { b * 1000.0 / 1001.0 } else { b })
}

/// Speed (1 is normal), backwards, and whether the clip is one the counts differ for.
fn speed(clip: Node) -> (f64, bool, bool) {
    let Some(e) = clip.children().filter(|f| f.has_tag_name("filter")).filter_map(|f| child(f, "effect")).find(|e| word(*e, "effectid") == Some("timeremap")) else { return (1.0, false, false) };
    let value = |id: &str| e.children().find(|p| p.has_tag_name("parameter") && word(*p, "parameterid") == Some(id)).and_then(|p| word(p, "value"));
    let v = value("speed").and_then(|v| v.parse::<f64>().ok()).unwrap_or(100.0) / 100.0;
    let back = v < 0.0 || value("reverse").is_some_and(|v| v.eq_ignore_ascii_case("true"));
    let ramp = value("variablespeed").is_some_and(|v| !matches!(v.to_ascii_lowercase().as_str(), "" | "0" | "false"));
    let v = v.abs();
    (v, back, v > 1e-6 && !ramp && (back || (v - 1.0).abs() > 1e-6))
}

/// The transition beside a clip: its first and last frame.
fn beside(clip: Node, after: bool) -> Option<(f64, f64)> {
    let mut n = if after { clip.next_sibling_element() } else { clip.prev_sibling_element() };
    if n.is_some_and(|n| !n.has_tag_name("transitionitem")) {
        n = None;
    }
    Some((number(n?, "start")?, number(n?, "end")?))
}

/// The slowest speed Premiere has is 0.01%; the slowest that still stays on one frame for `len` frames.
fn crawl(len: f64) -> f64 {
    [0.01, 0.001].into_iter().find(|v| v * len < 0.5).unwrap_or(0.0001)
}
/// Whether a clip is that slow: a freeze by another name.
pub(crate) fn frozen(speed: f64, len: f64) -> bool {
    speed > 0.0 && speed < 0.0101 && speed * len < 1.0
}

/// Sequence frames between the cut and the far end of the dissolve over an edge of -1.
fn under(clip: Node, after: bool) -> f64 {
    if number(clip, if after { "end" } else { "start" }) != Some(-1.0) {
        return 0.0;
    }
    let (Some((a, b)), Some(t)) = (beside(clip, after), if after { clip.next_sibling_element() } else { clip.prev_sibling_element() }) else { return 0.0 };
    let cut = match word(t, "alignment") {
        Some("start" | "start-black") => a,
        Some("end" | "end-black") => b,
        _ => ((a + b) / 2.0).floor(),
    };
    if after { b - cut } else { cut - a }
}

/// What the writer made, the way the applications read it.
pub(crate) fn to_apps(text: &str) -> String {
    let ratio = "<wipecode>0</wipecode><wipeaccuracy>100</wipeaccuracy><startratio>0</startratio><endratio>1</endratio><reverse>FALSE</reverse>";
    let text = freezes(&rewrite(text, true), true);
    // The words the writer puts at the end of every picture transition, and only there.
    let mut parts = text.split("<effecttype>transition</effecttype>");
    let mut out = parts.next().unwrap_or_default().to_string();
    for p in parts {
        out += "<effecttype>transition</effecttype>";
        out += &p.replacen("<mediatype>video</mediatype>", &format!("<mediatype>video</mediatype>{ratio}"), 1);
    }
    out
}
/// What an application wrote, in source frames.
pub(crate) fn from_apps(text: &str) -> String {
    rewrite(&freezes(text, false), false)
}

/// A freeze as a very slow clip, or that back to a speed of 0%.
fn freezes(text: &str, out: bool) -> String {
    let opts = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let Ok(doc) = roxmltree::Document::parse_with_options(text, opts) else { return text.into() };
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    for clip in doc.descendants().filter(|n| n.has_tag_name("clipitem")) {
        let (Some(first), Some(last), Some(e)) = (number(clip, "in"), number(clip, "out"), clip.children().filter(|f| f.has_tag_name("filter")).filter_map(|f| child(f, "effect")).find(|e| word(*e, "effectid") == Some("timeremap"))) else { continue };
        let (v, back, _) = speed(clip);
        let len = last - first;
        // What it plays, where that is known: an application may write more.
        let len = match (number(clip, "start"), number(clip, "end"), rate(clip), clip.ancestors().skip(1).find(|a| a.has_tag_name("sequence")).and_then(rate)) {
            (Some(a), Some(b), Some(own), Some(fps)) if a >= 0.0 && b > a => (b - a) * own / fps,
            _ => len,
        };
        let (new, from) = match out {
            true if v <= 1e-6 => (crawl(len), first / crawl(len)),
            false if !back && frozen(v, len) => (0.0, (first * v).round()),
            _ => continue,
        };
        let mut set = |n: Option<Node>, value: String| {
            if let Some(r) = n.and_then(|n| n.first_child()).map(|n| n.range()) {
                edits.push((r, value));
            }
        };
        set(child(clip, "in"), format!("{from:.0}"));
        set(child(clip, "out"), format!("{:.0}", from + len));
        if let Some(d) = number(clip, "duration") {
            set(child(clip, "duration"), format!("{:.0}", if out { d / new } else { d * v }));
        }
        set(e.children().find(|p| word(*p, "parameterid") == Some("speed")).and_then(|p| child(p, "value")), format!("{}", new * 100.0));
        for k in clip.descendants().filter(|n| n.has_tag_name("when") && !n.ancestors().any(|a| a == e)) {
            if let Some(w) = k.text().and_then(|t| t.trim().parse::<f64>().ok()) {
                set(Some(k), format!("{:.0}", w - first + from));
            }
        }
        for tag in ["pproTicksIn", "pproTicksOut"] {
            if let Some(n) = child(clip, tag) {
                edits.push((n.range(), String::new()));
            }
        }
    }
    apply(text, edits)
}

fn apply(text: &str, mut edits: Vec<(Range<usize>, String)>) -> String {
    edits.sort_by_key(|e| std::cmp::Reverse(e.0.start));
    let mut text = text.to_string();
    for (r, new) in edits {
        text.replace_range(r, &new);
    }
    text
}

fn rewrite(text: &str, out: bool) -> String {
    let opts = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    // A file that cannot be read is for the reader to complain about.
    let Ok(doc) = roxmltree::Document::parse_with_options(text, opts) else { return text.into() };
    // A file or a nest is described once and only named after that.
    let mut lengths: HashMap<&str, (f64, f64)> = HashMap::new();
    for n in doc.descendants().filter(|n| n.has_tag_name("file") || n.has_tag_name("sequence")) {
        if let (Some(id), Some(d), Some(r)) = (n.attribute("id"), number(n, "duration").filter(|d| *d > 0.0), rate(n)) {
            lengths.entry(id).or_insert((d, r));
        }
    }
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    for clip in doc.descendants().filter(|n| n.has_tag_name("clipitem") || n.has_tag_name("generatoritem")) {
        let fps = clip.ancestors().skip(1).find(|a| a.has_tag_name("sequence")).and_then(rate);
        let Some(own) = rate(clip).or(fps) else { continue };
        // Clip frames in a sequence frame.
        let k = own / fps.unwrap_or(own);
        let (v, back, counts) = speed(clip);
        let (Some(start), Some(end), Some(first), Some(last)) = (number(clip, "start"), number(clip, "end"), number(clip, "in"), number(clip, "out")) else { continue };
        // The ticks say the same moment more finely; when they mean something else they are left out.
        let ticks = [("pproTicksIn", first), ("pproTicksOut", last)].map(|(tag, f)| {
            let t = number(clip, tag)? / TICKS * own;
            let source = !out && counts && (t - f * v).abs() < (t - f).abs();
            Some(if source { t / v } else { t }).filter(|t| (t - f).abs() <= 1.0)
        });
        let (a, b) = (ticks[0].unwrap_or(first), ticks[1].unwrap_or(last));
        let held = clip.children().any(|f| f.has_tag_name("filter")) && v <= 1e-6;
        let file = child(clip, "file").or(child(clip, "sequence")).and_then(|f| f.attribute("id")).and_then(|id| lengths.get(id)).map(|(d, r)| d * own / r);
        let mut set = |tag: &str, value: String| {
            let Some(n) = child(clip, tag) else { return };
            // Nothing to say: the whole line goes.
            match n.first_child().filter(|_| !value.is_empty()) {
                Some(t) => edits.push((t.range(), value)),
                None => edits.push((n.range(), String::new())),
            }
        };
        let (from, to, total);
        if out {
            total = number(clip, "duration").unwrap_or(b).max(b);
            let (lo, hi, speed) = (a, b.max(a), if counts { v } else { 1.0 });
            let (mut head, mut tail) = (0.0, 0.0);
            // Only when the file has the frames under the dissolve.
            if let Some((t, _)) = beside(clip, false).filter(|t| t.0 < start && start <= t.1) {
                let h = (start - t) * k * speed;
                if held || if back { hi + h <= total + 0.5 } else { lo - h >= -0.5 } {
                    head = start - t;
                }
            }
            if let Some((_, t)) = beside(clip, true).filter(|t| t.0 <= end && end < t.1) {
                let h = (t - end) * k * speed;
                if held || if back { lo - h >= -0.5 } else { hi + h <= total + 0.5 } {
                    tail = t - end;
                }
            }
            if !counts && head == 0.0 && tail == 0.0 {
                continue;
            }
            if head > 0.0 {
                set("start", "-1".into());
            }
            if tail > 0.0 {
                set("end", "-1".into());
            }
            let zero = if back && counts { (total - hi) / speed } else { lo / speed };
            // A freeze shows one frame, however long it is.
            from = (zero - if held { 0.0 } else { head * k }).max(0.0);
            to = from + (end - start + head + tail) * k;
        } else {
            if !counts {
                continue;
            }
            // Versions of this tool before 0.2 wrote source frames.
            let len = (end - start) * k;
            if start >= 0.0 && end >= 0.0 && (v - 1.0).abs() > 1e-6 && ((b - a).abs() - len * v).abs() < ((b - a).abs() - len).abs() {
                continue;
            }
            // What Premiere added under a dissolve, back to what plays there.
            let (h, t) = (under(clip, false), under(clip, true));
            let more = (h + t) * k * (1.0 / v - 1.0);
            let plays = if end < 0.0 { beside(clip, true).map_or(end, |x| x.1) } else { end } - if start < 0.0 { beside(clip, false).map_or(start, |x| x.0) } else { start };
            let (a, b) = if more.abs() > 0.5 && (b - a - plays * k - more).abs() < more.abs() / 2.0 { (a + h * k * (1.0 / v - 1.0), b - t * k * (1.0 / v - 1.0)) } else { (a, b) };
            total = file.or(number(clip, "duration").map(|d| d * v)).unwrap_or(b * v);
            (from, to) = if back { ((total - b * v).max(0.0), (total - a * v).max(0.0)) } else { (a * v, b * v) };
        }
        set("in", format!("{:.0}", from.round()));
        set("out", format!("{:.0}", from.round() + (to - from).round()));
        for (tag, t, known) in [("pproTicksIn", from, ticks[0]), ("pproTicksOut", to, ticks[1])] {
            match known {
                Some(_) => set(tag, format!("{:.0}", t / own * TICKS)),
                None => set(tag, String::new()),
            }
        }
        if !counts {
            continue;
        }
        set("duration", format!("{:.0}", if out { total / v } else { total }));
        let when = |w: f64| match (out, back) {
            (true, false) => w / v,
            (true, true) => (total - w) / v,
            (false, false) => w * v,
            (false, true) => total - w * v,
        };
        for p in clip.children().filter(|f| f.has_tag_name("filter")).filter_map(|f| child(f, "effect")).filter(|e| word(*e, "effectid") != Some("timeremap")).flat_map(|e| e.children().filter(|p| p.has_tag_name("parameter"))) {
            let keys: Vec<Node> = p.children().filter(|n| n.has_tag_name("keyframe")).collect();
            let mut texts: Vec<String> = keys
                .iter()
                .map(|n| {
                    let mut t = text[n.range()].to_string();
                    if let (Some(w), Some(r)) = (number(*n, "when"), child(*n, "when").and_then(|w| w.first_child()).map(|w| w.range())) {
                        t.replace_range(r.start - n.range().start..r.end - n.range().start, &format!("{:.0}", when(w)));
                    }
                    t
                })
                .collect();
            if back {
                texts.reverse();
            }
            edits.extend(keys.iter().map(|n| n.range()).zip(texts));
        }
    }
    apply(text, edits)
}
