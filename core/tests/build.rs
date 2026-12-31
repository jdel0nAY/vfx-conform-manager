//! Prep, linking and the After Effects data on edits that are awkward on purpose.
use vcm_core::*;

fn media(name: &str, still: bool) -> Media {
    let mut m = Media::new(MediaKind::File, name);
    m.path = Some(format!("D:\\foot\\{name}"));
    m.rate = Some(FrameRate::FPS_24);
    m.size = Some((1920, 1080));
    m.duration = Some(FrameRate::FPS_24.tick_of(1000));
    m.start_tc = Some(86400);
    m.still = still;
    m
}
/// Found on disk and known to be solid, unless told otherwise.
fn linked(name: &str, width: u32, height: u32, alpha: bool) -> Media {
    let mut m = media(name, false);
    m.link = Some(Linked { path: format!("/f/{name}"), sequence: false, probe: Probe { width, height, rate: Some(FrameRate::FPS_24), frames: Some(1000), start_tc: Some(86400), audio: false, alpha, ..Default::default() } });
    m
}
fn clip(media: usize, a: i64, b: i64, src: i64) -> Clip {
    Clip { name: format!("c{media}"), reel: None, media, rec_in: a, rec_out: b, cut: a, fade_in: 0, fade_out: 0, transition: None, src_in: Some(FrameRate::FPS_24.tick_of(src)), src_tc: None, speed: 1.0, reverse: false, hold: false, ramp: false, enabled: true, fit: false, motion: Motion::default(), effects: vec![], shot: None }
}
fn seq(name: &str, tracks: Vec<Vec<Clip>>) -> Sequence {
    Sequence { name: name.into(), rate: FrameRate::FPS_24, width: 1920, height: 1080, start_tc: 86400, drop: false, tracks: tracks.into_iter().map(|clips| Track { enabled: true, clips }).collect(), audio_clips: 0, nested: false }
}
fn edit(sequences: Vec<Sequence>, media: Vec<Media>) -> Edit {
    Edit { sequences, media, ..Default::default() }
}
fn frame(e: &Edit, c: &Clip, f: i64) -> i64 {
    let _ = e;
    FrameRate::FPS_24.frame_at(c.source_at(f, FrameRate::FPS_24).unwrap())
}
/// (shot, track, in, out, first source frame)
fn table(e: &Edit) -> Vec<(String, usize, i64, i64, i64)> {
    let mut v: Vec<_> = e.sequences[0].clips().map(|(t, c)| (c.shot.clone().unwrap(), t, c.rec_in, c.rec_out, frame(e, c, c.rec_in))).collect();
    v.sort_by_key(|x| (x.2, x.1));
    v
}

#[test]
fn a_full_frame_shot_above_becomes_a_cut_on_one_track() {
    let e = edit(vec![seq("S", vec![vec![clip(0, 0, 100, 10)], vec![clip(1, 40, 60, 500)]])], vec![media("a.mov", false), linked("b.mov", 1920, 1080, false)]);
    let (p, changes) = prep::prepare(&e, 0, &Default::default());
    assert_eq!(table(&p), [("SH_0010".into(), 0, 0, 40, 10), ("SH_0020".into(), 0, 40, 60, 500), ("SH_0030".into(), 0, 60, 100, 70)]);
    assert_eq!(changes.len(), 1);
}

#[test]
fn a_layer_that_lets_the_picture_through_stays_a_layer() {
    let mut top = clip(1, 40, 60, 500);
    top.motion.opacity = Some(Anim { value: [50.0, 50.0], keys: vec![], eased: false });
    let mut keyed = clip(1, 70, 80, 500);
    keyed.effects.push("Ultra Key".into());
    let e = edit(vec![seq("S", vec![vec![clip(0, 0, 100, 10)], vec![top, keyed]])], vec![media("a.mov", false), linked("b.mov", 1920, 1080, false)]);
    let (p, _) = prep::prepare(&e, 0, &Default::default());
    assert_eq!(table(&p).iter().map(|r| (r.0.as_str(), r.1)).collect::<Vec<_>>(), [("SH_0010", 0), ("SH_0010_L02", 1), ("SH_0010_L03", 1)]);
}

#[test]
fn nests_open_and_titles_and_disabled_clips_go_with_a_reason() {
    let mut nest = Media::new(MediaKind::Nested(1), "Nest");
    nest.duration = None;
    let title = Media::new(MediaKind::Generator("Title".into()), "Title");
    let mut off = clip(0, 0, 10, 0);
    off.enabled = false;
    // The nest shows its frames 5..45 at 100..140; its cut is at 20.
    let outer = seq("Outer", vec![vec![clip(0, 0, 100, 0), clip(2, 100, 140, 5)], vec![off, clip(3, 50, 60, 0)]]);
    let inner = seq("Inner", vec![vec![clip(0, 0, 20, 300), clip(1, 20, 60, 700)]]);
    let e = edit(vec![outer, inner], vec![media("a.mov", false), media("b.mov", false), nest, title]);
    let (p, changes) = prep::prepare(&e, 0, &Default::default());
    assert_eq!(table(&p).iter().map(|r| (r.2, r.3, r.4)).collect::<Vec<_>>(), [(0, 100, 0), (100, 115, 305), (115, 140, 700)]);
    assert_eq!(p.sequences[0].tracks.len(), 1);
    for reason in ["switched off", "title", "opened"] {
        assert!(changes.iter().any(|c| c.what.contains(reason)), "{reason}: {changes:?}");
    }
}

#[test]
fn reversed_clip_cut_in_two_keeps_its_frames() {
    let mut r = clip(0, 0, 100, 200); // shows 299 down to 200
    r.reverse = true;
    let e = edit(vec![seq("S", vec![vec![r.clone()], vec![clip(1, 40, 60, 0)]])], vec![media("a.mov", false), linked("b.mov", 1920, 1080, false)]);
    let (p, _) = prep::prepare(&e, 0, &Default::default());
    for (_, c) in p.sequences[0].clips().filter(|(_, c)| c.media == 0) {
        for f in c.rec_in..c.rec_out {
            assert_eq!(frame(&p, c, f), frame(&e, &r, f));
        }
    }
}

#[test]
fn package_reads_back_the_same_dissolves_included() {
    let mut a = clip(0, 0, 55, 10);
    a.name = "a".into();
    let mut b = clip(1, 45, 100, 495);
    (b.fade_in, b.cut) = (10, 50);
    let mut f = clip(0, 110, 150, 300);
    f.fade_out = 12;
    let e = edit(vec![seq("S", vec![vec![a, b, f]])], vec![media("a.mov", false), linked("b.mov", 1920, 1080, false)]);
    let (p, _) = prep::prepare(&e, 0, &Default::default());
    let want: Vec<_> = table(&p).iter().map(|r| (r.2, r.3, r.4)).collect();
    let (xml, lost) = write::xml(&p, &p.sequences[0], "S").unwrap();
    assert!(lost.is_empty(), "{lost:?}");
    let back = read::read_bytes(xml.as_bytes(), Some("xml"), "S", None, &ReadOptions::default()).unwrap();
    let got: Vec<_> = back.sequences[0].clips().map(|(_, c)| (c.rec_in, c.rec_out, frame(&back, c, c.rec_in))).collect();
    assert_eq!(got, want);
    let c: Vec<_> = back.sequences[0].clips().map(|(_, c)| (c.fade_in, c.fade_out, c.cut)).collect();
    assert_eq!(c, [(0, 0, 0), (10, 0, 50), (0, 12, 110)]);
    assert_eq!(back.media[0].start_tc, Some(86400));
    let list = write::edl(&p, &p.sequences[0], 0, "S");
    let back = read::read_bytes(list.as_bytes(), Some("edl"), "S", None, &ReadOptions { rate: Some(FrameRate::FPS_24), size: None }).unwrap();
    let got: Vec<_> = back.sequences[0].clips().map(|(_, c)| (c.rec_in, c.rec_out, c.src_tc.unwrap() - 86400)).collect();
    assert_eq!(got, want);
}

/// CG renders carry the same name in every version folder; the edit says which one it uses.
#[test]
fn the_edits_own_folders_tell_files_of_the_same_name_apart() {
    let dir = std::env::temp_dir().join(format!("vcm-folders-{}", std::process::id()));
    for v in ["v126", "v127"] {
        std::fs::create_dir_all(dir.join(v).join("beauty")).unwrap();
        for n in 1..5 {
            std::fs::write(dir.join(v).join(format!("beauty/main.{n:04}.exr")), "").unwrap();
        }
    }
    let probe = |_: &str| Ok(Probe { width: 1920, height: 1080, rate: Some(FrameRate::FPS_24), frames: Some(4), ..Default::default() });
    let run = |folder: &str| {
        let mut m = media("main.0001.exr", false);
        m.path = Some(format!("D:\\show\\Images\\{folder}\\main.0001.exr"));
        m.start_tc = None;
        let mut e = edit(vec![seq("S", vec![vec![clip(0, 0, 4, 0)]])], vec![m]);
        let r = link::link(&mut e, &dir, &probe).unwrap();
        (e.media[0].link.as_ref().map(|l| l.path.replace('\\', "/")), r.ambiguous.len())
    };
    let (right, gone) = (run("V126\\beauty"), run("v125\\beauty"));
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(right.0.unwrap().ends_with("v126/beauty/main.0001.exr"));
    // Another version is not the one the edit names.
    assert_eq!(gone, (None, 1));
}

#[test]
fn linking_never_guesses_between_two_files_and_follows_timecode() {
    let dir = std::env::temp_dir().join(format!("vcm-link-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("one")).unwrap();
    std::fs::create_dir_all(dir.join("two")).unwrap();
    for f in ["one/a.mov", "two/A.mov", "one/b.mov", "one/A003C007_0412_R1.mov"] {
        std::fs::write(dir.join(f), "").unwrap();
    }
    for n in 5..9 {
        std::fs::write(dir.join(format!("one/sh.{n:04}.exr")), "").unwrap();
    }
    let mut reel = media("take 7", false);
    reel.path = None;
    reel.reel = Some("A003C007".into());
    let mut e = edit(vec![seq("S", vec![vec![clip(0, 0, 10, 100), clip(1, 10, 20, 100), clip(2, 20, 30, 100), clip(3, 30, 34, 0), clip(4, 40, 50, 0)]])], vec![media("a.mov", false), media("b.mov", false), reel, media("sh.0005.exr", false), media("gone.mov", false)]);
    e.media[3].start_tc = None;
    // b.mov on disk is a trimmed copy that starts 60 frames later.
    let probe = |p: &str| Ok(Probe { width: 1920, height: 1080, rate: Some(FrameRate::FPS_24), frames: Some(500), start_tc: Some(if p.ends_with("b.mov") { 86460 } else { 86400 }), audio: false, alpha: false, ..Default::default() });
    // Pointing at one file is pointing at its folder.
    let r = link::link(&mut e, &dir, &probe).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(r.ambiguous.iter().map(|a| (a.0.as_str(), a.1.len())).collect::<Vec<_>>(), [("a.mov", 2)]);
    assert_eq!(r.missing, ["gone.mov"]);
    assert!(e.media[0].link.is_none());
    assert_eq!(frame(&e, &e.sequences[0].tracks[0].clips[1], 10), 40);
    assert!(e.media[2].link.as_ref().unwrap().path.ends_with("A003C007_0412_R1.mov"));
    let l = e.media[3].link.as_ref().unwrap();
    assert!(l.sequence && l.probe.frames == Some(4));
}

#[test]
fn offline_timecode_only_media_gets_a_usable_placeholder() {
    let mut e = read::read_bytes(b"TITLE: \xc3\xa9 \"q\"\n001 A001 V C 01:00:10:00 01:00:12:00 00:00:00:00 00:00:02:00\n* FROM CLIP NAME: a\n002 A001 V C 01:00:20:00 01:00:22:00 00:00:02:00 00:00:04:00\n* FROM CLIP NAME: a\n", Some("edl"), "x", None, &ReadOptions { rate: Some(FrameRate::FPS_24), size: Some((1920, 1080)) }).unwrap();
    assert_eq!(link::settle_offline(&mut e).len(), 1);
    let c = &e.sequences[0].tracks[0].clips;
    assert_eq!((frame(&e, &c[0], 0), frame(&e, &c[1], 48)), (0, 240));
    let js = ae::script(&e, &[0], "x", &[], None).unwrap();
    assert!(js.is_ascii() && js.contains("\\u00e9 \\\"q\\\""));
}

// ---- Found in review, each with the input that failed ----

#[test]
fn a_shot_under_something_see_through_is_kept() {
    let mut nest = Media::new(MediaKind::Nested(1), "Nest");
    nest.duration = None;
    let mut fitted = clip(3, 80, 90, 0);
    fitted.fit = true;
    let mut fast_nest = clip(2, 60, 70, 0);
    fast_nest.speed = 2.0;
    let s = seq("S", vec![vec![clip(0, 0, 20, 0), clip(0, 20, 40, 100), clip(0, 60, 70, 200), clip(0, 80, 90, 300)], vec![clip(1, 0, 20, 0), clip(4, 20, 40, 0), fast_nest, fitted]]);
    let e = edit(vec![s, seq("N", vec![vec![clip(0, 5, 8, 0)]])], vec![linked("a.mov", 1920, 1080, false), linked("alpha.mov", 1920, 1080, true), nest, linked("tall.mov", 1080, 1920, false), media("offline.mov", false)]);
    let (p, _) = prep::prepare(&e, 0, &Default::default());
    assert_eq!(p.sequences[0].tracks[0].clips.iter().filter(|c| c.media == 0).count(), 4);
    // In After Effects only the outer comp's view may count.
    let js = ae::script(&e, &[0], "x", &[], None).unwrap();
    assert!(js.contains(r#""inside":true,"#) && js.contains(r#""inside":false,"#), "nested comps are marked");
}

#[test]
fn a_dissolve_on_an_upper_layer_stays_with_its_shot() {
    let mut a = clip(1, 0, 55, 10);
    a.motion.opacity = Some(Anim { value: [50.0; 2], keys: vec![], eased: false });
    let mut b = clip(2, 45, 100, 500);
    (b.fade_in, b.cut) = (10, 50);
    let e = edit(vec![seq("S", vec![vec![clip(0, 0, 45, 0)], vec![a, b]])], vec![linked("x.mov", 1920, 1080, false), linked("a.mov", 1920, 1080, false), linked("b.mov", 1920, 1080, false)]);
    let (p, _) = prep::prepare(&e, 0, &Default::default());
    let track = |m: usize| p.sequences[0].clips().find(|(_, c)| c.media == m).unwrap().0;
    assert_eq!((track(0), track(1), track(2)), (0, 1, 1));
}

#[test]
fn edl_from_black_does_not_become_a_cross_dissolve() {
    let o = ReadOptions { rate: Some(FrameRate::FPS_24), size: None };
    let e = read::read_bytes(b"TITLE: x\n001 AAA V C 01:00:00:00 01:00:02:00 01:00:00:00 01:00:02:00\n* FROM CLIP NAME: a.mov\n002 BL V C 00:00:00:00 00:00:00:00 01:00:02:00 01:00:02:00\n002 BBB V D 024 01:00:00:00 01:00:02:00 01:00:02:00 01:00:04:00\n* FROM CLIP NAME: a.mov\n", Some("edl"), "x", None, &o).unwrap();
    let c: Vec<_> = e.sequences[0].clips().map(|(_, c)| (c.rec_in, c.rec_out, c.fade_in, c.name.clone())).collect();
    assert_eq!(c, [(0, 48, 0, "a.mov".into()), (48, 96, 24, "BBB".into())]);
}

#[test]
fn edl_drop_frame_lines_do_not_move_the_record_side() {
    let o = ReadOptions { rate: Some(FrameRate::FPS_29_97), size: None };
    let e = read::read_bytes(b"TITLE: x\nFCM: DROP FRAME\n001 AAA V C 01:00:00:00 01:00:02:00 01:00:00:00 01:00:02:00\nFCM: NON-DROP FRAME\n002 BBB V C 01:00:00:00 01:00:02:00 01:00:02:00 01:00:04:00\n", Some("edl"), "x", None, &o).unwrap();
    assert_eq!(e.sequences[0].duration(), 120);
    assert!(e.notes.iter().any(|n| n.contains("drop-frame")));
}

#[test]
fn edl_keeps_reversed_dissolves_and_fades_to_black() {
    let mut r = clip(0, 0, 55, 200);
    r.reverse = true;
    let mut b = clip(1, 45, 100, 400);
    b.fade_in = 10;
    b.fade_out = 12;
    let e = edit(vec![seq("S", vec![vec![r, b]])], vec![linked("a.mov", 1920, 1080, false), linked("b.mov", 1920, 1080, false)]);
    let text = write::edl(&e, &e.sequences[0], 0, "S");
    let back = read::read_bytes(text.as_bytes(), Some("edl"), "S", None, &ReadOptions { rate: Some(FrameRate::FPS_24), size: None }).unwrap();
    let c: Vec<_> = back.sequences[0].clips().map(|(_, c)| (c.rec_in, c.rec_out, c.src_tc.unwrap() - 86400, c.fade_in, c.fade_out, c.reverse)).collect();
    assert_eq!(c, [(0, 55, 200, 0, 0, true), (45, 100, 400, 10, 12, false)], "{text}");
}

fn with_files(tag: &str, files: &[String], check: impl Fn(&std::path::Path)) {
    let dir = std::env::temp_dir().join(format!("vcm-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    files.iter().for_each(|f| std::fs::write(dir.join(f), "").unwrap());
    check(&dir);
    std::fs::remove_dir_all(&dir).unwrap();
}
fn plain(_: &str) -> Result<Probe> {
    Ok(Probe { width: 1920, height: 1080, rate: Some(FrameRate::FPS_24), frames: Some(1), ..Default::default() })
}

#[test]
fn a_numbered_still_is_that_still() {
    with_files("still", &["IMG_1001.png", "IMG_1002.png", "IMG_1003.png"].map(String::from), |dir| {
        let one = |still| edit(vec![seq("S", vec![vec![clip(0, 0, 50, 0)]])], vec![media("IMG_1003.png", still)]);
        let mut e = one(true);
        link::link(&mut e, dir, &plain).unwrap();
        let l = e.media[0].link.as_ref().unwrap();
        assert!(l.path.ends_with("IMG_1003.png") && !l.sequence);
        // Nothing says it is a still, and three files cannot fill 50 frames: ask.
        let mut e = one(false);
        assert_eq!(link::link(&mut e, dir, &plain).unwrap().ambiguous.len(), 1);
        assert!(e.media[0].link.is_none());
    });
}

#[test]
fn a_sequence_delivered_with_handles_is_lined_up_by_number() {
    let files: Vec<String> = (1001..1061).map(|n| format!("E005_comp.{n}.png")).collect();
    with_files("seq", &files, |dir| {
        let mut m = media("E005_comp.1011.png", false);
        m.start_tc = None;
        let mut e = edit(vec![seq("S", vec![vec![clip(0, 0, 20, 5)]])], vec![m]);
        let r = link::link(&mut e, dir, &plain).unwrap();
        assert_eq!(frame(&e, &e.sequences[0].tracks[0].clips[0], 0), 15, "{r:?}");
        assert!(e.media[0].link.as_ref().unwrap().sequence && !r.notes.is_empty());
    });
}

#[test]
fn a_longer_name_is_not_a_match() {
    with_files("prefix", &["scene_01_old_grade.mov".into()], |dir| {
        let mut e = edit(vec![seq("S", vec![vec![clip(0, 0, 20, 5)]])], vec![media("scene_01.mov", false)]);
        assert_eq!(link::link(&mut e, dir, &plain).unwrap().missing, ["scene_01.mov"]);
    });
}

#[test]
fn source_timecode_of_a_double_rate_file_is_counted_not_timed() {
    with_files("double", &["hs.mov".into()], |dir| {
        let r = FrameRate::FPS_29_97;
        let mut e = read::read_bytes(b"TITLE: x\n001 AX V C 01:00:10:00 01:00:12:00 01:00:00:00 01:00:02:00\n* FROM CLIP NAME: hs.mov\n", Some("edl"), "x", None, &ReadOptions { rate: Some(r), size: None }).unwrap();
        let probe = |_: &str| Ok(Probe { width: 1920, height: 1080, rate: Some(FrameRate::FPS_59_94), frames: Some(5000), start_tc: Some(3600 * 60), audio: false, alpha: false, ..Default::default() });
        link::link(&mut e, dir, &probe).unwrap();
        assert_eq!(FrameRate::FPS_59_94.frame_at(e.sequences[0].tracks[0].clips[0].src_in.unwrap()), 600);
    });
}

#[test]
fn trouble_inside_a_nest_is_flagged() {
    let mut inner = clip(0, 0, 50, 0);
    inner.effects.push("Ultra Key".into());
    inner.ramp = true;
    let e = edit(vec![seq("S", vec![vec![clip(1, 0, 50, 0)]]), seq("N", vec![vec![inner]])], vec![media("a.mov", false), Media::new(MediaKind::Nested(1), "Nest")]);
    let flags = preflight::check(&e, 0, App::Ae);
    assert_eq!(flags.iter().filter(|f| f.level == preflight::Level::Risky && f.clip == "c1 > c0").count(), 2, "{flags:?}");
}

#[test]
fn a_rate_as_people_write_it_is_the_exact_one() {
    for (typed, base) in [(23.98, 24), (23.976, 24), (23.97, 24), (29.97, 30), (47.95, 48), (47.952, 48), (59.94, 60), (119.88, 120)] {
        assert_eq!(job::typed_rate(typed).as_f64(), base as f64 * 1000.0 / 1001.0, "{typed}");
    }
    for whole in [5.0, 10.0, 12.0, 24.0, 25.0, 30.0, 48.0, 50.0, 60.0, 120.0] {
        assert_eq!(job::typed_rate(whole).as_f64(), whole);
    }
}

#[test]
fn the_window_and_the_command_line_get_the_same_facts() {
    let dir = std::env::temp_dir().join(format!("vcm-job-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("cut 1.edl");
    std::fs::write(&file, "TITLE: x\n001 AAA V C 01:00:00:00 01:00:02:00 01:00:00:00 01:00:02:00\n002 BBB V C 01:00:00:00 01:00:02:00 01:00:02:00 01:00:03:00\nM2 BBB 048.0 01:00:00:00\n").unwrap();
    let mut j = job::Job::open(&[file.clone()], ReadOptions::default()).unwrap();
    let v = j.view();
    assert!(v.rate_guessed && v.rate_silent && v.size_silent);
    j.set_known(ReadOptions { rate: Some(FrameRate::FPS_24), size: None }, &|_, _| true).unwrap();
    let v = j.view();
    assert!(!v.rate_guessed && v.rate_silent, "answered, and still open to a change");
    // Each answer keeps the other.
    j.set_known(ReadOptions { rate: None, size: Some((640, 360)) }, &|_, _| true).unwrap();
    assert_eq!((j.view().size.as_str(), j.view().fps.as_str()), ("640x360", v.fps.as_str()));
    assert_eq!(v.tracks[0].iter().map(|c| (c.from, c.to, c.state)).collect::<Vec<_>>(), [(0, 48, "ok"), (48, 72, "change")]);
    assert!(j.set_sequence(4).is_err());
    let stop = |_: i64, _: i64| false;
    // Offline: a package without movies, and nothing is ever overwritten.
    let a = j.write_prep(&dir.join("o"), &[0], &Default::default(), &stop).unwrap();
    let b = j.write_prep(&dir.join("o"), &[0], &Default::default(), &stop).unwrap();
    assert!(a.dir.ends_with("v001") && b.dir.ends_with("v002") && a.dir.join("cut_1_v001_V1.edl").exists());
    assert!(j.write_ae(&dir.join("o"), &[0], false).unwrap().file.exists());
    assert_eq!(std::fs::read(dir.join("o/_received/cut 1.edl")).unwrap(), std::fs::read(&file).unwrap());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn several_lists_and_sequences_go_out_together() {
    let dir = std::env::temp_dir().join(format!("vcm-many-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let list = |n: &str, len: &str| {
        let p = dir.join(format!("{n}.edl"));
        std::fs::write(&p, format!("TITLE: {n}\n001 AAA V C 01:00:00:00 01:00:0{len}:00 01:00:00:00 01:00:0{len}:00\n")).unwrap();
        p
    };
    let known = ReadOptions { rate: Some(FrameRate::FPS_24), size: None };
    let mut j = job::Job::open(&[list("Reel_1", "2"), list("Reel_2", "3")], known).unwrap();
    assert_eq!(j.main_sequences(), [0, 1]);
    assert_eq!(j.edit.sequences.iter().map(|s| s.clips().map(|(_, c)| c.media).collect::<Vec<_>>()).collect::<Vec<_>>(), [[0], [1]]);
    j.set_sequence(1).unwrap();
    assert_eq!((j.view().frames, j.view().file.as_str(), j.view().sequences[1].file.as_str()), (72, "2 edits", "Reel_2.edl"));
    let go = |_: i64, _: i64| true;
    let p = j.write_prep(&dir.join("o"), &[0, 1], &Default::default(), &go).unwrap();
    assert!(p.dir.join("Reel_1/Reel_1_v001_V1.edl").exists() && p.dir.join("Reel_2/Reel_2_v001_shots.csv").exists());
    let a = std::fs::read_to_string(j.write_ae(&dir.join("o"), &[0, 1], false).unwrap().file).unwrap();
    assert!(a.contains("\"name\":\"Reel_1\"") && a.contains("\"name\":\"Reel_2\""));
    assert!(j.write_ae(&dir.join("o"), &[], false).is_err() && j.write_ae(&dir.join("o"), &[7], false).is_err());
    assert!(dir.join("o/_received/Reel_1.edl").exists() && dir.join("o/_received/Reel_2.edl").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn relinking_to_a_trimmed_copy_takes_the_animated_move_along() {
    with_files("moved", &["b.mov".into()], |dir| {
        let mut c = clip(0, 0, 10, 100);
        c.motion.scale = Some(Anim { value: [100.0; 2], keys: vec![(FrameRate::FPS_24.tick_of(100), [100.0; 2]), (FrameRate::FPS_24.tick_of(109), [120.0; 2])], eased: false });
        let mut e = edit(vec![seq("S", vec![vec![c]])], vec![media("b.mov", false)]);
        let probe = |_: &str| Ok(Probe { width: 1920, height: 1080, rate: Some(FrameRate::FPS_24), frames: Some(500), start_tc: Some(86460), ..Default::default() });
        link::link(&mut e, dir, &probe).unwrap();
        let c = &e.sequences[0].tracks[0].clips[0];
        assert_eq!(frame(&e, c, 0), 40);
        assert_eq!(FrameRate::FPS_24.frame_at(c.motion.scale.as_ref().unwrap().keys[0].0), 40);
    });
}

/// A comp has glows, dust and mattes over the shots. They do not hide the cuts under them.
#[test]
fn the_movie_check_sees_the_cuts_under_see_through_layers() {
    let mut glow = clip(4, 0, 90, 0);
    glow.motion.blend = Some("screen".into());
    let mut dust = clip(5, 40, 60, 0);
    dust.motion.blend = Some("screen".into());
    let mut matte = clip(6, 0, 90, 0);
    matte.effects = vec!["Track matte".into()];
    let mut haze = clip(7, 0, 90, 0);
    haze.motion.opacity = Some(Anim { value: [40.0, 40.0], keys: vec![], eased: false });
    let mut title = media("title", true);
    title.kind = MediaKind::Generator("Text".into());
    let files = ["a", "b", "c", "cover", "glow", "dust", "matte", "haze"].iter().map(|n| media(n, false)).chain([title]).collect();
    // V2 holds a solid shot over the cut at 70, so that cut cannot show.
    let s = seq("comp", vec![vec![clip(0, 0, 20, 0), clip(1, 20, 70, 0), clip(2, 70, 90, 0)], vec![clip(3, 65, 80, 0)], vec![glow], vec![dust], vec![matte], vec![haze], vec![clip(8, 0, 90, 0)]]);
    let e = edit(vec![s], files);
    // The movie: another picture at 20, 65 and 80, the dust coming on at 40, and a jump at 50 nothing explains.
    let picture = |n: u32| -> Vec<u8> { (0..64 * 36u32).map(|i| ((i * (n * 37 + 11) + n * 91) % 251) as u8).collect() };
    let movie: Vec<Vec<u8>> = (0..90).map(|f| picture([20, 40, 50, 65, 80].iter().filter(|c| **c <= f).count() as u32)).collect();
    let r = refcheck::compare(&e, &e.sequences[0], &movie, None);
    assert_eq!(r.cuts.iter().map(|c| (c.frame, c.state.clone())).collect::<Vec<_>>(), [20, 65, 80].map(|f| (f, refcheck::CutState::Ok)));
    assert_eq!((r.layers, r.extra), (vec![40], vec![50]));
}

/// The movie cuts one frame early and the new shot moves fast: the movement must not pass as the cut.
#[test]
fn fast_action_on_the_cut_does_not_hide_a_cut_that_is_one_frame_off() {
    let e = edit(vec![seq("s", vec![vec![clip(0, 0, 20, 0), clip(1, 20, 40, 0)]])], vec![media("a", false), media("b", false)]);
    let picture = |n: u32, size: u32| -> Vec<u8> { (0..64 * 36u32).map(|i| (((i * (n * 37 + 11) + n * 91) % 251) / size) as u8).collect() };
    let compare = |m: Vec<Vec<u8>>| {
        let r = refcheck::compare(&e, &e.sequences[0], &m, None);
        (r.cuts[0].state.clone(), r.extra)
    };
    // Every frame of the new shot is another faint picture.
    let action = |cut: u32| (0..40).map(|f| if f < cut { picture(0, 1) } else { picture(f, 8) }).collect();
    assert_eq!(compare(action(19)), (refcheck::CutState::Off(-1), vec![]));
    assert_eq!(compare(action(20)), (refcheck::CutState::Ok, vec![]));
    // The cut is right, and a brighter jump follows it inside the new shot.
    let flash = (0..40).map(|f| if f < 20 { picture(0, 8) } else if f < 21 { picture(1, 8) } else { picture(2, 1) }).collect();
    assert_eq!(compare(flash), (refcheck::CutState::Ok, vec![21]));
}

/// Pictures in a numbered sequence are found by their number, whichever one a shot starts on.
#[test]
fn an_image_sequence_starts_on_the_picture_asked_for() {
    let dir = std::env::temp_dir().join(format!("vcm-numbers-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for n in 0..24u8 {
        // An uncompressed grey TGA, 8 x 8, whose shade is its place in the sequence.
        let mut tga = vec![0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 8, 0, 8, 0, 8, 0];
        tga.extend([n * 10; 64]);
        std::fs::write(dir.join(format!("p.{}.tga", 1001 + n as u32)), tga).unwrap();
    }
    let first = dir.join("p.1001.tga").to_string_lossy().into_owned();
    let mut got = Vec::new();
    for rate in [FrameRate::FPS_24, FrameRate::FPS_23_976, FrameRate::FPS_25] {
        for from in 0..23i64 {
            let mut buf = Vec::new();
            let mut frames = media::Frames::open(&first, true, rate, from, "format=gray", "gray", 64).unwrap();
            for next in 0..2 {
                assert!(frames.next(&mut buf));
                got.push(buf[0] as i64 - (from + next) * 10);
            }
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(got.iter().all(|d| *d == 0), "{got:?}");
}

/// Renders often exist only for the frames an edit uses. The numbers still say where each picture belongs.
#[test]
fn pictures_missing_from_a_sequence_keep_their_place() {
    let dir = std::env::temp_dir().join(format!("vcm-holes-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // 1000 to 1009, then 1020 to 1029.
    for n in (0..10u8).chain(20..30) {
        let mut tga = vec![0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 8, 0, 8, 0, 8, 0];
        tga.extend([n * 8; 64]);
        std::fs::write(dir.join(format!("p.{}.tga", 1000 + n as u32)), tga).unwrap();
    }
    let mut m = media("p.1000.tga", false);
    (m.start_tc, m.sequence) = (None, true);
    let mut e = edit(vec![seq("S", vec![vec![clip(0, 0, 4, 22), clip(0, 4, 10, 7), clip(0, 10, 14, 26)]])], vec![m]);
    let r = link::link(&mut e, &dir, &|_| Ok(Probe { width: 8, height: 8, ..Default::default() })).unwrap();
    let l = e.media[0].link.clone().unwrap();
    let read = |from: i64, n: usize| {
        let mut f = media::Frames::open(&l.path, true, FrameRate::FPS_24, from, "format=gray", "gray", 64).unwrap();
        let mut buf = Vec::new();
        (0..n).map(|_| f.next(&mut buf).then(|| buf[0] as i64 / 8)).collect::<Vec<_>>()
    };
    let (after, over, end) = (read(22, 2), read(8, 14), read(28, 3));
    let handles: Vec<_> = e.sequences[0].clips().map(|(_, c)| export::range(&e, &e.sequences[0], c, 8).map(|r| (r.first, r.head, r.tail))).collect();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!((r.ambiguous.len(), l.probe.frames), (0, Some(30)));
    assert_eq!(r.notes, ["p.1000.tga: 1 shot(s) use 3 picture(s) missing from this sequence, black in movies: 1010-1012"]);
    assert_eq!(after, [Some(22), Some(23)]);
    assert_eq!(over, [8, 9, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 20, 21].map(Some));
    assert_eq!(end, [Some(28), Some(29), None]);
    assert_eq!(handles, [Some((20, 2, 4)), Some((0, 7, 0)), Some((20, 6, 0))]);
}

/// CG renders have transparency and still fill the picture: their cuts are checked where the movie shows them.
#[test]
fn cuts_between_renders_with_transparency_are_checked() {
    let files = vec![linked("a", 64, 36, true), linked("b", 64, 36, true), linked("c", 64, 36, true), linked("logo", 64, 36, true)];
    let e = edit(vec![seq("s", vec![vec![clip(0, 0, 20, 0), clip(1, 20, 40, 0), clip(2, 40, 60, 0)], vec![clip(3, 50, 55, 0)]])], files);
    let picture = |n: u32| -> Vec<u8> { (0..64 * 36u32).map(|i| ((i * (n * 37 + 11) + n * 91) % 251) as u8).collect() };
    // The second cut comes one frame early; the small logo changes nothing much.
    let movie: Vec<Vec<u8>> = (0..60).map(|f| picture(if f < 20 { 0 } else if f < 39 { 1 } else { 2 })).collect();
    let r = refcheck::compare(&e, &e.sequences[0], &movie, None);
    assert_eq!(r.cuts.iter().map(|c| (c.frame, c.state.clone())).collect::<Vec<_>>(), [(20, refcheck::CutState::Ok), (40, refcheck::CutState::Off(-1))]);
    assert!(r.extra.is_empty() && r.layers.is_empty());
}
