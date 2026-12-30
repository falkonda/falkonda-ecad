use ecad_merge::{Merged, Winner, merge};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const ENDINGS: [&str; 5] = ["kicad_sch", "kicad_pcb", "kicad_pro", "kicad_sym", "kicad_mod"];

/// `ecad merge BEFORE MINE THEIRS [-o FILE] [--theirs] [--name FILE]`, or `ecad merge --git`
pub fn run(words: &[&str]) -> crate::Outcome {
    if words == ["--git"] {
        return teach_git();
    }
    let (mut files, mut out, mut name, mut winner) = (Vec::new(), None, None, Winner::Mine);
    let mut words = words.iter();
    while let Some(&word) = words.next() {
        match word {
            "--theirs" => winner = Winner::Theirs,
            "-o" => out = Some(*words.next().ok_or("-o needs a file")?),
            // Git gives files without their own names.
            "--name" => name = Some(*words.next().ok_or("--name needs the name of the file")?),
            _ if word.starts_with('-') => return Err(format!("unknown option {word}").into()),
            _ => files.push(word),
        }
    }
    let [before, mine, theirs] = files[..] else {
        return Err("expected three files: how it was before, yours, and the other one".into());
    };
    let read = |f: &str| std::fs::read_to_string(f).map_err(|e| format!("{f}: {e}"));
    let is_git = name.is_some();
    let name = name.unwrap_or(mine);
    let mut done = merge(name, &read(before)?, &read(mine)?, &read(theirs)?, winner)?;
    let out = out.unwrap_or(mine);
    if done.is_mixed && name.ends_with(".kicad_pcb") {
        refill(&mut done, Path::new(name))?;
    }
    // Git keeps its own versions, and gives a file that it throws away.
    if !is_git && Path::new(out).exists() && read(out)? != done.text {
        crate::files::keep(Path::new(out), &[PathBuf::from(out)]);
    }
    std::fs::write(out, &done.text).map_err(|e| format!("{out}: {e}"))?;
    let kept = if winner == Winner::Mine { "yours" } else { "theirs" };
    for c in &done.clashes {
        eprintln!("{name}: {}: yours {}, theirs {}. It has {kept}", c.what, c.mine, c.theirs);
    }
    for t in &done.twice {
        eprintln!("{name}: there are two parts called {t} now. Number them again: ecad number FILE");
    }
    if done.is_mixed {
        eprintln!("{name}: both sides are in it. Nobody has seen them together yet, so check it once");
    }
    Ok(if done.clashes.is_empty() && done.twice.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

/// Copper areas have to go round what the other side brought.
fn refill(done: &mut Merged, name: &Path) -> Result<(), String> {
    let mut board = ecad_board::Board::open_as(name, done.text.as_str()).map_err(|e| e.to_string())?;
    if board.zones.is_empty() {
        return Ok(());
    }
    let new = ecad_fill::refill(board.clone());
    board.edit("Fill zones", |e| new.store(e)).map_err(|e| e.to_string())?;
    done.text = board.doc.write(Default::default());
    Ok(())
}

/// Tells the repository around this folder to merge designs with this program.
fn teach_git() -> crate::Outcome {
    let git = |words: &[&str]| -> Result<String, String> {
        let done = Command::new("git").args(words).output().map_err(|e| format!("git cannot be started: {e}"))?;
        match done.status.success() {
            true => Ok(String::from_utf8_lossy(&done.stdout).trim().to_owned()),
            false => Err(format!("git says: {}", String::from_utf8_lossy(&done.stderr).lines().next().unwrap_or("no"))),
        }
    };
    let top = git(&["rev-parse", "--show-toplevel"])?;
    let own = std::env::current_exe()?;
    // Git runs this in a shell, on Windows too.
    let own = own.to_string_lossy().replace('\\', "/").replace('\'', "'\\''");
    git(&["config", "merge.falkonda.name", "Falkonda, by parts and tracks"])?;
    git(&["config", "merge.falkonda.driver", &format!("'{own}' merge %O %A %B --name %P")])?;
    let file = Path::new(&top).join(".gitattributes");
    let mut text = std::fs::read_to_string(&file).unwrap_or_default();
    let mut added = 0;
    for ending in ENDINGS {
        let line = format!("*.{ending} merge=falkonda");
        if !text.lines().any(|l| l.trim() == line) {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text += &line;
            text.push('\n');
            added += 1;
        }
    }
    if added > 0 {
        std::fs::write(&file, text)?;
        println!("wrote {}. Commit it, so that it is there for everybody", file.display());
    }
    println!("git merges designs with Falkonda here now. Each person runs this once in their own copy");
    Ok(ExitCode::SUCCESS)
}
