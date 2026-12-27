//! Real Premiere projects. The expected values were worked out by hand from the project XML
//! (254016000000 ticks a second), not with this reader.
use std::path::Path;
use vcm_core::model::*;
use vcm_core::read::{ReadOptions, read_edit};

const SECOND: f64 = 254_016_000_000.0;

fn read(name: &str) -> Edit {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/prproj").join(format!("{name}.prproj"));
    read_edit(&p, &ReadOptions::default()).unwrap()
}
fn sequence<'a>(e: &'a Edit, name: &str) -> &'a Sequence {
    e.sequences.iter().find(|s| s.name == name).unwrap_or_else(|| panic!("no {name}"))
}
fn source(c: &Clip) -> f64 {
    c.src_in.unwrap().0 as f64 / SECOND
}
fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6, "{a} is not {b}");
}

#[test]
fn a_reversed_clip_counts_from_the_end_of_its_media() {
    let e = read("feature_constant_reverse_0_905_strict");
    let c = &e.sequences[0].tracks[0].clips[0];
    assert_eq!((c.rec_in, c.rec_out, c.reverse, c.speed), (0, 222, true, 0.905));
    // In 3 s, out 9.697 s, both from the end of 10 s of media: 0.303 s to 7 s.
    near(source(c), 0.303);
    let m = &e.media[c.media];
    assert_eq!((m.size, m.duration.unwrap().0), (Some((1920, 1080)), 2_540_160_000_000));
    assert!(m.path.as_ref().unwrap().ends_with("feature_timecoded_source.mp4"));
}

#[test]
fn a_dissolve_runs_both_shots_under_it() {
    let e = read("feature_cross_dissolve_strict");
    let s = &e.sequences[0];
    assert_eq!((s.rate.num, s.rate.den, s.width, s.height, s.start_tc, s.drop), (30, 1, 1920, 1080, 0, false));
    let [a, b] = &s.tracks[0].clips[..] else { panic!() };
    assert_eq!((a.rec_in, a.rec_out), (0, 75));
    assert_eq!((b.rec_in, b.rec_out, b.cut, b.fade_in), (45, 120, 60, 30));
    near(source(b), 0.0);
    assert_eq!(b.transition.as_deref(), Some("Cross Dissolve"));
}

#[test]
fn nested_sequences_and_color_mattes() {
    let e = read("feature_nested_sequence_strict");
    let outer = sequence(&e, "Outer");
    assert!(!outer.nested && sequence(&e, "Inner").nested);
    let [a, b] = &outer.tracks[1].clips[..] else { panic!() };
    let MediaKind::Nested(n) = e.media[a.media].kind else { panic!() };
    assert_eq!(e.sequences[n].name, "Inner");
    assert_eq!((a.rec_in, a.rec_out, b.rec_in, b.rec_out), (0, 90, 150, 330));
    near(source(a), 1.0);

    let e = read("feature_color_matte_strict");
    let kinds: Vec<_> = e.sequences[0].tracks.iter().flat_map(|t| &t.clips).filter(|c| matches!(e.media[c.media].kind, MediaKind::Color(_))).map(|c| c.rec_in).collect();
    assert_eq!(kinds, [210, 60]);
}

#[test]
fn a_multicam_clip_shows_the_camera_that_was_picked() {
    let e = read("feature_multicam_cuts");
    let s = sequence(&e, "multicam");
    let shown: Vec<_> = s.tracks[0]
        .clips
        .iter()
        .map(|c| {
            let MediaKind::Nested(n) = e.media[c.media].kind else { panic!() };
            let on: Vec<_> = e.sequences[n].tracks.iter().filter(|t| t.enabled).collect();
            assert_eq!(on.len(), 1);
            (c.rec_in, e.media[on[0].clips[0].media].name.clone())
        })
        .collect();
    let [a, b] = ["feature_two_tracks_gap_clip_a.mp4", "feature_two_tracks_gap_clip_b.mp4"].map(String::from);
    assert_eq!(shown, [(0, a.clone()), (105, b), (217, a)]);
}

#[test]
fn stills_fit_and_moves() {
    let e = read("feature_images_nests_26_5");
    let s = sequence(&e, "Images nests 26.5");
    let t = &s.tracks[1].clips;
    assert!(e.media[t[0].media].still);
    assert_eq!(e.media[t[1].media].size, Some((3840, 2160)));
    near(source(&t[0]), 0.0);
    assert_eq!(t.iter().map(|c| c.fit).collect::<Vec<_>>(), [false, false, false, true, false, false]);
    // Position 0.5:0.5 to 0.5:0.3 of 1920x1080, one half and one and a half seconds into the shot.
    let p = t[4].motion.position.as_ref().unwrap();
    assert_eq!(p.keys.iter().map(|k| [k.1[0].round(), k.1[1].round()]).collect::<Vec<_>>(), [[960.0, 540.0], [960.0, 324.0]]);
    near(p.keys[0].0.0 as f64 / SECOND, 0.5);
    let z = t[4].motion.scale.as_ref().unwrap();
    assert_eq!(z.keys.iter().map(|k| k.1).collect::<Vec<_>>(), [[100.0; 2], [60.0; 2]]);
    assert!(z.eased);
    let small = &s.tracks[2].clips[0].motion;
    assert_eq!(small.position.as_ref().unwrap().value.map(f64::round), [576.0, 432.0]);
    assert_eq!((small.scale.as_ref().unwrap().value, small.rotation.as_ref().unwrap().value), ([50.0; 2], [15.0; 2]));
    assert!(small.anchor.is_none() && t[0].motion.all().next().is_none());
}

#[test]
fn anchor_width_opacity_and_blend() {
    let e = read("feature_motion_anchor_scale_width_probe");
    let m = &e.sequences[0].tracks[0].clips[0].motion;
    assert_eq!(m.anchor.as_ref().unwrap().keys.iter().map(|k| k.1).take(2).collect::<Vec<_>>(), [[480.0, 270.0], [960.0, 540.0]]);
    // Width goes 50 to 100 between 1 s and 1.8 s; height stays at 50.
    let z = m.scale.as_ref().unwrap();
    assert_eq!(z.keys.iter().map(|k| (k.0.0, k.1)).collect::<Vec<_>>(), [(254_016_000_000, [50.0, 50.0]), (457_228_800_000, [100.0, 50.0])]);

    let e = read("feature_media_fit_crop_strict");
    let c = &e.sequences[0].tracks[0].clips[0];
    assert_eq!((c.motion.scale.as_ref().unwrap().value, c.motion.anchor.as_ref().unwrap().value), ([70.0, 135.0], [270.0, 1440.0]));
    assert_eq!(c.effects, ["Crop"]);

    let e = read("feature_opacity_screen_strict");
    let m = &e.sequences[0].tracks[1].clips[0].motion;
    assert_eq!((m.opacity.as_ref().unwrap().value, m.blend.as_deref()), ([50.0; 2], None));
}

#[test]
fn a_file_at_another_rate_keeps_its_own() {
    let e = read("feature_mixed_rate_25_in_24_strict");
    let c = &e.sequences[0].tracks[0].clips[0];
    assert_eq!((c.rec_out, e.sequences[0].rate.num, e.media[c.media].rate.unwrap().num), (48, 24, 25));
    near(source(c), 0.52);
}

#[test]
fn a_ramp_keeps_its_first_and_last_frame() {
    let e = read("feature_time_remap_variable_speed_strict");
    let c = &e.sequences[0].tracks[0].clips[0];
    assert!(c.ramp && !c.hold && !c.reverse);
    assert_eq!(c.rec_out, 60);
    near(source(c), 0.0);
    near(c.speed, 1.392_748_515_934_6 / 2.0);
    // Slowed to 80% as well, and trimmed: the ramp is read from the in point of the clip.
    let e = read("feature_time_remap_trimmed_speed_26_5_strict");
    assert!(e.sequences[0].tracks[0].clips.iter().all(|c| c.ramp));
}

#[test]
fn adjustment_layers_are_named_and_left_out() {
    let e = read("feature_adjustment_layer_26_5_strict");
    let s = &e.sequences[0];
    let a = &s.tracks[2].clips[0];
    assert_eq!((a.enabled, &e.media[a.media].kind, a.effects.as_slice()), (false, &MediaKind::Generator("Adjustment layer".into()), &["Levels".to_string()][..]));
    assert!(s.tracks[1].clips[0].enabled);
}

/// A freeze as Premiere saves it (`FrameHold` 4 with its source tick), put on a real clip.
#[test]
fn a_freeze_holds_the_saved_frame() {
    use std::io::{Read, Write};
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/prproj/feature_cross_dissolve_strict.prproj");
    let mut text = String::new();
    flate2::read::GzDecoder::new(std::fs::File::open(p).unwrap()).read_to_string(&mut text).unwrap();
    let at = text.find("<OutPoint>635040000000</OutPoint>").unwrap();
    let end = at + text[at..].find("</VideoClip>").unwrap();
    text.insert_str(end, "<FrameHold>4</FrameHold><FrameHoldStart>381024000000</FrameHoldStart>");
    let text = text.replacen("<MZ.WorkInPoint>", "<MZ.ZeroPoint>914457600000000</MZ.ZeroPoint><MZ.WorkInPoint>", 1);
    let out = std::env::temp_dir().join(format!("vcm-hold-{}.prproj", std::process::id()));
    std::fs::File::create(&out).unwrap().write_all(text.as_bytes()).unwrap();
    let e = read_edit(&out, &ReadOptions::default()).unwrap();
    std::fs::remove_file(&out).unwrap();
    let s = &e.sequences[0];
    assert_eq!(s.tc(0), "01:00:00:00");
    let [a, b] = &s.tracks[0].clips[..] else { panic!() };
    assert!(!a.hold && b.hold);
    near(source(b), 1.5);
}
