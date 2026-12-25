use std::path::Path;
use vcm_core::*;

fn sample(name: &str) -> Result<Edit> {
    read_edit(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/otio").join(name), &ReadOptions::default())
}
fn text(ext: &str, body: &str, opts: &ReadOptions) -> Edit {
    read::read_bytes(body.as_bytes(), Some(ext), "t", None, opts).unwrap()
}
fn ranges(e: &Edit) -> Vec<(i64, i64)> {
    e.sequences[0].clips().map(|(_, c)| (c.rec_in, c.rec_out)).collect()
}

#[test]
fn edl_cuts_land_on_their_record_frames() {
    let e = text("edl", "TITLE: X\nFCM: NON-DROP FRAME\n001 A001 V C 01:00:00:00 01:00:02:00 01:00:00:00 01:00:02:00\n* FROM CLIP NAME: a.mov\n002 B001 V C 10:00:05:12 10:00:06:12 01:00:02:00 01:00:03:00\n* FROM CLIP NAME: b.mov\n", &ReadOptions { rate: Some(FrameRate::FPS_25), size: Some((3840, 2160)) });
    assert_eq!(ranges(&e), [(0, 50), (50, 75)]);
    let s = &e.sequences[0];
    assert_eq!((s.name.as_str(), s.width, s.start_tc, s.tc(50).as_str()), ("X", 3840, 90000, "01:00:02:00"));
    assert_eq!(s.tracks[0].clips[1].src_tc, Some(10 * 3600 * 25 + 5 * 25 + 12));
    assert!(!e.rate_guessed && !e.size_guessed);
}

#[test]
fn edl_without_a_rate_says_so() {
    assert!(sample("premiere_example.edl").unwrap().rate_guessed);
}

#[test]
fn edl_dissolve_overlaps_both_shots() {
    let e = sample("dissolve_test.edl").unwrap();
    // The outgoing shot runs 10 frames under the incoming one.
    assert_eq!(ranges(&e), [(0, 19), (9, 19), (19, 20)]);
    let c = &e.sequences[0].tracks[0].clips;
    assert_eq!((c[1].fade_in, c[1].name.as_str(), c[0].name.as_str()), (10, "clip_B", "clip_A"));
}

#[test]
fn edl_speed_and_freeze() {
    let e = sample("speed_effects_small.edl").unwrap();
    let c: Vec<_> = e.sequences[0].clips().map(|x| x.1.clone()).collect();
    assert!(c[1].hold && c[2].hold && !c[3].hold);
    assert!((c[4].speed - 47.6 / 24.0).abs() < 1e-9);
}

#[test]
fn edl_avid_path_is_kept() {
    let e = sample("avid_example.edl").unwrap();
    assert_eq!(e.media[0].path.as_deref(), Some("S:\\path\\to\\ZZ100_501.take_1.0001.exr"));
}

const XML: &str = r#"<?xml version="1.0"?><!DOCTYPE xmeml><xmeml version="4"><sequence id="s"><name>Cut "é"</name><duration>100</duration><rate><timebase>24</timebase><ntsc>FALSE</ntsc></rate>
<timecode><rate><timebase>24</timebase><ntsc>FALSE</ntsc></rate><string>01:00:00:00</string><frame>86400</frame></timecode>
<media><video><format><samplecharacteristics><width>1920</width><height>1080</height></samplecharacteristics></format><track>
<clipitem id="a"><name>A</name><rate><timebase>24</timebase><ntsc>FALSE</ntsc></rate><start>0</start><end>-1</end><in>10</in><out>60</out>
<file id="f1"><name>a.mov</name><pathurl>file://localhost/D%3a/foot/a.mov</pathurl><rate><timebase>24</timebase><ntsc>FALSE</ntsc></rate><duration>200</duration><timecode><rate><timebase>24</timebase><ntsc>FALSE</ntsc></rate><frame>1000</frame></timecode><media><video><samplecharacteristics><width>1920</width><height>1080</height></samplecharacteristics></video></media></file>
<filter><effect><name>Magic Glow</name><effectid>com.vendor.glow</effectid><effecttype>filter</effecttype><mediatype>video</mediatype></effect></filter></clipitem>
<transitionitem><start>40</start><end>50</end><alignment>center</alignment><effect><name>Cross Dissolve</name><effectid>Cross Dissolve</effectid><effecttype>transition</effecttype><mediatype>video</mediatype></effect></transitionitem>
<clipitem id="b"><name>B</name><rate><timebase>24</timebase><ntsc>FALSE</ntsc></rate><start>-1</start><end>100</end><in>20</in><out>80</out>
<file id="f2"><name>b.mov</name><pathurl>file://localhost/D%3a/foot/b.mov</pathurl><rate><timebase>24</timebase><ntsc>FALSE</ntsc></rate><duration>200</duration><media><video><samplecharacteristics><width>1920</width><height>1080</height></samplecharacteristics></video></media></file>
<filter><effect><name>Time Remap</name><effectid>timeremap</effectid><effecttype>motion</effecttype><mediatype>video</mediatype><parameter><parameterid>variablespeed</parameterid><value>1</value></parameter><parameter><parameterid>speed</parameterid><value>150</value></parameter></effect></filter></clipitem>
</track></video></media></sequence></xmeml>"#;

#[test]
fn xml_keeps_effects_ramps_and_dissolves_on_their_shot() {
    let e = text("xml", XML, &ReadOptions::default());
    let c = &e.sequences[0].tracks[0].clips;
    assert_eq!(ranges(&e), [(0, 50), (40, 100)]);
    assert_eq!((c[0].cut, c[1].cut, c[1].fade_in), (0, 45, 10));
    assert_eq!(c[0].effects, ["Magic Glow"]);
    assert!(c[1].ramp && !c[0].ramp);
    assert_eq!(c[0].src_tc, Some(1010));
    assert_eq!(e.sequences[0].name, "Cut \"é\"");
    assert_eq!(file_name(e.media[0].path.as_deref().unwrap()), "a.mov");
}

#[test]
fn every_public_sample_opens_or_says_why_not() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/otio");
    let (mut ok, mut failed) = (0, Vec::new());
    for f in std::fs::read_dir(dir).unwrap() {
        let p = f.unwrap().path();
        if p.file_name().unwrap() == "README" {
            continue;
        }
        match read_edit(&p, &ReadOptions::default()) {
            Ok(e) => {
                ok += 1;
                for s in &e.sequences {
                    println!("{} | {} | {} tracks {} clips {} frames | {:?}", p.file_name().unwrap().to_string_lossy(), s.name, s.tracks.len(), s.clips().count(), s.duration(), e.notes);
                    for t in &s.tracks {
                        for w in t.clips.windows(2) {
                            assert!(w[0].rec_out - w[1].fade_in <= w[1].rec_in, "{}: clips overlap without a dissolve: {:?} {:?}", p.display(), w[0], w[1]);
                        }
                    }
                }
            }
            Err(e) => failed.push(format!("{}: {e}", p.file_name().unwrap().to_string_lossy())),
        }
    }
    println!("opened {ok}; {failed:#?}");
    assert!(ok >= 30);
}
