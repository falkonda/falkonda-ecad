use ecad_compute::{Choice, Compute};
use ecad_space::{Finder, Shelf, Space};
use ecad_step::Options;
use std::path::Path;
use std::process::ExitCode;

/// `ecad step BOARD OUT.step [--no-parts] [--vias] [--all-parts]`
pub fn run(file: &str, out: &str, words: &[&str]) -> crate::Outcome {
    let (variant, words) = crate::variants::taken(words)?;
    let mut o = Options::default();
    for word in words {
        match word {
            "--no-parts" => o.parts = false,
            "--vias" => o.vias = true,
            "--all-parts" => o.left_out = true,
            _ => return Err(format!("unknown option {word}").into()),
        }
    }
    let out = Path::new(out);
    let ending = out.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if !matches!(ending.as_str(), "step" | "stp") {
        return Err("the file to write has to end in .step or .stp".into());
    }
    let board = crate::variants::board(file.as_ref(), variant)?;
    let folder = Path::new(file).parent().unwrap_or(Path::new("."));
    let mut finder = Finder::new(ecad_library::Places::of_user(folder));
    let space = Space::new(&board, &mut finder);
    let mut shelf = Shelf::new(None, Compute::new(Choice::default()), || {});
    if o.parts {
        shelf.fetch(&board, &space);
        shelf.finish();
    }
    let name = Path::new(file).file_stem().unwrap_or_default().to_string_lossy();
    let done = ecad_step::write(&board, &space, &shelf, &name, &ecad_fab::Stamp::now().time, o);
    std::fs::write(out, &done.text)?;
    let exact = match done.exact {
        0 => String::new(),
        n => format!(", {n} with the exact surfaces of their models"),
    };
    println!("wrote {}: the board and {} parts{exact}", out.display(), done.parts);
    done.says().iter().for_each(|l| println!("  {l}"));
    Ok(ExitCode::SUCCESS)
}
