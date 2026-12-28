//! The packages with their sizes that a data sheet has: `packages FILE.pdf...`

fn main() {
    for f in std::env::args().skip(1) {
        let name = f.rsplit('/').next().unwrap_or(&f).to_owned();
        let Some(pages) = std::fs::read(&f).ok().and_then(|d| ecad_datasheet::read(d).ok()) else {
            continue;
        };
        println!("{name}");
        for o in ecad_datasheet::outline::read(&pages) {
            println!("  page {}: {}-{} {:?} [{}] {}", o.page, o.family, o.pins, o.form, o.code, o.title);
            for (k, v) in &o.sizes {
                let all: Vec<String> =
                    v.iter().map(|s| format!("{:.3}..{:.3}", s.min, s.max)).collect();
                print!("    {k} {}", all.join(" x "));
            }
            println!();
            o.doubts.iter().for_each(|d| println!("      {d}"));
        }
        for o in ecad_datasheet::ends::orders(&pages).iter().take(60) {
            print!("  {}={}@{}", o.order, o.product, o.code.as_deref().unwrap_or("?"));
        }
        println!();
    }
}
