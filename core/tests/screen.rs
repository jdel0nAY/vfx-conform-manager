//! The viewer's pictures: placement with plain colours, and every frame against the finished movie.
use std::sync::Arc;
use vcm_core::screen::{Image, Movie, OFFLINE, Screen};
use vcm_core::*;

const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

fn clip(media: usize, a: i64, b: i64) -> Clip {
    Clip { name: format!("c{media}"), reel: None, media, rec_in: a, rec_out: b, cut: a, fade_in: 0, fade_out: 0, transition: None, src_in: Some(Tick::ZERO), src_tc: None, speed: 1.0, reverse: false, hold: false, ramp: false, enabled: true, fit: false, motion: Motion::default(), effects: vec![], shot: None }
}
fn seq(name: &str, tracks: Vec<Vec<Clip>>) -> Sequence {
    Sequence { name: name.into(), rate: FrameRate::FPS_24, width: 200, height: 100, start_tc: 0, drop: false, tracks: tracks.into_iter().map(|clips| Track { enabled: true, clips }).collect(), audio_clips: 0, nested: false }
}
fn screen(sequences: Vec<Sequence>, kinds: Vec<MediaKind>) -> Screen {
    let media = kinds.into_iter().map(|k| Media::new(k, "m")).collect();
    Screen::new(Arc::new(Edit { sequences, media, ..Default::default() }), 0, None)
}
fn at(i: &Image, x: u32, y: u32) -> [u8; 3] {
    let p = ((y * i.width + x) * 4) as usize;
    i.rgba[p..p + 3].try_into().unwrap()
}
fn still(v: [f64; 2]) -> Option<Anim> {
    Some(Anim { value: v, keys: vec![], eased: false })
}

#[test]
fn a_layer_is_placed_scaled_and_turned_like_after_effects_does() {
    let mut c = clip(1, 0, 10);
    // Half size (100x50), centre at 150,50: covers x 100..200, y 25..75.
    c.motion.scale = still([50.0; 2]);
    c.motion.position = still([150.0, 50.0]);
    let mut s = screen(vec![seq("S", vec![vec![clip(0, 0, 20)], vec![c.clone()]])], vec![MediaKind::Color(RED), MediaKind::Color(BLUE)]);
    let i = s.edit(0, 200).unwrap();
    let (red, blue) = ([255, 0, 0], [0, 0, 255]);
    assert_eq!((i.width, i.height), (200, 100));
    assert_eq!([at(&i, 98, 50), at(&i, 101, 50), at(&i, 150, 23), at(&i, 150, 27), at(&i, 150, 77)], [red, blue, red, blue, red]);
    // A small viewer shows the same thing.
    let small = s.edit(0, 100).unwrap();
    assert_eq!([at(&small, 48, 25), at(&small, 51, 25)], [red, blue]);
    assert_eq!(at(&s.edit(10, 200).unwrap(), 150, 50), red);
    // A quarter turn: now 50 wide and 100 high around 150,50. Clockwise: its left edge points up.
    c.motion.rotation = still([90.0; 2]);
    c.motion.anchor = still([0.0, 50.0]);
    let i = screen(vec![seq("S", vec![vec![clip(0, 0, 20)], vec![c]])], vec![MediaKind::Color(RED), MediaKind::Color(BLUE)]).edit(0, 200).unwrap();
    assert_eq!([at(&i, 150, 48), at(&i, 150, 52), at(&i, 150, 98), at(&i, 123, 60), at(&i, 127, 60)], [red, blue, blue, red, blue]);
}

/// 0.8 over 0.4, worked out by hand; soft light as in the W3C compositing rules.
#[test]
fn blending_modes_mix_and_exports_keep_sixteen_bits() {
    let grey = |v: f32| MediaKind::Color([v, v, v, 1.0]);
    for (mode, want) in [("multiply", 0.32), ("screen", 0.88), ("add", 1.0), ("subtract", 0.0), ("darken", 0.4), ("lighten", 0.8), ("difference", 0.4), ("hardlight", 0.76), ("overlay", 0.64), ("softlight", 0.5395)] {
        let mut top = clip(1, 0, 10);
        top.motion.blend = Some(mode.into());
        let mut half = top.clone();
        (half.rec_in, half.rec_out, half.cut) = (10, 20, 10);
        half.motion.opacity = still([50.0; 2]);
        let mut s = screen(vec![seq("S", vec![vec![clip(0, 0, 20)], vec![top, half]])], vec![grey(0.4), grey(0.8)]);
        for (f, want) in [(0, want), (10, (want + 0.4) / 2.0)] {
            let (deep, small) = (s.full(f).unwrap(), s.edit(f, 200).unwrap());
            assert_eq!((deep.width, deep.height, deep.rgba[3]), (200, 100, 65535));
            assert!((f64::from(deep.rgba[0]) / 65535.0 - want).abs() < 0.0001, "{mode}: {}", f64::from(deep.rgba[0]) / 65535.0);
            assert!((f64::from(small.rgba[0]) / 255.0 - want).abs() < 0.006, "{mode}");
        }
    }
    // With nothing under it a layer shows as it is.
    let mut alone = clip(0, 0, 10);
    alone.motion.blend = Some("multiply".into());
    assert_eq!(at(&screen(vec![seq("S", vec![vec![alone]])], vec![grey(0.8)]).edit(0, 200).unwrap(), 9, 9), [204; 3]);
}

#[test]
fn moves_fades_nests_and_missing_files_show() {
    let mut moving = clip(1, 0, 11);
    let t = |f: i64| FrameRate::FPS_24.tick_of(f);
    moving.motion.position = Some(Anim { value: [0.0; 2], keys: vec![(t(0), [-100.0, 50.0]), (t(10), [100.0, 50.0])], eased: false });
    let mut fading = clip(1, 11, 21);
    fading.fade_in = 10;
    let nest = clip(2, 21, 30);
    let gone = clip(3, 30, 40);
    let mut s = screen(vec![seq("S", vec![vec![clip(0, 0, 21)], vec![moving, fading, nest, gone]]), seq("N", vec![vec![clip(1, 0, 4), clip(0, 4, 9)]])], vec![MediaKind::Color(RED), MediaKind::Color(BLUE), MediaKind::Nested(1), MediaKind::File]);
    let half = s.edit(5, 200).unwrap();
    assert_eq!([at(&half, 98, 50), at(&half, 102, 50)], [[0, 0, 255], [255, 0, 0]]);
    assert_eq!(at(&s.edit(16, 200).unwrap(), 50, 50), [128, 0, 128]);
    assert_eq!([at(&s.edit(24, 200).unwrap(), 9, 9), at(&s.edit(25, 200).unwrap(), 9, 9)], [[0, 0, 255], [255, 0, 0]]);
    assert_eq!(at(&s.edit(33, 200).unwrap(), 9, 9), OFFLINE[..3]);
    assert_eq!(at(&s.edit(45, 200).unwrap(), 9, 9), [0, 0, 0]);
}

/// Local files from `tests/end_to_end.sh`, which runs this: VCM_TRUTH=its work folder.
#[test]
#[ignore]
fn every_frame_matches_the_finished_movie() {
    let dir = std::env::var("VCM_TRUTH").unwrap();
    let mut job = job::Job::open(&[format!("{dir}/truth.edl").into()], ReadOptions { rate: Some(FrameRate::FPS_24), size: Some((640, 360)) }).unwrap();
    job.set_media(Some(format!("{dir}/media").as_ref())).unwrap();
    let path = format!("{dir}/out/Prep/v001/truth_v001_REF_clean.mp4");
    let probe = media::probe(&path).unwrap();
    let mut s = Screen::new(job.edit.clone(), 0, Some(Movie { path, probe, bars: Default::default(), offset: 0 }));
    let apart = |a: &Image, b: &Image| a.rgba.iter().zip(&b.rgba).map(|(x, y)| x.abs_diff(*y) as u64).sum::<u64>() as f64 / a.rgba.len() as f64;
    let movie: Vec<Image> = (0..240).map(|f| s.reference(f, 320).unwrap()).collect();
    // Forward, then jumping around. Every picture must be closest to its own frame of the movie, not to
    // the one before or after; frames the edit itself repeats are equally close.
    let (mut worst, mut sure) = (0.0f64, 0);
    for f in (0..240).chain((0..60).map(|i| i * 97 % 240)) {
        let a = s.edit(f, 320).unwrap();
        assert_eq!((a.width, a.height), (320, 180));
        assert!(s.reference(f, 320).unwrap() == movie[f as usize], "the movie shows another picture at {f} when jumping");
        let own = apart(&a, &movie[f as usize]);
        let near = [f - 1, f + 1].into_iter().filter_map(|n| movie.get(usize::try_from(n).ok()?)).map(|m| apart(&a, m)).fold(f64::MAX, f64::min);
        assert!(own <= near + 0.05, "frame {f}: {own:.2} from its own picture, {near:.2} from a neighbour");
        sure += (own + 0.3 < near) as i32;
        worst = worst.max(own);
    }
    assert!(sure > 200 && worst < 3.0, "{sure} clear of 300, worst {worst:.2}");
    println!("viewer: 300 pictures match their own movie frame, {sure} clearly closer than any neighbour, worst difference {worst:.2} of 255");
}
