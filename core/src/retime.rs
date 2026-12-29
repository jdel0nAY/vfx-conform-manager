//! Final Cut Pro XML as Premiere, Resolve and Hiero mean it, against the plain source frames the
//! reader and the writer of craft-timeline use. Two things differ:
//! - On a clip with another speed, `in`, `out`, `duration` and keyframe times count frames of the
//!   retimed clip: at 200% frame 30 shows source frame 60. A backwards clip counts from its end.
//! - A clip edge under a dissolve is -1, and `in` or `out` then reach over the whole dissolve.
//!   With clips that meet at the cut instead, Resolve lists the dissolve but does not mix.
//!
//! Seen in Premiere 26.0 and Resolve 19.1, 27 December 2026.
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

/// What the writer made, the way the applications read it.
pub(crate) fn to_apps(text: &str) -> String {
    rewrite(text, true)
}
/// What an application wrote, in source frames.
pub(crate) fn from_apps(text: &str) -> String {
    rewrite(text, false)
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
        let ticks = [("pproTicksIn", first), ("pproTicksOut", last)].map(|(tag, f)| number(clip, tag).map(|t| t / TICKS * own).filter(|t| (t - f).abs() <= 1.0));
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
    edits.sort_by_key(|e| std::cmp::Reverse(e.0.start));
    let mut text = text.to_string();
    for (r, new) in edits {
        text.replace_range(r, &new);
    }
    text
}
