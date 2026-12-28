//! The commands around a collection.

use crate::{Collection, Finding};
use ecad_library::{Libraries, Places};
use ecad_parts::Found;
use std::path::Path;
use std::process::ExitCode;

type Outcome = Result<ExitCode, Box<dyn std::error::Error>>;

/// What everybody has, and nothing that only this computer has.
fn known() -> Libraries {
    Libraries::with(&Places { built_in: true, ..Places::default() })
}

/// Checks every part of a collection. With `--card`, also shows these parts for a review.
pub fn check(words: &[&str]) -> Outcome {
    let is_text = !words.contains(&"--markdown");
    let words: Vec<&str> = words.iter().copied().filter(|w| *w != "--markdown").collect();
    let (folder, cards) = match &words[..] {
        [folder] => (*folder, &[][..]),
        [folder, "--card", cards @ ..] => (*folder, cards),
        _ => return Err("say: ecad parts check FOLDER, and --card FILE... to see parts".into()),
    };
    let collection = Collection::at(Path::new(folder))?;
    let found = collection.check(&known())?;
    let bad = found.iter().filter(|f| f.is_bad).count();
    // Those that are to be shown matter to the person now, and all that is bad.
    let shown: Vec<&Finding> =
        found.iter().filter(|f| f.is_bad || cards.is_empty() || cards.contains(&&*f.file)).collect();
    if is_text {
        for f in &shown {
            println!("{}\t{}\t{}", if f.is_bad { "wrong" } else { "look" }, f.file, f.text);
        }
    } else {
        let list = |title: &str, is_bad: bool| {
            let of: Vec<_> = shown.iter().filter(|f| f.is_bad == is_bad).collect();
            if !of.is_empty() {
                println!("### {title}\n");
                let plain = |t: &str| t.replace(['`', '\n', '\r'], " ");
                of.iter().for_each(|f| println!("- `{}`: `{}`", plain(&f.file), plain(&f.text)));
                println!();
            }
        };
        list("To put right", true);
        list("To look at", false);
    }
    cards.iter().filter_map(|c| collection.card(c)).for_each(|c| println!("{c}"));
    if is_text || shown.is_empty() {
        let looks = found.len() - bad;
        println!("{bad} things to put right, {looks} to look at");
    }
    Ok(if bad == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

/// Takes parts from files into a collection.
pub fn collect(words: &[&str]) -> Outcome {
    let (mut found, mut files, mut folder, mut maker) = (Found::default(), 0, None, None);
    let mut words = words.iter();
    while let Some(&word) = words.next() {
        let mut next = || words.next().copied().ok_or(format!("{word} needs a value"));
        match word {
            "--to" => folder = Some(next()?),
            "--maker" => maker = Some(next()?),
            w if w.starts_with("--") => return Err(format!("unknown option {w}").into()),
            file => {
                std::fs::metadata(file).map_err(|e| format!("{file}: {e}"))?;
                found.open(Path::new(file));
                files += 1;
            }
        }
    }
    let (Some(folder), Some(maker), true) = (folder, maker, files > 0) else {
        return Err("say: ecad parts collect FILE... --to FOLDER --maker NAME".into());
    };
    found.left_out.iter().for_each(|l| eprintln!("left out: {}: {}", l.file, l.why));
    found.notes.iter().for_each(|n| eprintln!("note: {n}"));
    let added = Collection::at(Path::new(folder))?.take(&found, maker)?;
    for part in &added {
        println!("{}{}", part.name, if part.was_there { "\twas there already" } else { "" });
    }
    if added.is_empty() {
        return Err("there is no part in it".into());
    }
    Ok(ExitCode::SUCCESS)
}

/// Makes the pack of a collection, and the small file beside it that says which one is the newest.
pub fn pack(words: &[&str]) -> Outcome {
    let [folder, to] = words else { return Err("say: ecad-collection pack FOLDER TO".into()) };
    let (name, notes) = Collection::at(Path::new(folder))?.pack(Path::new(to))?;
    notes.iter().for_each(|n| eprintln!("note: {n}"));
    println!("{name}");
    Ok(ExitCode::SUCCESS)
}

/// Reads what somebody wrote into the form for a new part: prints the maker, then the address of each
/// file. Only files that lie at GitHub itself are taken.
pub fn request(words: &[&str]) -> Outcome {
    let [file] = words else { return Err("say: ecad-collection request FILE".into()) };
    let request = crate::request::read(&std::fs::read_to_string(file)?)?;
    println!("{}", request.maker);
    request.files.iter().for_each(|f| println!("{f}"));
    Ok(ExitCode::SUCCESS)
}
