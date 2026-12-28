use crate::{Outcome, around, files};
use ecad_board::Board;
use ecad_library::Libraries;
use ecad_pins::{Plan, Wish, code, plan, processors};
use ecad_schematic::{Audience, Design, Nets};
use ecad_update::Options;
use std::path::Path;
use std::process::ExitCode;

/// `ecad pins BOARD [CHIP] [--write] [--code] [--keep 3,4] [--free 7] [--routed-too]`
pub fn run(path: &str, words: &[&str]) -> Outcome {
    let (mut wish, mut chip, mut write, mut only_code) = (Wish::default(), None, false, false);
    let mut words = words.iter();
    while let Some(&word) = words.next() {
        match word {
            "--write" => write = true,
            "--code" => only_code = true,
            "--routed-too" => wish.routed_too = true,
            "--keep" | "--free" => {
                let pins = words.next().ok_or(format!("{word} needs numbers of pins, such as 3,4"))?;
                let to = if word == "--keep" { &mut wish.keep } else { &mut wish.free };
                to.extend(pins.split(',').map(|p| p.trim().to_owned()));
            }
            _ if word.starts_with("--") => return Err(format!("unknown option {word}").into()),
            _ => chip = Some(word.to_owned()),
        }
    }
    let path = Path::new(path);
    let top = path.with_extension("kicad_sch");
    let mut board = Board::open(path)?;
    let mut design = Design::load(&top).map_err(|e| format!("{}: {e}", top.display()))?;
    let chip = match chip {
        Some(chip) => chip,
        None => processors(&design, &Nets::new(&design))
            .into_iter()
            .next()
            .ok_or("there is no processor in this schematic whose pins are known")?,
    };
    if ecad_update::wait(&board) {
        return Err("place the parts first: where they are decides which pins are best".into());
    }
    let found = plan(&design, &board, &chip, &wish)?;
    let folder = path.parent().unwrap_or(Path::new("")).join("program-pins");
    if only_code {
        // As they are, without what could be better.
        let keep = found.moves.iter().map(|m| m.from.0.clone());
        let wish = Wish { keep: keep.chain(wish.keep).collect(), ..wish };
        write_code(&folder, &plan(&design, &board, &chip, &wish)?)?;
        return Ok(ExitCode::SUCCESS);
    }
    show(&found);
    if !write || found.moves.is_empty() {
        return Ok(ExitCode::SUCCESS);
    }
    let old = around::texts(&design);
    let gone = found.old_tracks(&board);
    found.apply(&mut design)?;
    if !gone.is_empty() {
        board.edit("Remove tracks to old pins", |e| e.delete(&gone))?;
        println!("took {} tracks and vias of these nets away, lay them again", gone.len());
    }
    let mut libraries = Libraries::for_project(path.parent().unwrap_or(Path::new("")));
    ecad_update::lend(&mut libraries, &board);
    let options = Options { replace_footprints: false, ..Options::default().for_design(&design) };
    let components = design.components(&Nets::new(&design), Audience::Board);
    ecad_update::apply(&mut board, &components, &design.variants(), &libraries, &options)?;
    around::save(&design, &old)?;
    files::save(&board, path)?;
    write_code(&folder, &found)?;
    Ok(ExitCode::SUCCESS)
}

fn write_code(folder: &Path, plan: &Plan) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    for file in code(plan) {
        let path = folder.join(file.name);
        std::fs::write(&path, file.text)?;
        println!("wrote {}", path.display());
    }
    Ok(())
}

fn show(plan: &Plan) {
    let own = &plan.processor;
    println!("{} ({})", own.reference, own.name);
    for m in &plan.moves {
        println!("  {}: from pin {} {} to pin {} {}, {}", m.net, m.from.0, m.from.1, m.to.0, m.to.1, m.what);
    }
    for s in &plan.stays {
        let more = if s.sure { "" } else { " (--free lets it move)" };
        println!("  {} stays on pin {} {}: {}{more}", s.net, s.pin.0, s.pin.1, s.why);
    }
    let mm = |r: ecad_pins::Reach| format!("{:.0} mm with {} crossings", r.length as f64 / 1e6, r.crossings);
    match plan.moves.len() {
        0 => println!("nothing to gain: {} in straight lines", mm(plan.before)),
        n => println!("{n} pins change: {} instead of {} in straight lines", mm(plan.after), mm(plan.before)),
    }
}
