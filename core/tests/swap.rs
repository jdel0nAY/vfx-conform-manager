//! New shots over the edit: which file goes on which clip, and which of its frames.
use vcm_core::swap::{Choice, Render, choose, fit, put, sort_out};
use vcm_core::*;

const R: FrameRate = FrameRate::FPS_24;

fn plate(name: &str) -> Media {
    let mut m = Media::new(MediaKind::File, name);
    m.path = Some(format!("D:\\foot\\{name}"));
    m.link = Some(Linked { path: format!("/f/{name}"), sequence: false, probe: Probe { width: 1920, height: 1080, rate: Some(R), frames: Some(1000), start_tc: Some(90000), ..Default::default() } });
    m
}
/// 48 frames of the edit from frame 24, showing the file from frame 100 (timecode 90100).
fn clip(name: &str) -> Clip {
    Clip { name: name.into(), reel: None, media: 0, rec_in: 24, rec_out: 72, cut: 24, fade_in: 0, fade_out: 0, transition: None, src_in: Some(R.tick_of(100)), src_tc: None, speed: 1.0, reverse: false, hold: false, ramp: false, enabled: true, fit: false, motion: Motion::default(), effects: vec![], shot: None }
}
fn edit(clips: Vec<Clip>) -> Edit {
    let s = Sequence { name: "S".into(), rate: R, width: 1920, height: 1080, start_tc: 86400, drop: false, tracks: vec![Track { enabled: true, clips }], audio_clips: 0, nested: false };
    Edit { sequences: vec![s], media: vec![plate("A001C001_0412.mov")], ..Default::default() }
}
fn movie(name: &str, frames: i64, start_tc: Option<i64>) -> Render {
    Render::new(&format!("/r/{name}"), 0, Probe { width: 1920, height: 1080, rate: Some(R), frames: Some(frames), start_tc, ..Default::default() })
}
/// The file and its frame at the first and last frame of the shot.
fn shown(e: &Edit, r: &Render) -> (i64, i64, bool) {
    let (mut e, mut flags) = (e.clone(), vec![]);
    let f = fit(&e, 0, &e.sequences[0].tracks[0].clips[0], r, 8);
    put(&mut e, (0, 0, 0), r, &f, &mut flags);
    let c = &e.sequences[0].tracks[0].clips[0];
    assert_eq!(e.media[c.media].link.as_ref().unwrap().path, r.path);
    let at = |n| R.frame_at(c.source_at(n, R).unwrap());
    (at(c.rec_in), at(c.rec_out - 1), f.sure)
}
fn picked(name: &str, files: &[&str]) -> Vec<String> {
    let e = edit(vec![clip(name)]);
    let mut r: Vec<Render> = files.iter().map(|n| movie(n, 48, None)).collect();
    sort_out(&mut r);
    match choose(&e, 0, &e.sequences[0].tracks[0].clips[0], &r, 8) {
        Choice::Nothing => vec![],
        Choice::This(i) => vec![r[i].label.clone()],
        Choice::Ask(v) => v.iter().map(|i| r[*i].label.clone()).collect(),
    }
}

#[test]
fn a_shot_name_finds_its_newest_version_and_nothing_else() {
    let files = ["SH010_comp_v002.mov", "SH010_comp_v010.mov", "SH0100_comp_v011.mov", "SH010A_comp_v012.mov", "SH020_comp_v001.mov"];
    assert_eq!(picked("SH010", &files), ["SH010_comp_v010.mov"]);
    assert_eq!(picked("sh_010", &files), ["SH010_comp_v010.mov"]);
    // The way Prep names clips.
    assert_eq!(picked("SH_010 A001C001_0412.mov", &files), ["SH010_comp_v010.mov"]);
    assert_eq!(picked("SH030", &files), [""; 0]);
}

#[test]
fn two_files_that_fit_are_both_reported() {
    assert_eq!(picked("SH010", &["SH010_comp_v002.mov", "SH010_matte_v002.mov"]).len(), 2);
}

#[test]
fn a_grade_is_found_by_the_name_of_its_plate() {
    assert_eq!(picked("anything", &["A001C001_0412_graded.mov", "A001C002_0412_graded.mov"]), ["A001C001_0412_graded.mov"]);
}

#[test]
fn a_later_folder_goes_over_an_earlier_one() {
    let e = edit(vec![clip("SH010")]);
    let mut r = vec![movie("SH010_comp_v005.mov", 48, None), movie("SH010_grade_v001.mov", 48, None)];
    r[1].folder = 1;
    let c = &e.sequences[0].tracks[0].clips[0];
    assert_eq!(choose(&e, 0, c, &r, 8), Choice::This(1));
}

#[test]
fn pieces_of_one_plate_are_told_apart_by_timecode_or_left_alone() {
    let mut two = clip("x");
    (two.rec_in, two.rec_out, two.cut, two.src_in) = (72, 120, 72, Some(R.tick_of(500)));
    let e = edit(vec![clip("x"), two]);
    let c = &e.sequences[0].tracks[0].clips;
    let r = vec![movie("A001C001_0412_0001.mov", 64, Some(90092)), movie("A001C001_0412_0002.mov", 64, Some(90492))];
    assert_eq!((choose(&e, 0, &c[0], &r, 8), choose(&e, 0, &c[1], &r, 8)), (Choice::This(0), Choice::This(1)));
    // Without a timecode, one file cannot be both pieces: say so, do not pick.
    let r = vec![movie("A001C001_0412_a.mov", 64, None), movie("A001C001_0412_b.mov", 64, None)];
    assert_eq!(choose(&e, 0, &c[0], &r, 8), Choice::Ask(vec![0, 1]));
    assert_eq!(choose(&e, 0, &c[0], &r[..1], 8), Choice::Ask(vec![0]));
    // Two versions of the first piece say nothing about the second.
    let r = vec![movie("A001C001_0412_v001.mov", 64, Some(90092)), movie("A001C001_0412_v002.mov", 64, Some(90092))];
    assert_eq!((choose(&e, 0, &c[0], &r, 8), choose(&e, 0, &c[1], &r, 8)), (Choice::This(1), Choice::Nothing));
}

#[test]
fn frames_line_up() {
    let e = edit(vec![clip("SH010")]);
    // Source timecode, with uneven handles.
    assert_eq!(shown(&e, &movie("SH010.mov", 70, Some(90090))), (10, 57, true));
    // Record timecode: a piece of a graded timeline. The shot starts at 86424.
    assert_eq!(shown(&e, &movie("SH010.mov", 200, Some(86400))), (24, 71, true));
    // The whole plate, graded.
    assert_eq!(shown(&e, &movie("SH010.mov", 1000, None)), (100, 147, true));
    // Cut length exactly.
    assert_eq!(shown(&e, &movie("SH010.mov", 48, None)), (0, 47, true));
    // Handles by length: right place, but it is an assumption.
    assert_eq!(shown(&e, &movie("SH010.mov", 64, None)), (8, 55, false));
}

#[test]
fn a_timecode_every_file_shares_is_not_believed() {
    // 01:00:00:00 is what programs write when nobody set a timecode; it also covers the first shot.
    let mut c = clip("SH010");
    (c.rec_in, c.rec_out, c.cut) = (0, 48, 0);
    let e = edit(vec![c]);
    let mut r = vec![movie("SH010_v001.mov", 64, Some(86400)), movie("SH020_v001.mov", 90, Some(86400))];
    sort_out(&mut r);
    assert_eq!(shown(&e, &r[0]), (8, 55, false));
}

#[test]
fn a_render_with_the_speed_change_in_it_plays_normally() {
    let mut c = clip("SH010");
    c.speed = 2.0; // uses 96 plate frames for 48 in the cut
    let e = edit(vec![c]);
    assert_eq!(shown(&e, &movie("SH010.mov", 48, None)), (0, 47, true));
    assert_eq!(shown(&e, &movie("SH010.mov", 96, None)), (0, 94, true));
}

#[test]
fn a_file_too_short_or_uneven_is_flagged() {
    for n in [40, 49] {
        let e = edit(vec![clip("SH010")]);
        let r = movie("SH010.mov", n, None);
        let f = fit(&e, 0, &e.sequences[0].tracks[0].clips[0], &r, 8);
        let mut flags = vec![];
        put(&mut e.clone(), (0, 0, 0), &r, &f, &mut flags);
        assert!(!f.sure && flags.iter().any(|f| f.level == preflight::Level::Risky), "{n}: {flags:?}");
    }
}

#[test]
fn a_reposition_stays_on_the_same_frames_and_the_same_size() {
    let mut c = clip("SH010");
    let keys = vec![(R.tick_of(100), [960.0, 540.0]), (R.tick_of(147), [1100.0, 540.0])];
    c.motion.position = Some(Anim { value: [960.0, 540.0], keys, eased: false });
    let mut e = edit(vec![c]);
    let mut r = movie("SH010.mov", 64, None);
    (r.probe.width, r.probe.height) = (3840, 2160);
    let f = fit(&e, 0, &e.sequences[0].tracks[0].clips[0], &r, 8);
    put(&mut e, (0, 0, 0), &r, &f, &mut vec![]);
    let m = &e.sequences[0].tracks[0].clips[0].motion;
    assert_eq!(m.position.as_ref().unwrap().keys.iter().map(|k| R.frame_at(k.0)).collect::<Vec<_>>(), [8, 55]);
    assert_eq!(m.scale.as_ref().unwrap().value, [50.0, 50.0]);
}
