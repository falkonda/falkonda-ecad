use std::path::Path;
use std::process::ExitCode;

/// `ecad ipc2581 BOARD OUT.xml`
pub fn ipc2581(file: &str, out: &str, words: &[&str]) -> crate::Outcome {
    let (variant, words) = crate::variants::taken(words)?;
    if let Some(word) = words.first() {
        return Err(format!("unknown option {word}").into());
    }
    let mut board = crate::variants::board(file.as_ref(), variant)?;
    ecad_connect::settle_nets(&mut board);
    let name = Path::new(file).file_stem().unwrap_or_default().to_string_lossy();
    let job = ecad_fab::Job { board: &board, name: &name, stamp: &ecad_fab::Stamp::now() };
    std::fs::write(out, ecad_exchange::ipc2581(&job).text)?;
    println!("wrote {out}");
    Ok(ExitCode::SUCCESS)
}
