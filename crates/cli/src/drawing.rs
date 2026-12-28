use std::path::Path;
use std::process::ExitCode;

/// `ecad drawing BOARD OUT.pdf|OUT.svg`
pub fn run(file: &str, out: &str, words: &[&str]) -> crate::Outcome {
    let (variant, words) = crate::variants::taken(words)?;
    if let Some(word) = words.first() {
        return Err(format!("unknown option {word}").into());
    }
    let board = crate::variants::board(file.as_ref(), variant)?;
    let name = Path::new(file).file_stem().unwrap_or_default().to_string_lossy();
    let time = ecad_fab::Stamp::now().time;
    let all = ecad_drawing::drawings(&board, &name, time.split('T').next().unwrap_or(""));
    let path = Path::new(out);
    match path.extension().and_then(|e| e.to_str()) {
        Some("pdf") => std::fs::write(path, ecad_drawing::as_pdf(&all))?,
        Some("svg") => {
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            for (i, d) in all.iter().enumerate() {
                std::fs::write(path.with_file_name(format!("{stem}-{}.svg", i + 1)), d.svg())?;
            }
        }
        _ => return Err("the file to write has to end in .pdf or .svg".into()),
    }
    println!("wrote {out}");
    for d in &all {
        println!("  {}, {} × {} mm", d.title, d.size[0], d.size[1]);
    }
    Ok(ExitCode::SUCCESS)
}
