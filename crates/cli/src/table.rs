use crate::around::{save, texts};
use ecad_schematic::Design;
use ecad_table::{apply, check, groups, read_csv, short, table, without_number, write_csv};
use std::path::Path;
use std::process::ExitCode;

/// `ecad table SCHEMATIC [OUT.csv] [--each]` or `ecad table SCHEMATIC --from CHANGED.csv [--write]`
pub fn run(file: &str, words: &[&str]) -> crate::Outcome {
    let (mut out, mut from, mut each, mut write) = (None, None, false, false);
    let mut words = words.iter();
    while let Some(&word) = words.next() {
        match word {
            "--each" => each = true,
            "--write" => write = true,
            "--from" => from = Some(*words.next().ok_or("--from needs a file")?),
            _ if word.starts_with("--") => return Err(format!("unknown option {word}").into()),
            _ if out.is_none() => out = Some(word),
            _ => return Err(format!("what is {word}?").into()),
        }
    }
    let mut design = Design::load(Path::new(file)).map_err(|e| format!("{file}: {e}"))?;
    let Some(from) = from else {
        let all = write_csv(&table(&design, &groups(&design, !each)));
        match out {
            Some(out) => std::fs::write(out, all).map_err(|e| format!("{out}: {e}"))?,
            None => print!("{all}"),
        }
        match without_number(&design) {
            0 => {}
            n => eprintln!("left out, as they have no number yet: {n}"),
        }
        return Ok(ExitCode::SUCCESS);
    };
    let words = std::fs::read(from).map_err(|e| format!("{from}: {e}"))?;
    let changes = read_csv(&String::from_utf8_lossy(&words)).map_err(|e| format!("{from}: {e}"))?;
    let checked = check(&design, &changes);
    if !checked.clash.is_empty() {
        let names = short(&checked.clash);
        return Err(format!("{names}: asked for two different texts, or the same part on a sheet that is used several times").into());
    }
    if !checked.unknown.is_empty() {
        println!("not in this schematic: {}", short(&checked.unknown));
    }
    for c in &checked.changes {
        println!("{}: {} -> {}", short(&c.names), c.column, c.text);
    }
    match (checked.changes.len(), write) {
        (0, _) => println!("nothing to change"),
        (_, false) => println!("--write changes them"),
        _ => {
            let old = design.clone();
            apply(&mut design, &checked.changes)?;
            save(&design, &texts(&old))?;
            println!("written");
        }
    }
    Ok(ExitCode::SUCCESS)
}
