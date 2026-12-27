fn main() {
    for p in std::env::args().skip(1) {
        match vcm_core::read_edit(std::path::Path::new(&p), &Default::default()) {
            Err(e) => println!("ERR\t{p}\t{e}"),
            Ok(e) => for s in &e.sequences { for (t, tr) in s.tracks.iter().enumerate() { for c in &tr.clips {
                println!("{p}\t{}\t{t}\t{}\t{}\t{}\t{}\t{}\t{:?}\t{}", s.name, c.cut, c.rec_in, c.rec_out, c.src_in.map_or(-1, |t| t.0), c.speed, (c.reverse, c.hold, c.ramp, c.enabled, c.fit), c.effects.join("|"));
            }}}
        }
    }
}
