//! An edit handed to Premiere or Resolve comes back the same, or the report has said what cannot.
use vcm_core::compare::compare;
use vcm_core::preflight::Level;
use vcm_core::*;

const FPS: FrameRate = FrameRate::FPS_24;

fn file(name: &str) -> Media {
    let mut m = Media::new(MediaKind::File, name);
    m.path = Some(format!("D:\\foot\\{name}"));
    (m.rate, m.size, m.duration, m.start_tc) = (Some(FPS), Some((3840, 2160)), Some(FPS.tick_of(1000)), Some(86400));
    m
}
fn clip(name: &str, media: usize, a: i64, b: i64, src: i64) -> Clip {
    Clip { name: name.into(), reel: None, media, rec_in: a, rec_out: b, cut: a, fade_in: 0, fade_out: 0, transition: None, src_in: Some(FPS.tick_of(src)), src_tc: None, speed: 1.0, reverse: false, hold: false, ramp: false, enabled: true, fit: false, motion: Motion::default(), effects: vec![], shot: None }
}
fn seq(name: &str, tracks: Vec<Vec<Clip>>) -> Sequence {
    Sequence { name: name.into(), rate: FPS, width: 1920, height: 1080, start_tc: 86400, drop: false, tracks: tracks.into_iter().map(|clips| Track { enabled: true, clips }).collect(), audio_clips: 0, nested: false }
}
fn still(v: [f64; 2]) -> Option<Anim> {
    Some(Anim { value: v, keys: vec![], eased: false })
}

/// Everything the XML has a place for, on one timeline.
fn full() -> Edit {
    let mut fit = clip("fit", 0, 0, 40, 100);
    fit.fit = true;
    let mut next = clip("next", 1, 30, 90, 200);
    (next.fade_in, next.cut) = (10, 35);
    let mut back = clip("back", 0, 90, 110, 300);
    back.reverse = true;
    let mut fast = clip("fast", 1, 110, 130, 300);
    fast.speed = 2.0;
    let mut freeze = clip("freeze", 0, 130, 150, 42);
    freeze.hold = true;
    let nest = clip("the nest", 2, 150, 200, 5);
    let mut off = clip("off", 1, 0, 20, 500);
    off.enabled = false;
    let mut glow = clip("glow", 0, 40, 80, 600);
    glow.motion.blend = Some("screen".into());
    glow.motion.opacity = still([60.0; 2]);
    glow.motion.rotation = still([12.0; 2]);
    glow.motion.position = still([800.0, 500.0]);
    glow.motion.scale = Some(Anim { value: [50.0; 2], keys: vec![(FPS.tick_of(600), [50.0; 2]), (FPS.tick_of(630), [80.0; 2])], eased: false });
    let color = clip("slate", 3, 200, 210, 0);
    let mut black = clip("black", 4, 210, 220, 0);
    black.fade_out = 5;
    let mut nest_media = Media::new(MediaKind::Nested(1), "some clip name");
    nest_media.duration = None;
    let mut outer = seq("Outer", vec![vec![fit, next, back, fast, freeze, nest, color, black], vec![off, glow], vec![clip("muted", 1, 10, 30, 0)]]);
    outer.tracks[2].enabled = false;
    let mut inner = seq("Inner", vec![vec![clip("in a", 0, 0, 20, 300), clip("in b", 1, 20, 60, 700)]]);
    inner.nested = true;
    Edit { sequences: vec![outer, inner], media: vec![file("a.mov"), file("b.mov"), nest_media, Media::new(MediaKind::Color([0.5, 0.25, 0.0, 1.0]), "slate"), Media::new(MediaKind::Black, "black")], ..Default::default() }
}
fn back(e: &Edit) -> Edit {
    let (xml, lost) = write::xml(e, &e.sequences[0], "Outer").unwrap();
    assert!(lost.is_empty(), "{lost:?}");
    read::read_bytes(xml.as_bytes(), Some("xml"), "Outer", None, &ReadOptions::default()).unwrap()
}

#[test]
fn the_xml_brings_the_whole_edit_back() {
    let e = full();
    let b = back(&e);
    assert_eq!(compare((&e, 0), (&b, 0)), Vec::<String>::new());
    assert_eq!(compare((&e, 1), (&b, 1)), Vec::<String>::new());
    // What is off stays there, still off.
    let s = &b.sequences[0];
    assert!(!s.tracks[2].enabled && s.tracks[2].clips.len() == 1);
    assert!(s.tracks[1].clips.iter().any(|c| c.name == "off" && !c.enabled));
}

/// Each change alone is named, and nothing else is.
#[test]
fn the_comparison_names_what_changed() {
    let e = full();
    let one = |change: fn(&mut Edit)| {
        let mut b = e.clone();
        change(&mut b);
        compare((&e, 0), (&b, 0))
    };
    for (change, word) in [
        ((|b| b.sequences[0].tracks[0].clips[2].src_in = Some(FPS.tick_of(301))) as fn(&mut Edit), "shows source frames 301 to 320, was 300 to 319"),
        (|b| b.sequences[0].tracks[0].clips[3].speed = 1.9, "plays at 190.00%, was 200.00%"),
        (|b| b.sequences[0].tracks[0].clips[6].rec_out = 209, "plays 01:00:08:08 to 01:00:08:17, was 01:00:08:08 to 01:00:08:18"),
        (|b| b.sequences[0].tracks[1].clips[1].motion.blend = None, "blending mode normal, was screen"),
        (|b| b.sequences[0].tracks[1].clips[1].motion.position = still([804.0, 500.0]), "position 804.0"),
        (|b| b.sequences[0].tracks[1].clips[1].enabled = false, "a.mov: missing"),
        (|b| b.sequences[0].tracks[1].clips[0].enabled = true, "b.mov: was not there"),
        (|b| b.sequences[0].tracks.swap(0, 1), "changed places"),
    ] {
        let d = one(change);
        assert!(d.iter().any(|d| d.contains(word)), "{word}: {d:?}");
        assert!(d.len() <= 2, "{d:?}");
    }
    assert!(one(|_| ()).is_empty());
}

/// Whatever the comparison finds after a trip through the XML was in the report beforehand.
#[test]
fn what_cannot_go_is_said_first_and_only_for_the_app_it_concerns() {
    let mut e = full();
    let c = &mut e.sequences[0].tracks[1].clips[1];
    c.motion.blend = Some("other".into());
    c.motion.scale = still([50.0, 70.0]);
    let b = back(&e);
    let d = compare((&e, 0), (&b, 0));
    assert_eq!(d.len(), 2, "{d:?}");
    let risky = |app| preflight::check(&e, 0, app).into_iter().filter(|f| f.level == Level::Risky).map(|f| f.what).collect::<Vec<_>>();
    for app in [App::Premiere, App::Resolve] {
        assert_eq!(risky(app), ["A blending mode with no equivalent", "Width and height are scaled apart"]);
    }
    assert_eq!(risky(App::Ae), ["A blending mode with no equivalent"]);
}

#[test]
fn a_handoff_folder_has_the_xml_the_checks_and_for_resolve_a_script() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("handoff-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let e = full();
    let from = dir.join("cut.xml");
    std::fs::write(&from, write::xml(&e, &e.sequences[0], "Outer").unwrap().0).unwrap();
    let job = job::Job::open(&[from], ReadOptions::default()).unwrap();
    let p = job.write_for(App::Premiere, &dir.join("out"), &[0], false).unwrap();
    assert_eq!(p.file, dir.join("out/Premiere/v001/cut_v001.xml"));
    let check = std::fs::read_to_string(dir.join("out/Premiere/v001/cut_v001_check.txt")).unwrap();
    assert!(check.contains("Check for Premiere:") && !check.contains("After Effects"), "{check}");
    let r = job.write_for(App::Resolve, &dir.join("out"), &[0], false).unwrap();
    let script = std::fs::read_to_string(&r.file).unwrap();
    assert!(r.file.ends_with("out/Resolve/v001/cut_v001_import.lua"));
    assert!(script.contains("fps = \"24\"") && script.contains("track = 1, from = 86400, frames = 35,"), "{script}");
    let again = job.write_for(App::Resolve, &dir.join("out"), &[0], false).unwrap();
    assert_eq!(again.version, "v002");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The numbers seen in the real applications on 27 December 2026: what Premiere 26.0 and Resolve 19.1
/// wrote for a clip at 200% and a backwards one, and the source frames they played.
#[test]
fn retimed_clips_count_like_premiere_and_resolve() {
    let item = |start: i64, i: i64, long: i64, speed: i64, back: &str| {
        format!("<clipitem><name>a.mov</name><duration>{long}</duration><rate><timebase>24</timebase><ntsc>FALSE</ntsc></rate><start>{start}</start><end>{}</end><in>{i}</in><out>{}</out><file id=\"f\"><name>a.mov</name><rate><timebase>24</timebase><ntsc>FALSE</ntsc></rate><duration>300</duration></file><filter><effect><name>Time Remap</name><effectid>timeremap</effectid><parameter><parameterid>speed</parameterid><value>{speed}</value></parameter><parameter><parameterid>reverse</parameterid><value>{back}</value></parameter></effect></filter></clipitem>", start + 24, i + 24)
    };
    let doc = format!("<?xml version=\"1.0\"?><xmeml version=\"4\"><sequence id=\"s\"><name>S</name><rate><timebase>24</timebase><ntsc>FALSE</ntsc></rate><media><video><track>{}{}{}</track></video></media></sequence></xmeml>", item(0, 60, 150, 200, "FALSE"), item(24, 120, 150, 200, "FALSE"), item(48, 100, 300, 100, "TRUE"));
    let e = read::read_bytes(doc.as_bytes(), Some("xml"), "S", None, &ReadOptions::default()).unwrap();
    let shown: Vec<(i64, i64)> = e.sequences[0].clips().map(|(_, c)| write::source_frames(&e, &e.sequences[0], c)).collect();
    assert_eq!(shown, [(120, 166), (240, 286), (176, 199)]);
    // And the same numbers go out again.
    let (xml, _) = write::xml(&e, &e.sequences[0], "S").unwrap();
    for (i, o) in [(60, 84), (120, 144), (100, 124)] {
        assert!(xml.contains(&format!("<in>{i}</in>")) && xml.contains(&format!("<out>{o}</out>")), "{i}: {xml}");
    }
}

/// Resolve lists a dissolve between clips that meet at the cut, but does not mix it.
#[test]
fn edges_under_a_dissolve_are_left_to_the_dissolve() {
    let (xml, _) = write::xml(&full(), &full().sequences[0], "Outer").unwrap();
    let flat = xml.split_whitespace().collect::<String>();
    // The dissolve runs from 30 to 40 with the cut at 35; source 100 plays at 0 and source 200 at 30.
    assert!(flat.contains("<start>0</start><end>-1</end><in>100</in><out>140</out>"), "{xml}");
    assert!(flat.contains("<start>-1</start><end>90</end><in>200</in><out>260</out>"), "{xml}");
}

/// Resolve opens a nest into its clips: the same cut list, unless one of them is not the same.
#[test]
fn an_opened_nest_is_the_same_edit() {
    let e = full();
    let mut b = e.clone();
    let nest = b.sequences[0].tracks[0].clips.iter().position(|c| c.name == "the nest").unwrap();
    // The nest plays 150 to 200 and starts on its frame 5.
    b.sequences[0].tracks[0].clips.splice(nest..=nest, [clip("in a", 0, 150, 165, 305), clip("in b", 1, 165, 200, 700)]);
    assert_eq!(compare((&e, 0), (&b, 0)), Vec::<String>::new());
    b.sequences[0].tracks[0].clips[nest].src_in = Some(FPS.tick_of(306));
    assert_eq!(compare((&e, 0), (&b, 0)).len(), 1);
    let flags = |app| preflight::check(&e, 0, app).iter().any(|f| f.what == "Nested sequence");
    assert!(flags(App::Resolve) && !flags(App::Premiere));
}

/// Premiere 26.0 and Resolve 19.1 import a speed of 0% as 100%, so they get a clip too slow to leave its frame. It must
/// read back as the freeze it was, its moves in place. A real dissolve says how far it goes.
#[test]
fn a_freeze_and_a_dissolve_are_spelled_out() {
    let mut e = full();
    let freeze = e.sequences[0].tracks[0].clips.iter_mut().find(|c| c.name == "freeze").unwrap();
    let key = |f: i64, v: f64| (FPS.tick_of(42 + f), [v, v]);
    freeze.motion.scale = Some(Anim { value: [50.0; 2], keys: vec![key(2, 50.0), key(18, 80.0)], eased: false });
    let (xml, _) = write::xml(&e, &e.sequences[0], "Outer").unwrap();
    assert!(!xml.contains("<name>speed</name><value>0</value>") && xml.split_whitespace().collect::<String>().contains("<in>4200</in><out>4220</out>"), "{xml}");
    assert_eq!(xml.matches("<endratio>1</endratio>").count(), xml.matches("</transitionitem>").count());
    let back = read::read_bytes(xml.as_bytes(), Some("xml"), "Outer", None, &ReadOptions::default()).unwrap();
    let c = back.sequences[0].clips().find(|(_, c)| c.name == "freeze").unwrap().1;
    assert!(c.hold);
    assert_eq!(compare((&e, 0), (&back, 0)).into_iter().filter(|d| d.contains("freeze") || d.contains("%")).collect::<Vec<_>>(), Vec::<String>::new());
    // However long the application says it is.
    let odd = xml.replace("<out>4220</out>", "<out>6200</out>");
    assert!(odd != xml);
    let back = read::read_bytes(odd.as_bytes(), Some("xml"), "Outer", None, &ReadOptions::default()).unwrap();
    assert!(back.sequences[0].clips().find(|(_, c)| c.name == "freeze").unwrap().1.hold);
}

/// What Premiere 26.0 wrote on 29 December 2026 for a clip at 50% that starts under a dissolve: `in` is
/// six source frames before the cut, though only three play there. It shows source 20 to 46.
#[test]
fn premieres_own_frames_under_a_dissolve() {
    let r = "<rate><timebase>24</timebase><ntsc>FALSE</ntsc></rate>";
    let clip = |start: i64, end: i64, i: i64, o: i64, long: i64, more: &str| format!("<clipitem><name>a.mov</name><duration>{long}</duration>{r}<start>{start}</start><end>{end}</end><in>{i}</in><out>{o}</out>{more}<file id=\"f\"><name>a.mov</name>{r}<duration>300</duration></file>");
    let half = "<filter><effect><name>Time Remap</name><effectid>timeremap</effectid><parameter><parameterid>speed</parameterid><value>50</value></parameter></effect></filter></clipitem>";
    let ticks = "<pproTicksIn>179928000000</pproTicksIn><pproTicksOut>497448000000</pproTicksOut>";
    let mix = format!("<transitionitem>{r}<start>394</start><end>406</end><alignment>center</alignment><effect><name>Cross Dissolve</name><effectid>Cross Dissolve</effectid><effecttype>transition</effecttype><mediatype>video</mediatype></effect></transitionitem>");
    for ticks in [ticks, ""] {
        let doc = format!("<?xml version=\"1.0\"?><xmeml version=\"5\"><sequence id=\"s\"><name>S</name>{r}<media><video><track>{}</clipitem>{mix}{}{half}</track></video></media></sequence></xmeml>", clip(240, -1, 120, 286, 300, ""), clip(-1, 448, 34, 94, 600, ticks));
        let e = read::read_bytes(doc.as_bytes(), Some("xml"), "S", None, &ReadOptions::default()).unwrap();
        let shown: Vec<(i64, i64)> = e.sequences[0].clips().map(|(_, c)| write::source_frames(&e, &e.sequences[0], c)).collect();
        assert_eq!(shown, [(120, 285), (20, 46)], "{ticks}");
    }
}
