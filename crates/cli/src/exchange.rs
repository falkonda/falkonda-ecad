use std::path::Path;
use std::process::ExitCode;

/// `ecad ipc2581 BOARD OUT.xml`
pub fn ipc2581(file: &str, out: &str, words: &[&str]) -> crate::Outcome {
    write(file, out, words, |job| ecad_exchange::ipc2581(job).text.into_bytes())
}

/// `ecad odb BOARD OUT.tgz`
pub fn odb(file: &str, out: &str, words: &[&str]) -> crate::Outcome {
    write(file, out, words, |job| ecad_exchange::odb(job).1)
}

fn write(file: &str, out: &str, words: &[&str], made: impl Fn(&ecad_fab::Job) -> Vec<u8>) -> crate::Outcome {
    let (variant, words) = crate::variants::taken(words)?;
    if let Some(word) = words.first() {
        return Err(format!("unknown option {word}").into());
    }
    let mut board = crate::variants::board(file.as_ref(), variant)?;
    ecad_connect::settle_nets(&mut board);
    let name = Path::new(file).file_stem().unwrap_or_default().to_string_lossy();
    let job = ecad_fab::Job { board: &board, name: &name, stamp: &ecad_fab::Stamp::now() };
    std::fs::write(out, made(&job))?;
    println!("wrote {out}");
    Ok(ExitCode::SUCCESS)
}
