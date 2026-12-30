use ecad_diff::{Change, Did, State, between, commits, summary};
use ecad_earlier::Store;
use std::path::Path;
use std::process::ExitCode;

/// `ecad diff OLD NEW` or `ecad diff FILE [--git COMMIT | --back N]`, with `[--all] [--json]`
pub fn run(file: &str, words: &[&str]) -> crate::Outcome {
    let (mut other, mut commit, mut back, mut all, mut json) = (None, None, None, false, false);
    let mut words = words.iter();
    while let Some(&word) = words.next() {
        match word {
            "--all" => all = true,
            "--json" => json = true,
            "--git" => commit = Some(*words.next().ok_or("--git needs a commit, a tag or a branch")?),
            "--back" => {
                let n: usize = words.next().and_then(|n| n.parse().ok()).ok_or("--back needs the number of a version")?;
                back = Some(n);
            }
            _ if word.starts_with("--") => return Err(format!("unknown option {word}").into()),
            _ if other.is_none() => other = Some(word),
            _ => return Err(format!("what is {word}?").into()),
        }
    }
    let path = Path::new(file);
    let (old, new, since) = match (other, commit, back) {
        (Some(new), None, None) => (State::open(path)?, State::open(Path::new(new))?, None),
        (Some(_), ..) => return Err("two files need neither --git nor --back".into()),
        (None, Some(commit), None) => (State::of_git(path, commit)?, State::open(path)?, Some(commit.to_owned())),
        (None, None, None) if !commits(path, 1).is_empty() => {
            (State::of_git(path, "HEAD")?, State::open(path)?, Some("the last commit".to_owned()))
        }
        (None, None, back) => {
            let store = Store::here().ok_or("there is no folder to keep versions in")?;
            let version = store.versions(path).into_iter().nth(back.unwrap_or(1).checked_sub(1).ok_or("versions count from 1")?);
            let version = version.ok_or("there is no such earlier version. Name two files, or a commit with --git")?;
            (State::of_texts(path, version.read()?)?, State::open(path)?, Some(version.age().to_lowercase()))
        }
        _ => return Err("take either --git or --back".into()),
    };
    let found = between(&old, &new)?;
    let shown: Vec<&Change> = found.iter().filter(|c| all || !c.only_looks).collect();
    if json {
        println!("{}", as_json(&shown));
        return Ok(ExitCode::SUCCESS);
    }
    if let Some(since) = since {
        println!("since {since}:");
    }
    let mut kind = None;
    for c in &shown {
        if kind != Some(c.kind) {
            println!("{}", c.kind.name());
            kind = Some(c.kind);
        }
        let sign = match c.did {
            Did::Added => '+',
            Did::Removed => '-',
            Did::Changed => ' ',
        };
        let words = if c.words.is_empty() { String::new() } else { format!(": {}", c.words) };
        println!("  {sign} {}{words}", c.name);
    }
    let shown: Vec<Change> = shown.into_iter().cloned().collect();
    println!("{}", summary(&shown));
    match found.len() - shown.len() {
        0 => {}
        n => println!("{n} more only look different: --all shows them"),
    }
    Ok(ExitCode::SUCCESS)
}

fn as_json(all: &[&Change]) -> String {
    let text = |s: &str| {
        let mut out = String::from("\"");
        for c in s.chars() {
            match c {
                '"' | '\\' => out.extend(['\\', c]),
                c if c < ' ' => out += &format!("\\u{:04x}", c as u32),
                c => out.push(c),
            }
        }
        out + "\""
    };
    let one = |c: &&Change| {
        let did = match c.did {
            Did::Added => "added",
            Did::Removed => "removed",
            Did::Changed => "changed",
        };
        let (kind, name, words) = (text(c.kind.name()), text(&c.name), text(&c.words));
        format!("{{\"kind\": {kind}, \"did\": \"{did}\", \"name\": {name}, \"words\": {words}, \"only_looks\": {}}}", c.only_looks)
    };
    format!("[{}]", all.iter().map(one).collect::<Vec<_>>().join(",\n "))
}
