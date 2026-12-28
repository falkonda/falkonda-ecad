//! Shows the words that a page writes with lines: `--example drawn -- FILE.pdf PAGE`

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let pages = ecad_datasheet::read(std::fs::read(args.first().ok_or("FILE.pdf PAGE")?)?)?;
    let page = &pages[args.get(1).ok_or("FILE.pdf PAGE")?.parse::<usize>()? - 1];
    let mut line = (0, 0.0);
    for w in ecad_datasheet::drawn_words(page) {
        if line.0 != w.turns || (line.1 - w.base).abs() > 1.0 {
            print!("\n{} {:.0} {:.1}:", w.turns, w.base, w.size);
            line = (w.turns, w.base);
        }
        print!(" {:.0}|{}", w.from, w.text);
    }
    println!();
    Ok(())
}
