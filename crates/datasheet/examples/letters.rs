//! The sizes by letters on each page: `letters FILE.pdf...`

use ecad_datasheet::{outline, table};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    for f in std::env::args().skip(1) {
        let name = std::path::Path::new(&f).file_stem().unwrap_or_default().to_string_lossy();
        let Ok(pages) = ecad_datasheet::read(std::fs::read(&f)?) else { continue };
        for (i, page) in pages.iter().enumerate() {
            let mut all = table::ruled(page, i + 1);
            all.extend(table::loose(page, i + 1));
            let Some(l) = all.iter().find_map(outline::letters) else { continue };
            let l: Vec<String> =
                l.iter().map(|(k, s)| format!("{k} {}..{}..{}", s.min, s.nominal, s.max)).collect();
            let title = outline::lines(page).first().map(|l| l.1.clone()).unwrap_or_default();
            println!("{name} page {} [{title}] {}", i + 1, l.join(", "));
        }
    }
    Ok(())
}
