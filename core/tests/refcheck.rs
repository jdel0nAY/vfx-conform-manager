use vcm_core::*;

/// Local only: Netflix Open Content, too large for the repository. Run with VCM_SOLO=<folder>.
#[test]
#[ignore = "needs local sample files, see VERIFY.md"]
fn sol_levante_animatic() {
    let Ok(dir) = std::env::var("VCM_SOLO") else { panic!("set the folder") };
    let e = read_edit(std::path::Path::new(&format!("{dir}/SolLevante_Animatics_ver1_H264.otio")), &ReadOptions::default()).unwrap();
    let s = &e.sequences[0];
    let p = media::probe(&format!("{dir}/anim.mov")).unwrap();
    println!("{} clips {} frames {:?} start {} | movie {p:?} | {:?}", s.clips().count(), s.duration(), s.rate, s.tc(0), e.notes);
    let t = std::time::Instant::now();
    let th = refcheck::thumbnails(&format!("{dir}/anim.mov"), p.rate.unwrap(), Default::default(), 0, &|_, _| true).unwrap();
    let r = refcheck::compare(&e, s, &th, None);
    println!("{:?} offset {} ok {} off {} notseen {} extra {:?}", t.elapsed(), r.offset, r.count(|s| *s == refcheck::CutState::Ok), r.count(|s| matches!(s, refcheck::CutState::Off(_))), r.count(|s| *s == refcheck::CutState::NotSeen), r.extra);
    for c in r.cuts.iter().filter(|c| c.state != refcheck::CutState::Ok) { println!("{c:?}"); }
}
#[test]
#[ignore = "needs local sample files, see VERIFY.md"]
fn wild_files() {
    let Ok(dir) = std::env::var("VCM_WILD") else { panic!("set the folder") };
    let mut fs: Vec<_> = std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().path()).collect();
    fs.sort();
    for p in fs {
        match read_edit(&p, &ReadOptions::default()) {
            Err(e) => println!("ERR {}: {e}", p.file_name().unwrap().to_string_lossy()),
            Ok(e) => for (i, s) in e.sequences.iter().enumerate() {
                let f = preflight::check(&e, i, App::Ae);
                println!("{} | {} {}x{} {:.2} | t{} c{} f{} | flags {}", p.file_name().unwrap().to_string_lossy(), s.name, s.width, s.height, s.rate.as_f64(), s.tracks.len(), s.clips().count(), s.duration(), f.len());
                for x in f.iter().take(6) { println!("      {:?} V{} {} {} {}", x.level, x.track, s.tc(x.frame), x.clip, x.what); }
            }
        }
    }
}
