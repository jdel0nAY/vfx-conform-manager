//! Colour: against values made by the official OpenColorIO (tests/make_color_truth.py), and which files
//! are recognised or asked about.
use vcm_core::color::*;
use vcm_core::{ColorTags, Probe};

fn tagged(transfer: &str, primaries: &str, camera: &[(&str, &str)]) -> Probe {
    Probe { color: ColorTags { transfer: transfer.into(), primaries: primaries.into(), camera: camera.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect() }, ..Default::default() }
}

#[test]
fn every_conversion_matches_the_official_library_within_one_10_bit_step() {
    let l = Library::built_in().unwrap();
    let mut worst = 0f32;
    let mut rows = 0;
    for line in include_str!("fixtures/color_truth.csv").lines() {
        let f: Vec<&str> = line.split(';').collect();
        let n: Vec<f32> = f[2..].iter().map(|x| x.parse().unwrap()).collect();
        let mut p = [n[0], n[1], n[2], 1.0];
        l.chain(f[0], f[1]).unwrap().expect("a conversion").apply(&mut p);
        for i in 0..3 {
            let off = (p[i] - n[3 + i]).abs();
            assert!(off <= 1.0 / 1023.0, "{} to {}: {:?} should be {:?}", f[0], f[1], &p[..3], &n[3..]);
            worst = worst.max(off);
        }
        rows += 1;
    }
    println!("{rows} colours, worst difference {worst}");
    assert_eq!(rows, 320);
}

#[test]
fn everything_in_the_menus_works() {
    let l = Library::built_in().unwrap();
    for want in ["Rec.1886 Rec.709 - Display | ACES 1.0 - SDR Video", "sRGB - Display | ACES 1.0 - SDR Video", "P3-DCI - Display | ACES 1.0 - SDR Cinema (D60 sim on DCI)", "Rec.2100-PQ - Display | ACES 1.1 - HDR Video (4000 nits & Rec.2020 lim)", "Rec.1886 Rec.709 - Display | ACES 2.0 - SDR 100 nits (Rec.709)", "ARRI LogC4", "Linear D-Gamut"] {
        assert!(l.spaces.iter().any(|e| e.id == want), "{want}");
    }
    assert_eq!((l.spaces[0].id.as_str(), l.default_view()), (AS_IS, ACES2));
    assert_eq!(l.spaces.iter().filter(|e| e.short).count(), 22);
    assert_eq!(l.views.iter().filter(|e| e.short).count(), 6);
    println!("{} spaces, {} views", l.spaces.len(), l.views.len());
    let tries = l.spaces.iter().map(|s| (s.id.as_str(), ACES1)).chain(l.views.iter().map(|v| ("ACEScg", v.id.as_str())));
    for (space, view) in tries {
        if let Some(c) = l.chain(space, view).unwrap_or_else(|e| panic!("{e}")) {
            let mut p = [0.3, 0.4, 0.2, 0.5];
            c.apply(&mut p);
            assert!(p.iter().all(|x| x.is_finite()) && (p[3] - 0.5).abs() < 0.001, "{space} to {view}: {p:?}");
        }
    }
    // The inverse of a view, seen through that view, is the same picture: nothing to do.
    assert!(l.chain(ACES1, ACES1).unwrap().is_none() && l.chain(AS_IS, ACES2).unwrap().is_none() && l.chain("ARRI LogC4", OFF).unwrap().is_none());
    assert_eq!(l.movie_view("Rec.2100-PQ - Display | ACES 1.1 - HDR Video (1000 nits & Rec.2020 lim)"), Some((ACES1, "bt709")));
    assert_eq!(l.movie_view(ACES2), Some((ACES2, "bt709")));
    assert_eq!(l.movie_view("sRGB - Display | ACES 1.0 - SDR Video").unwrap().1, "iec61966-2-1");
}

#[test]
fn a_file_is_recognised_or_asked_about_never_guessed() {
    let none = tagged("", "", &[]);
    let known = |path: &str, p: &Probe, want: &str| {
        let r = read(path, p);
        assert_eq!(r.space.as_deref(), Some(want), "{path}: {r:?}");
    };
    let asks = |path: &str, p: &Probe, hint: Option<&str>| {
        let r = read(path, p);
        assert_eq!((r.space, r.hint.as_deref()), (None, hint), "{path}: {}", r.why);
    };
    known("/f/A.mov", &tagged("bt709", "bt709", &[]), AS_IS);
    known("/f/A.mov", &tagged("smpte2084", "bt2020", &[]), "Rec.2100-PQ - Display | ACES 2.0 - HDR 1000 nits (Rec.2020)");
    known("/f/A.mov", &tagged("arib-std-b67", "bt2020", &[]), "Rec.2100-HLG - Display | ACES 2.0 - HDR 1000 nits (P3 D65)");
    known("/f/A001C003.mov", &tagged("bt709", "bt709", &[("com.arri.camera.colorgammasxs", "LOG-C")]), "ARRI LogC3 (EI800)");
    known("/f/C0001.MXF", &tagged("", "", &[("sony gamma", "s-log3-cine"), ("sony gamut", "s-gamut3-cine")]), "S-Log3 S-Gamut3.Cine");
    known("/f/C0001.MXF", &tagged("", "", &[("sony gamma", "s-log3"), ("sony gamut", "s-gamut3")]), "S-Log3 S-Gamut3");
    known("/f/SH010_comp_ACEScg_v003.1001.exr", &tagged("linear", "", &[]), "ACEScg");
    known("D:\\job\\plates_LogC4\\A001.mov", &none, "ARRI LogC4");
    known("/f/SH010.1001.exr", &tagged("linear", "ap1", &[]), "ACEScg");
    known("/f/card.png", &none, AS_IS);
    // An EXR that names no colours, whatever ffprobe calls it.
    asks("/f/SH010.1001.exr", &tagged("linear", "", &[]), Some("ACEScg"));
    asks("/f/scan.0001.dpx", &tagged("bt709", "bt709", &[]), None);
    asks("/f/proxy.mov", &none, Some(AS_IS));
    asks("/f/proxy.mov", &tagged("", "bt709", &[]), Some(AS_IS));
    // A tag and a name that disagree, and names that leave something out.
    asks("/f/A001_LogC4.mov", &tagged("bt709", "bt709", &[]), Some("ARRI LogC4"));
    asks("/f/day1_slog3.mov", &none, Some("S-Log3 S-Gamut3.Cine"));
    asks("/f/A001_LogC.mov", &none, Some("ARRI LogC3 (EI800)"));
    // Two different things said, or only half of one.
    let said_709 = tagged("bt709", "bt709", &[]);
    for name in ["DJI_0001_DLog.mov", "C0003_SLog2.mov", "A002_FLog2.mov", "A003_log.mov"] {
        asks(&format!("/f/{name}"), &said_709, None);
    }
    asks("/f/C0009.mov", &tagged("bt709", "bt709", &[("sony gamma", "s-log2"), ("sony gamut", "s-gamut")]), None);
    asks("/f/C0010.mov", &tagged("bt709", "bt709", &[("sony gamma", "something new")]), None);
    asks("/f/Rec709/A006_SLog3.mov", &none, Some("S-Log3 S-Gamut3.Cine"));
    asks("/f/A004_ARRI_LogC4_to_Rec709.mov", &none, Some("ARRI LogC4"));
    asks("/f/SH010_ACEScg_to_Rec709.mov", &none, Some("ACEScg"));
    asks("/f/A005_LogC_Rec709.mov", &none, Some("ARRI LogC3 (EI800)"));
    asks("/f/ACEScg/preview.mov", &none, Some("ACEScg"));
    asks("/f/wood_sRGB_linear.exr", &none, None);
    asks("/f/A_LogC4.exr", &tagged("linear", "bt709", &[]), Some("Linear Rec.709 (sRGB)"));
    asks("/f/A_rec709.mov", &tagged("smpte2084", "bt2020", &[]), Some(PQ));
    asks("/f/A001_Rec709.mov", &tagged("bt709", "bt709", &[("com.arri.camera.colorgammasxs", "LOG-C")]), Some("ARRI LogC3 (EI800)"));
    // HDR and wide gamut that is only half labelled.
    asks("/f/A.mov", &tagged("smpte2084", "", &[]), Some(PQ));
    asks("/f/A.mov", &tagged("arib-std-b67", "bt709", &[]), Some(HLG));
    asks("/f/A.mov", &tagged("bt709", "smpte432", &[]), None);
    asks("/f/A.mov", &tagged("bt709", "bt2020", &[]), Some("Rec.1886 Rec.2020 - Display | ACES 1.0 - SDR Video"));
    // Every spelling of the same words.
    for name in ["A_S-Log3_S-Gamut3.Cine.mov", "S_Log3_S_Gamut3_Cine.mov", "SLog3-SGamut3Cine_x.mov"] {
        known(&format!("/f/{name}"), &none, "S-Log3 S-Gamut3.Cine");
    }
    known("/aces/SH010_ACEScg.exr", &tagged("linear", "ap1", &[]), "ACEScg");
    // Letters inside another word are not a name.
    asks("/f/vlogger_catalogc4st.mov", &none, Some(AS_IS));
}

#[test]
fn the_persons_choice_wins_and_the_closest_folder_first() {
    let mut c = Color::new().unwrap();
    let p = tagged("bt709", "bt709", &[]);
    c.choose("/job/plates", Some("arri logc4")).unwrap();
    c.choose("/job/plates/b_cam/", Some("Apple Log")).unwrap();
    c.choose("/job/plates/b_cam/x.mov", Some(ACES1)).unwrap();
    let space = |c: &Color, f: &str| c.reading(f, &p, false).space.unwrap();
    assert_eq!([space(&c, "/job/plates/a.mov"), space(&c, "/job/plates/deep/a.mov"), space(&c, "/job/plates/b_cam/y.mov"), space(&c, "/job/plates/b_cam/x.mov"), space(&c, "/job/plates2/a.mov")], ["ARRI LogC4", "ARRI LogC4", "Apple Log", ACES1, AS_IS]);
    // A reference movie among the plates is not a plate.
    assert_eq!(c.reading("/job/plates/ref.mov", &p, true).space.unwrap(), AS_IS);
    c.choose("\\job\\plates", None).unwrap();
    // Clearing a folder clears what is in it; clearing a file set through its folder says so.
    assert_eq!([space(&c, "/job/plates/a.mov"), space(&c, "/job/plates/b_cam/x.mov")], [AS_IS, AS_IS]);
    c.choose("/job/./plates/", Some("Apple Log")).unwrap();
    assert_eq!(space(&c, "/job/plates/a.mov"), "Apple Log");
    assert!(c.choose("/job/plates/a.mov", None).unwrap_err().contains("plates"));
    let e = c.choose("/x", Some("logc")).unwrap_err();
    assert!(e.contains("ARRI LogC3 (EI800)"), "{e}");
    assert!(c.set_view("nope").is_err() && c.view == ACES2);
}

/// The viewer, on the files of tests/color_chart.py: `VCM_CHART=folder cargo test --test color -- --ignored`.
#[test]
#[ignore]
fn the_viewer_shows_the_chart() {
    let dir = std::path::PathBuf::from(std::env::var("VCM_CHART").unwrap());
    let truth: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("chart.json")).unwrap()).unwrap();
    let mut worst = 0f64;
    for view in [ACES2, ACES1] {
        let known = vcm_core::ReadOptions { rate: Some(vcm_core::FrameRate::FPS_24), size: Some((1280, 720)) };
        let mut job = vcm_core::job::Job::open(&[dir.join("chart.edl")], known).unwrap();
        job.set_media(Some(&dir.join("media"))).unwrap();
        for c in truth["clips"].as_array().unwrap().iter().filter(|c| c["say"] == true) {
            job.set_space(&[dir.join("media").join(c["file"].as_str().unwrap()).to_string_lossy().into_owned()], c["space"].as_str()).unwrap();
        }
        job.set_view(view).unwrap();
        let mut s = job.screen();
        for (n, c) in truth["clips"].as_array().unwrap().iter().enumerate() {
            let Some(want) = c["views"][view].as_array() else { continue };
            let i = s.edit(n as i64 * 8 + 4, 640).unwrap();
            for (k, v) in want.iter().enumerate() {
                let at = ((180 * i.width as usize) + k * 64 + 32) * 4;
                for ch in 0..3 {
                    let off = (i.rgba[at + ch] as f64 - v[ch].as_f64().unwrap().clamp(0.0, 1.0) * 255.0).abs();
                    // Next to black one step of the 10-bit file is about 5 of 255 on this curve.
                    let dark = v[ch].as_f64().unwrap() * 255.0 <= 10.0;
                    assert!(off <= if dark { 10.0 } else { 3.0 }, "{} patch {k}: {:?} should be {v}", c["file"], &i.rgba[at..at + 3]);
                    worst = if dark { worst } else { worst.max(off) };
                }
            }
        }
    }
    println!("viewer chart: worst difference {worst:.2} of 255");
}

#[test]
fn a_shows_own_config_is_used_by_its_own_names() {
    let file = std::env::temp_dir().join(format!("vcm_show_{}.ocio", std::process::id()));
    std::fs::write(&file, r#"ocio_profile_version: 2
roles: {default: raw, scene_linear: ACES - ACEScg}
file_rules:
  - !<Rule> {name: Default, colorspace: default}
displays:
  HDR PQ1000:
    - !<View> {name: Show, colorspace: mon}
  Monitor:
    - !<View> {name: Show, colorspace: mon}
active_displays: []
active_views: []
colorspaces:
  - !<ColorSpace> {name: raw, isdata: true}
  - !<ColorSpace> {name: ACES - ACEScg, aliases: [ACEScg]}
  - !<ColorSpace>
    name: mon
    from_scene_reference: !<ExponentTransform> {value: [2, 2, 2, 1], direction: inverse}
"#).unwrap();
    let mut c = Color::new().unwrap();
    c.choose("/f/a.mov", Some("ARRI LogC4")).unwrap();
    assert_eq!(c.set_config(Some(&file.to_string_lossy())).unwrap().len(), 1);
    std::fs::remove_file(&file).unwrap();
    // After Effects gets a copy that finds its files, with the inverse of each view added; everything is in the short list.
    let a = c.library.for_after_effects(false).unwrap();
    assert_eq!((a.kind, a.linear.as_str(), a.space("Monitor | Show")), ("show", "ACES - ACEScg", Some("Graded Monitor - Show")));
    let made = ocio::Config::create_from_str(&a.text).unwrap();
    assert!(made.search_path_by_index(0).starts_with(&*std::env::temp_dir().to_string_lossy().replace('\\', "/").trim_end_matches('/')), "{}", made.search_path());
    let as_is = through(&made, "Graded Monitor - Show", &a.linear, "Monitor | Show", [0.5, 0.2, 0.7]);
    assert!([0.5, 0.2, 0.7].iter().zip(as_is).all(|(x, y)| (x - y).abs() < 1e-3), "{as_is:?}");
    let exr = tagged("linear", "ap1", &[]);
    assert_eq!(c.reading("/f/a.exr", &exr, false).space.as_deref(), Some("ACES - ACEScg"));
    assert_eq!(c.reading("/f/a.1.exr", &tagged("", "", &[]), false).hint.as_deref(), Some("ACES - ACEScg"));
    let r = c.reading("/f/A_LogC4.mov", &tagged("", "", &[]), false);
    assert!(r.space.is_none() && r.why.contains("does not have"), "{r:?}");
    // An HDR view cannot go in a Rec.709 movie.
    assert_eq!(c.library.movie_view("HDR PQ1000 | Show"), Some(("Monitor | Show", "bt709")));
    let mut p = [0.25, 0.25, 0.25, 1.0];
    c.library.chain("ACES - ACEScg", "Monitor | Show").unwrap().unwrap().apply(&mut p);
    assert!((p[0] - 0.5).abs() < 1e-3, "{p:?}");
}

/// One colour through the config for After Effects, the way the script uses it: into the working space, then the view.
fn through(c: &ocio::Config, space: &str, linear: &str, view: &str, rgb: [f32; 3]) -> [f32; 3] {
    let mut p = [rgb[0], rgb[1], rgb[2], 1.0];
    c.get_processor(space, linear).unwrap().default_cpu_processor().apply_rgba_slice(&mut p);
    let (display, view) = view.split_once(" | ").unwrap();
    let t = ocio::DisplayViewTransform { src: linear.into(), display: display.into(), view: view.into(), ..Default::default() };
    c.get_processor_for_transform(&ocio::Transform::DisplayView(t), ocio::TransformDirection::Forward).unwrap().default_cpu_processor().apply_rgba_slice(&mut p);
    [p[0], p[1], p[2]]
}

#[test]
fn the_after_effects_config_gives_the_colours_of_the_viewer() {
    let l = Library::built_in().unwrap();
    for every in [false, true] {
        let a = l.for_after_effects(every).unwrap();
        assert_eq!(a.text, l.for_after_effects(every).unwrap().text, "the same file every time");
        assert!(a.names.iter().all(|n| !n.contains(['|', '/'])), "After Effects splits its menus there");
        let c = ocio::Config::create_from_str(&a.text).unwrap();
        let offered: Vec<&Entry> = l.spaces.iter().filter(|e| e.id != AS_IS && l.offers(&e.id, every)).collect();
        println!("{} config: {} spaces, {} bytes", a.kind, a.names.len(), a.text.len());
        for e in offered.iter().filter(|e| !a.data(&e.id)) {
            let name = a.space(&e.id).unwrap_or_else(|| panic!("{} is missing", e.id));
            let mut want = [0.3, 0.4, 0.2, 1.0];
            if let Some(x) = l.chain(&e.id, ACES1).unwrap() { x.apply(&mut want) }
            let got = through(&c, name, &a.linear, ACES1, [0.3, 0.4, 0.2]);
            assert!((0..3).all(|i| (got[i].max(0.0) - want[i].max(0.0)).abs() < 0.002), "{} {got:?} should be {want:?}", e.id);
        }
        for v in l.views.iter().filter(|v| v.id != OFF && l.offers(&v.id, every)) {
            let mut want = [0.18, 0.3, 0.1, 1.0];
            if let Some(x) = l.chain("ACEScg", &v.id).unwrap() { x.apply(&mut want) }
            let got = through(&c, "ACEScg", &a.linear, &v.id, [0.18, 0.3, 0.1]);
            assert!((0..3).all(|i| (got[i].max(0.0) - want[i].max(0.0)).abs() < 0.002), "{} {got:?} should be {want:?}", v.id);
            // What already looks right comes back untouched.
            let back = through(&c, a.space(&v.id).unwrap(), &a.linear, &v.id, [0.4, 0.35, 0.3]);
            assert!([0.4, 0.35, 0.3].iter().zip(back).all(|(x, y)| (x - y).abs() < 0.01), "{} as it is: {back:?}", v.id);
        }
        // The official values.
        let mut rows = 0;
        for line in include_str!("fixtures/color_truth.csv").lines() {
            let f: Vec<&str> = line.split(';').collect();
            let n: Vec<f32> = f[2..].iter().map(|x| x.parse().unwrap()).collect();
            let (mut rgb, mut want) = ([n[0], n[1], n[2]], [n[3], n[4], n[5], 1.0]);
            // A graded file holds 0 to 1. Where the table goes further the viewer is the measure.
            if graded(f[0]) && rgb.iter().any(|x| !(0.0..=1.0).contains(x)) {
                rgb = rgb.map(|x| x.clamp(0.0, 1.0));
                want = [rgb[0], rgb[1], rgb[2], 1.0];
                l.chain(f[0], f[1]).unwrap().unwrap().apply(&mut want);
            }
            let got = through(&c, a.space(f[0]).unwrap(), &a.linear, f[1], rgb);
            assert!((0..3).all(|i| (got[i].clamp(0.0, 1.0) - want[i].clamp(0.0, 1.0)).abs() < 0.002), "{} to {}: {got:?} should be {want:?}", f[0], f[1]);
            rows += 1;
        }
        assert_eq!(rows, 320);
    }
    // Bare numbers are shown as they are.
    let full = l.for_after_effects(true).unwrap();
    assert!(full.data("Raw") && !full.data("ACEScg") && l.chain("Raw", ACES1).unwrap().is_some_and(|x| { let mut p = [0.3, 0.4, 0.2, 1.0]; x.apply(&mut p); p == [0.3, 0.4, 0.2, 1.0] }));
    assert!(!l.offers("Linear D-Gamut", false) && l.offers("Linear D-Gamut", true));
}
