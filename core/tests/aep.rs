//! Real After Effects projects. The expected values are what After Effects itself read back, or
//! follow from what each comp was made with (see the README beside the projects).
use std::io::Read;
use std::path::Path;
use vcm_core::Tick;
use vcm_core::model::*;
use vcm_core::read::{ReadOptions, read_edit};

fn read(name: &str) -> Edit {
    let gz = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/aep").join(format!("{name}.gz"))).unwrap();
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(&gz[..]).read_to_end(&mut bytes).unwrap();
    // One folder per test: they run at the same time.
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{:?}", std::thread::current().id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    std::fs::write(&p, bytes).unwrap();
    read_edit(&p, &ReadOptions::default()).unwrap()
}
fn comp<'a>(e: &'a Edit, name: &str) -> &'a Sequence {
    e.sequences.iter().find(|s| s.name.starts_with(name)).unwrap_or_else(|| panic!("no {name}"))
}
fn clip<'a>(e: &'a Edit, name: &str) -> &'a Clip {
    &comp(e, name).tracks[0].clips[0]
}
/// The value at a second of the comp, between the keys, the way every writer plays them.
fn shown(s: &Sequence, c: &Clip, a: &Option<Anim>, second: f64) -> [f64; 2] {
    let a = a.as_ref().expect("a move");
    let frame = |t: Tick| {
        let n = (t - c.src_in.unwrap()).seconds() * s.rate.as_f64() / c.speed;
        if c.reverse { c.rec_out as f64 - n } else { c.rec_in as f64 + n }
    };
    let mut keys: Vec<_> = a.keys.iter().map(|k| (frame(k.0), k.1)).collect();
    keys.sort_by(|a, b| a.0.total_cmp(&b.0));
    let f = second * s.rate.as_f64();
    let i = keys.iter().position(|k| k.0 >= f).unwrap_or(keys.len() - 1).max(1);
    let (p, q) = (keys[i - 1], keys[i]);
    let x = ((f - p.0) / (q.0 - p.0)).clamp(0.0, 1.0);
    [0, 1].map(|k| p.1[k] + (q.1[k] - p.1[k]) * x)
}
fn near(a: [f64; 2], b: [f64; 2], by: f64) {
    assert!((a[0] - b[0]).abs() < by && (a[1] - b[1]).abs() < by, "{a:?} is not {b:?}");
}

#[test]
fn eased_and_curved_moves_follow_after_effects() {
    let e = read("keyframes.aep");
    // Ease out 50 px/s at 40 %, in 30 px/s at 60 %.
    let (s, c) = (comp(&e, "597"), clip(&e, "597"));
    for (t, v) in [(0.5, [1004.4121, 562.2061]), (1.0, [1084.8353, 602.4177]), (1.5, [1137.1339, 628.5670])] {
        near(shown(s, c, &c.motion.anchor, t), v, 0.15);
    }
    // A curved path is walked by its length.
    let (s, c) = (comp(&e, "054"), clip(&e, "054"));
    near(shown(s, c, &c.motion.position, 0.25), [23.7, 16.95], 0.25);
    // A held key jumps at the next one.
    let (s, c) = (comp(&e, "053"), clip(&e, "053"));
    near(shown(s, c, &c.motion.position, 0.95), [0.0; 2], 0.1);
    near(shown(s, c, &c.motion.position, 1.0), [100.0, 0.0], 0.1);
}

#[test]
fn stretched_and_reversed_layers() {
    let e = read("keyframes.aep");
    let at = |n: &str| (clip(&e, n).rec_in, clip(&e, n).rec_out);
    // 2.5 s is 62.5 frames: frame 62 is still on.
    assert_eq!((at("018"), at("316")), ((0, 125), (0, 63)));
    // Backwards: After Effects reads 4.99967 s to -0.00033 s, then 4.99983 s to 2.49983 s.
    assert_eq!((at("981"), at("983")), ((0, 125), (63, 125)));
    // Keys on a reversed layer: After Effects reads 80 at 1 s and 40 at 3 s.
    let (s, c) = (comp(&e, "982"), clip(&e, "982"));
    near(shown(s, c, &c.motion.opacity, 1.0), [80.0; 2], 0.5);
    near(shown(s, c, &c.motion.opacity, 3.0), [40.0; 2], 0.5);
}

#[test]
fn comps_layers_and_switches() {
    let e = read("layers-comps.aep");
    let s = comp(&e, "230");
    assert_eq!((s.rate.num, s.rate.den, s.width, s.height, clip(&e, "230").rec_out), (24000, 1001, 1920, 1080, 120));
    assert_eq!((comp(&e, "229").rate.num, comp(&e, "327").start_tc), (30000, 100));
    assert_eq!((clip(&e, "019").rec_in, clip(&e, "021").rec_in), (25, 13));
    assert_eq!((clip(&e, "016").motion.blend.as_deref(), clip(&e, "019").motion.blend.as_deref()), (Some("multiply"), None));
    // One solid per mode, named after it.
    for (_, c) in comp(&e, "906").clips().filter(|c| c.1.name != "S") {
        let want = match c.name.to_lowercase().as_str() {
            "normal" => None,
            n if BLENDS.contains(&n) => Some(n.to_string()),
            _ => Some("other".into()),
        };
        assert_eq!(c.motion.blend, want, "{}", c.name);
    }
    // The null is a parent, not a shot.
    assert_eq!(comp(&e, "022").clips().count(), 1);
    // The layer used as a matte is switched off by After Effects.
    let s = comp(&e, "403");
    let on: Vec<_> = s.clips().map(|(_, c)| (c.enabled, c.effects.clone())).collect();
    assert_eq!(on, [(true, vec!["Track matte".to_string()]), (false, vec!["Solid smaller or larger than the comp".into()])]);
    assert!(matches!(e.media[clip(&e, "019").media].kind, MediaKind::Color([1.0, 0.0, 0.0, 1.0])));
}

#[test]
fn files_image_sequences_and_nested_comps() {
    let e = read("footage-precomp.aep");
    let top = |n: &str| comp(&e, n).tracks.last().unwrap().clips[0].clone();
    let c = top("603");
    let m = &e.media[c.media];
    assert_eq!((c.rec_in, c.rec_out, m.size, m.rate.unwrap().num, m.still), (0, 3, Some((64, 48)), 30, false));
    assert!(m.path.as_ref().unwrap().ends_with("exrseq\\shot_0101.exr"), "{:?}", m.path);
    // 25 frames at 25 fps, set to 30.
    let m = &e.media[top("645").media];
    assert_eq!((m.rate.unwrap().num, m.duration.unwrap().0), (30, 254_016_000_000 * 25 / 30));
    assert!(e.notes.iter().any(|n| n.contains("read at 30 fps instead of the file's own 25")), "{:?}", e.notes);
    assert!(e.media[top("126").media].still);
    let c = top("124");
    let MediaKind::Nested(n) = e.media[c.media].kind else { panic!() };
    assert!(e.sequences[n].nested && !comp(&e, "124").nested && c.speed == 1.0 && !c.hold);
    // A time remap that changes nothing plays at normal speed.
    let c = top("319");
    assert_eq!((c.speed, c.hold, c.ramp, c.src_in), (1.0, false, false, Some(Tick::ZERO)));
}

#[test]
fn the_xml_form_and_expressions() {
    let e = read("aepx-pair.aepx");
    let (s, c) = (comp(&e, "058"), clip(&e, "058"));
    near(shown(s, c, &c.motion.opacity, 1.0), [50.0; 2], 0.3);
    assert_eq!(clip(&e, "060").effects, ["Expression on Opacity (its written value is used)"]);
}
