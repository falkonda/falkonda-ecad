use ecad_board::Board;
use ecad_panel::{Cut, Wish};
use std::path::Path;
use std::process::ExitCode;

/// `ecad panel BOARD FOLDER [--across N] [--down N] [--score | --tabs] [--no-rails]`
pub fn run(file: &str, folder: &str, words: &[&str]) -> crate::Outcome {
    let (variant, words) = crate::variants::taken(words)?;
    let mut wish = Wish::default();
    let mut words = words.into_iter();
    while let Some(word) = words.next() {
        let mut number = || -> Result<Option<usize>, String> {
            let n = words.next().and_then(|n| n.parse().ok()).filter(|n| *n > 0);
            n.map(Some).ok_or_else(|| format!("{word} needs a number"))
        };
        match word {
            "--across" => wish.across = number()?,
            "--down" => wish.down = number()?,
            "--score" => wish.cut = Some(Cut::Score),
            "--tabs" => wish.cut = Some(Cut::Tabs),
            "--no-rails" => wish.rails = Some(false),
            _ => return Err(format!("unknown option {word}").into()),
        }
    }
    let mut board: Board = crate::variants::board(file.as_ref(), variant)?;
    ecad_connect::settle_nets(&mut board);
    let panel = ecad_panel::panel(&board, &wish)?;
    let name = Path::new(file).file_stem().unwrap_or_default().to_string_lossy();
    let folder = Path::new(folder);
    std::fs::create_dir_all(folder)?;
    let files = ecad_finish::panel_files(&board, &panel, &name);
    for f in &files {
        std::fs::write(folder.join(&f.name), &f.bytes)?;
    }
    println!("wrote {} files to {}", files.len(), folder.display());
    panel.says.iter().for_each(|l| println!("  {l}"));
    Ok(ExitCode::SUCCESS)
}
