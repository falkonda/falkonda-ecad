//! Shows the small lines on a page: `--example strokes -- FILE.pdf [PAGE [X0 Y0 X1 Y1]]`

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let pages = ecad_datasheet::read(std::fs::read(args.first().ok_or("FILE.pdf PAGE")?)?)?;
    let Some(number) = args.get(1) else {
        for (i, p) in pages.iter().enumerate() {
            let filled = p.strokes.iter().filter(|s| s.is_filled).count();
            println!("{}: {} lines, {filled} filled", i + 1, p.strokes.len());
        }
        return Ok(());
    };
    let page = &pages[number.parse::<usize>()? - 1];
    let v: Vec<f64> = args[2..].iter().filter_map(|a| a.parse().ok()).collect();
    for s in &page.strokes {
        let is_inside = |p: &kurbo::Point| match v[..] {
            [a, b, c, d] => (a..c).contains(&p.x) && (b..d).contains(&p.y),
            _ => true,
        };
        if !s.points.iter().any(is_inside) {
            continue;
        }
        let points: Vec<String> =
            s.points.iter().map(|p| format!("{:.1},{:.1}", p.x, p.y)).collect();
        println!("{} {}", if s.is_filled { "F" } else { "-" }, points.join(" "));
    }
    Ok(())
}
