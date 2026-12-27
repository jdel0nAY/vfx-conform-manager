//! Which frames a shot is written with; the movies themselves are counted in tests/end_to_end.sh.
use vcm_core::export::{Range, range};
use vcm_core::*;

#[test]
fn handles_stop_where_the_file_stops() {
    let fps = FrameRate::FPS_24;
    let file = |still| {
        let mut m = Media::new(MediaKind::File, "a.mov");
        m.still = still;
        m.link = Some(Linked { path: "/f/a.mov".into(), sequence: false, probe: Probe { width: 64, height: 36, rate: Some(fps), frames: Some(if still { 1 } else { 100 }), ..Default::default() } });
        m
    };
    let s = Sequence { name: "S".into(), rate: fps, width: 64, height: 36, start_tc: 0, drop: false, tracks: vec![], audio_clips: 0, nested: false };
    let e = Edit { sequences: vec![], media: vec![file(false), file(true), Media::new(MediaKind::Black, "black"), Media::new(MediaKind::File, "gone.mov")], ..Default::default() };
    let clip = |media: usize, src: i64, len: i64| Clip { name: "c".into(), reel: None, media, rec_in: 10, rec_out: 10 + len, cut: 10, fade_in: 0, fade_out: 0, transition: None, src_in: Some(fps.tick_of(src)), src_tc: None, speed: 1.0, reverse: false, hold: false, ramp: false, enabled: true, fit: false, motion: Motion::default(), effects: vec![], shot: None };
    let r = |first, frames, head, tail| Some(Range { first, frames, head, tail });
    assert_eq!(range(&e, &s, &clip(0, 20, 10), 8), r(12, 26, 8, 8));
    assert_eq!(range(&e, &s, &clip(0, 3, 10), 8), r(0, 21, 3, 8));
    assert_eq!(range(&e, &s, &clip(0, 85, 10), 8), r(77, 23, 8, 5));
    // The edit needs frames the file does not have.
    assert_eq!(range(&e, &s, &clip(0, 95, 10), 8), None);
    assert_eq!(range(&e, &s, &clip(1, 0, 10), 8), r(0, 10, 0, 0));
    assert_eq!((range(&e, &s, &clip(2, 0, 10), 8), range(&e, &s, &clip(3, 0, 10), 8)), (None, None));
    // Twice the speed uses twice the frames, a backwards one the same frames.
    let mut fast = clip(0, 20, 10);
    fast.speed = 2.0;
    assert_eq!(range(&e, &s, &fast, 0), r(20, 19, 0, 0));
    let mut back = clip(0, 20, 10);
    back.reverse = true;
    assert_eq!(range(&e, &s, &back, 5), r(15, 20, 5, 5));
}
