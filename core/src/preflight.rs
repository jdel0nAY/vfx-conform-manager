//! What will not survive the trip, shot by shot, before anything is written.
use crate::model::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Comes through, but not identically.
    WillChange,
    /// Can be wrong or missing on the other side.
    Risky,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Flag {
    pub level: Level,
    /// 1-based picture track; 0 for the whole sequence.
    pub track: usize,
    pub frame: i64,
    pub clip: String,
    pub what: String,
    /// What was done about it, or what to do.
    pub action: String,
}

/// Flags for a sequence and the sequences nested in it, for After Effects.
pub fn check(edit: &Edit, seq: usize) -> Vec<Flag> {
    check_from(edit, seq, &mut vec![seq])
}

fn check_from(edit: &Edit, seq: usize, seen: &mut Vec<usize>) -> Vec<Flag> {
    let s = &edit.sequences[seq];
    let mut out = Vec::new();
    let mut whole = |level, what: String, action: &str| out.push(Flag { level, track: 0, frame: 0, clip: String::new(), what, action: action.into() });
    if edit.rate_guessed {
        whole(Level::Risky, format!("This list does not say its frame rate; {} was guessed", fps(s.rate)), "Confirm the frame rate, or give the reference movie");
    }
    if edit.size_guessed {
        whole(Level::WillChange, format!("The file does not say its picture size; {}x{} is used", s.width, s.height), "Set the size, or give the reference movie");
    }
    for n in &edit.notes {
        if n.contains("effects other than audio gain") {
            whole(Level::Risky, "This AAF has effects or speed changes that cannot be read; those shots play at normal speed".into(), "Check them against the reference movie");
        } else if n.contains("variable speed") {
            whole(Level::Risky, "This edit has speed ramps, which come through as a constant speed".into(), "Shots are marked below when they can be told apart");
        } else if !n.contains("unsupported data kind") {
            whole(Level::WillChange, n.clone(), "Reported by the reader");
        }
    }
    if s.audio_clips > 0 {
        whole(Level::WillChange, format!("{} sound clip(s) are left out", s.audio_clips), "Use the reference movie for sound");
    }
    let mut inside = Vec::new();
    for (track, c) in s.clips() {
        let mut flag = |level, what: String, action: &str| out.push(Flag { level, track: track + 1, frame: c.cut, clip: c.name.clone(), what, action: action.into() });
        if c.ramp {
            flag(Level::Risky, "Speed ramp".into(), "A constant speed is used; rebuild the ramp against the reference, or ask for the shot rendered");
        } else if c.reverse {
            flag(Level::WillChange, format!("Plays backwards at {:.1}%", c.speed * 100.0), "Built with time remap keys; check the first and last frame");
        } else if c.hold && !edit.media[c.media].still {
            flag(Level::WillChange, "Freeze frame".into(), "Built with a time remap key");
        } else if c.is_retimed() && !edit.media[c.media].still {
            flag(Level::WillChange, format!("Speed {:.2}%", c.speed * 100.0), "Built with time remap keys; frame blending or optical flow is not carried");
        }
        for e in &c.effects {
            flag(Level::Risky, if e.is_empty() { "Unnamed effect".into() } else { format!("Effect \"{e}\"") }, "Left out; the layer has a marker with its name");
        }
        if let Some(t) = c.transition.as_ref().filter(|t| !matches!(t.as_str(), "Cross Dissolve" | "Film Dissolve")) {
            flag(Level::WillChange, format!("Transition \"{t}\""), "Built as a plain dissolve");
        }
        if c.motion.blend {
            flag(Level::WillChange, "Blending mode".into(), "Set to Normal");
        }
        if c.motion.all().any(|a| a.eased) {
            flag(Level::WillChange, "Eased motion keys".into(), "Built with straight keys");
        }
        if (c.fade_in > 0 || c.fade_out > 0) && c.motion.opacity.is_some() {
            flag(Level::WillChange, "Opacity and a fade on the same shot".into(), "The fade is built; the clip opacity is left out");
        }
        let m = &edit.media[c.media];
        match &m.kind {
            MediaKind::Generator(g) => flag(Level::Risky, format!("Title or generator \"{g}\""), "An empty placeholder is used"),
            MediaKind::Nested(n) => {
                if *n < edit.sequences.len() && !seen.contains(n) {
                    seen.push(*n);
                    inside.extend(check_from(edit, *n, seen).into_iter().filter(|f| f.track > 0).map(|f| Flag { track: track + 1, frame: c.cut, clip: format!("{} > {}", c.name, f.clip), ..f }));
                }
                if let Some(inner) = edit.sequences.get(*n)
                    && inner.rate != s.rate
                {
                    flag(Level::WillChange, format!("Nested sequence at {} in {}", fps(inner.rate), fps(s.rate)), "Kept as a pre-comp; check the frames");
                }
            }
            MediaKind::File if !m.still => {
                let rate = m.link.as_ref().and_then(|l| l.probe.rate).or(m.rate);
                if let Some(r) = rate.filter(|r| (r.as_f64() - s.rate.as_f64()).abs() > 0.001) {
                    flag(Level::WillChange, format!("{} footage in a {} sequence", fps(r), fps(s.rate)), "Plays in real time; frames repeat or drop");
                }
            }
            _ => {}
        }
    }
    out.extend(inside);
    // The same frame rate remark on every shot is one remark.
    let mut rates: Vec<(String, usize)> = Vec::new();
    for f in out.iter().filter(|f| f.what.contains(" footage in a ")) {
        match rates.iter_mut().find(|r| r.0 == f.what) {
            Some(r) => r.1 += 1,
            None => rates.push((f.what.clone(), 1)),
        }
    }
    for (what, n) in rates.into_iter().filter(|r| r.1 > 3) {
        out.retain(|f| f.what != what);
        out.push(Flag { level: Level::WillChange, track: 0, frame: 0, clip: String::new(), what: format!("{n} shots: {what}"), action: "Plays in real time; frames repeat or drop".into() });
    }
    out.sort_by(|a, b| b.level.cmp(&a.level).then(a.frame.cmp(&b.frame)).then(a.track.cmp(&b.track)));
    out
}

pub fn fps(r: craft_timeline::FrameRate) -> String {
    let v = r.as_f64();
    if (v - v.round()).abs() < 1e-6 { format!("{v:.0} fps") } else { format!("{v:.3} fps").replace("0 fps", " fps") }
}
