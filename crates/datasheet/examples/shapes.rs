//! Closed shapes on a page: `shapes FILE.pdf PAGE`

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let pages = ecad_datasheet::read(std::fs::read(args.first().ok_or("FILE.pdf PAGE")?)?)?;
    for s in &pages[args.get(1).ok_or("PAGE")?.parse::<usize>()? - 1].shapes {
        println!("{:.1} {:.1} to {:.1} {:.1}", s.x0, s.y0, s.x1, s.y1);
    }
    Ok(())
}
