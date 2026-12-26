//! The copper that a sheet draws for a package, by its lines: `copper FILE.pdf...`

fn main() {
    for f in std::env::args().skip(1) {
        let name = f.rsplit('/').next().unwrap_or(&f).to_owned();
        let Some(pages) = std::fs::read(&f).ok().and_then(|d| ecad_datasheet::read(d).ok()) else {
            continue;
        };
        for o in ecad_datasheet::outline::read(&pages) {
            let page = &pages[o.page - 1];
            let found = ecad_datasheet::copper::drawn(page).map_or(0, |d| d.len());
            let says = match ecad_datasheet::copper::differs(&o, page) {
                None => "no drawing".to_owned(),
                Some(None) => "same".to_owned(),
                Some(Some(why)) => why,
            };
            println!("{name} page {} {} {} pins: {found} pads, {says}", o.page, o.title, o.pins);
            if std::env::var_os("ALL").is_some() {
                for r in ecad_datasheet::copper::drawn(page).unwrap_or_default() {
                    let c = r.center();
                    println!("    {:.1} {:.1}, {:.1} x {:.1}", c.x, c.y, r.width(), r.height());
                }
            }
        }
    }
}
