//! EXR files with several parts and named layers, as Blender writes them. The files are made here.
use std::path::{Path, PathBuf};
use std::sync::Arc;
use vcm_core::media::{Frames, probe};
use vcm_core::screen::Screen;
use vcm_core::{FrameRate, exr, link, model::*};

const W: usize = 8;
const H: usize = 4;

fn attribute(out: &mut Vec<u8>, name: &str, kind: &str, value: &[u8]) {
    out.extend(name.bytes().chain([0]).chain(kind.bytes()).chain([0]));
    out.extend((value.len() as u32).to_le_bytes());
    out.extend(value);
}
/// One value for each channel, uncompressed 32-bit floats. Several parts, or one with the flag for several.
fn write(path: &Path, parts: &[&[(&str, f32)]]) {
    let mut out = vec![0x76, 0x2f, 0x31, 0x01, 2, 0x10, 0, 0];
    let window: Vec<u8> = [0, 0, W as i32 - 1, H as i32 - 1].iter().flat_map(|v| v.to_le_bytes()).collect();
    for (n, part) in parts.iter().enumerate() {
        let mut list = Vec::new();
        for (name, _) in *part {
            list.extend(name.bytes().chain([0]));
            list.extend([2u32, 0, 1, 1].iter().flat_map(|v| v.to_le_bytes()));
        }
        list.push(0);
        attribute(&mut out, "channels", "chlist", &list);
        attribute(&mut out, "compression", "compression", &[0]);
        attribute(&mut out, "dataWindow", "box2i", &window);
        attribute(&mut out, "displayWindow", "box2i", &window);
        attribute(&mut out, "lineOrder", "lineOrder", &[0]);
        attribute(&mut out, "pixelAspectRatio", "float", &1f32.to_le_bytes());
        attribute(&mut out, "screenWindowCenter", "v2f", &[0; 8]);
        attribute(&mut out, "screenWindowWidth", "float", &1f32.to_le_bytes());
        attribute(&mut out, "name", "string", format!("part{n}").as_bytes());
        attribute(&mut out, "type", "string", b"scanlineimage");
        attribute(&mut out, "chunkCount", "int", &(H as i32).to_le_bytes());
        out.push(0);
    }
    out.push(0);
    let mut table = out.len();
    out.resize(table + 8 * H * parts.len(), 0);
    for (n, part) in parts.iter().enumerate() {
        for y in 0..H {
            let at = out.len() as u64;
            out[table..table + 8].copy_from_slice(&at.to_le_bytes());
            table += 8;
            out.extend([n as i32, y as i32, (part.len() * W * 4) as i32].iter().flat_map(|v| v.to_le_bytes()));
            part.iter().for_each(|c| out.extend(c.1.to_le_bytes().repeat(W)));
        }
    }
    std::fs::write(path, out).unwrap();
}
fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vcm-exr-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
fn rgba(path: &str, sequence: bool, from: i64, n: usize) -> Vec<Option<Vec<u8>>> {
    let mut f = Frames::open(path, sequence, FrameRate::FPS_24, from, "format=rgba", "rgba", W * H * 4).unwrap();
    let mut buf = Vec::new();
    (0..n).map(|_| f.next(&mut buf).then(|| buf[..4].to_vec())).collect()
}

#[test]
fn the_beauty_of_a_layered_file_is_read() {
    let dir = folder("layers");
    // Channels come in the order of their names. The first part is only data.
    let file = |n: u32, v: f32| {
        let data: &[(&str, f32)] = &[("ViewLayer.Crypto00.B", 9.0), ("ViewLayer.Crypto00.G", 9.0), ("ViewLayer.Crypto00.R", 9.0), ("Z", 5.0)];
        let beauty: &[(&str, f32)] = &[("ViewLayer.Combined.A", 1.0), ("ViewLayer.Combined.B", 0.0), ("ViewLayer.Combined.G", 1.0), ("ViewLayer.Combined.R", v), ("ViewLayer.Depth.Z", 7.0)];
        write(&dir.join(format!("a.{n:04}.exr")), &[data, beauty]);
    };
    (1..=3).for_each(|n| file(n, if n == 2 { 1.0 } else { 0.0 }));
    // One number is missing.
    file(5, 1.0);
    let first = dir.join("a.0001.exr").to_string_lossy().into_owned();
    let p = probe(&first).unwrap();
    let (all, from, one) = (rgba(&first, true, 0, 6), rgba(&first, true, 1, 1), rgba(&dir.join("a.0002.exr").to_string_lossy(), false, 0, 2));
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!((p.width, p.height, p.alpha, p.layer.as_str(), p.frames), (8, 4, true, "ViewLayer.Combined", Some(1)));
    let (green, yellow) = (Some(vec![0, 255, 0, 255]), Some(vec![255, 255, 0, 255]));
    assert_eq!(all, [green.clone(), yellow.clone(), green, Some(vec![0; 4]), yellow.clone(), None]);
    assert_eq!((from, one), (vec![yellow.clone()], vec![yellow, None]));
}

#[test]
fn the_finished_comp_comes_before_the_beauty_and_plain_files_are_left_alone() {
    let dir = folder("choice");
    let path = dir.join("x.exr");
    let text = path.to_string_lossy().into_owned();
    let set = |l: &'static str| ["B", "G", "R"].map(|c| (Box::leak(format!("{l}{c}").into_boxed_str()) as &str, 0.5f32));
    write(&path, &[&set("V.Combined."), &set("Composite.Combined.")]);
    let composite = exr::picture(&text).unwrap();
    write(&path, &[&set("")]);
    let mut b = std::fs::read(&path).unwrap();
    let flagged = exr::picture(&text).map(|p| (p.layer, p.alpha));
    // Without the flag for several parts ffmpeg reads it.
    b[5] = 0;
    std::fs::write(&path, b).unwrap();
    let plain = exr::picture(&text);
    // Cut off in the middle.
    write(&path, &[&set("V.Combined.")]);
    let whole = std::fs::read(&path).unwrap();
    std::fs::write(&path, &whole[..whole.len() - 20]).unwrap();
    let cut = exr::plain(&text);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!((composite.layer.as_str(), composite.alpha), ("Composite.Combined", false));
    assert_eq!((flagged, plain), (Some((String::new(), false)), None));
    assert!(cut.unwrap_err().contains("cut short"));
}

/// A picture that is there and cannot be read stops a movie by name; it does not turn into "offline".
#[test]
fn an_unreadable_picture_stops_the_movie() {
    let dir = folder("broken");
    let good: &[(&str, f32)] = &[("V.Combined.B", 0.0), ("V.Combined.G", 1.0), ("V.Combined.R", 0.0)];
    (1..=4).for_each(|n| write(&dir.join(format!("b.{n:04}.exr")), &[good]));
    let whole = std::fs::read(dir.join("b.0003.exr")).unwrap();
    std::fs::write(dir.join("b.0003.exr"), &whole[..whole.len() / 2]).unwrap();
    let mut m = Media::new(MediaKind::File, "b.0001.exr");
    (m.path, m.sequence, m.rate) = (Some("b.0001.exr".into()), true, Some(FrameRate::FPS_24));
    let c = Clip { name: "b".into(), reel: None, media: 0, rec_in: 0, rec_out: 4, cut: 0, fade_in: 0, fade_out: 0, transition: None, src_in: Some(vcm_core::Tick::ZERO), src_tc: None, speed: 1.0, reverse: false, hold: false, ramp: false, enabled: true, fit: false, motion: Motion::default(), effects: vec![], shot: None };
    let s = Sequence { name: "s".into(), rate: FrameRate::FPS_24, width: 8, height: 4, start_tc: 0, drop: false, tracks: vec![Track { enabled: true, clips: vec![c] }], audio_clips: 0, nested: false };
    let mut e = Edit { sequences: vec![s], media: vec![m], ..Default::default() };
    let r = link::link(&mut e, &dir, &probe).unwrap();
    let mut screen = Screen::new(Arc::new(e), 0, None);
    let shown: Vec<_> = (0..4).map(|f| screen.full(f).map(|p| p.rgba[1] >> 8)).collect();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(r.notes, ["1 EXR file(s) with layers: movies and the viewer show V.Combined, check that the other app shows the same one"]);
    assert_eq!(shown[..2], [Ok(255), Ok(255)]);
    assert!(shown[2].as_ref().unwrap_err().contains("b.0003.exr"), "{shown:?}");
}

/// Files other programs wrote: `VCM_EXR` is a folder with the same pictures as plain, named and multi.
#[test]
#[ignore]
fn files_from_other_programs() {
    let dir = std::env::var("VCM_EXR").unwrap();
    let read = |n: &str| {
        let path = format!("{dir}/{n}.0000.exr");
        let p = probe(&path).unwrap();
        let mut f = Frames::open(&path, true, FrameRate::FPS_24, 1, "format=gbrapf32le", "gbrapf32le", (p.width * p.height * 16) as usize).unwrap();
        let mut buf = Vec::new();
        let mut all = Vec::new();
        while f.next(&mut buf) {
            all.push(buf.clone());
        }
        println!("{n}: {}x{} layer {:?} alpha {}, {} pictures", p.width, p.height, p.layer, p.alpha, all.len());
        all
    };
    let plain = read("plain");
    assert!(plain.len() == 5 && plain == read("named") && plain == read("multi"));
}
