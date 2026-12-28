//! `ecad skill`: what an AI has to know to use this program, and a way to let AI programs know of it.

use crate::Outcome;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// A skill in the open format of <https://agentskills.io>: its name, and the text of its `SKILL.md`.
#[derive(Clone, Copy)]
pub struct Skill {
    pub name: &'static str,
    pub text: &'static str,
}

/// How to make boards without a window.
pub const BOARDS: Skill = Skill { name: "ecad", text: include_str!("../../../.agents/skills/ecad/SKILL.md") };

/// Where AI programs look for the skills of a person: Codex, Gemini CLI, Cursor and others in the first,
/// Claude Code in the second.
const PLACES: [&str; 2] = [".agents/skills", ".claude/skills"];

/// Stands in each file that we put there. A file without it is somebody's own.
const OURS: &str = "<!-- put here by `ecad skill --install`, `ecad skill --remove` takes it away -->";

pub fn run(words: &[&str]) -> Outcome {
    let home = std::env::home_dir().filter(|h| h.is_absolute()).ok_or("this computer has no home folder for you");
    skill(words, &[BOARDS], home.as_deref().map_err(|e| (*e).to_owned()))
}

/// The same for a program that has this command in it and knows more skills. The first is the one that is
/// meant when nobody names one.
pub fn skill(words: &[&str], all: &[Skill], home: Result<&Path, String>) -> Outcome {
    let known = || all.iter().map(|s| s.name).collect::<Vec<_>>().join(", ");
    match words {
        [] => print!("{}", all.first().ok_or("there is no skill")?.text),
        ["--install"] => {
            let own = std::env::current_exe().map_err(|e| e.to_string())?;
            for file in install(all, home?, &own)? {
                println!("{}", file.display());
            }
            println!("AI programs on this computer now know: {}. Start them again if they are open.", known());
        }
        ["--remove"] => {
            let gone = remove(all, home?)?;
            println!("{}", if gone == 0 { "there was none" } else { "AI programs no longer know of it" });
        }
        [name] => match all.iter().find(|s| s.name == *name) {
            Some(skill) => print!("{}", skill.text),
            None => return Err(format!("there is no skill {name}, only {}", known()).into()),
        },
        _ => return Err("usage: ecad skill [NAME | --install | --remove]".into()),
    }
    Ok(ExitCode::SUCCESS)
}

fn files<'a>(all: &'a [Skill], home: &'a Path) -> impl Iterator<Item = (&'a Skill, PathBuf)> {
    all.iter().flat_map(move |s| PLACES.iter().map(move |p| (s, home.join(p).join(s.name).join("SKILL.md"))))
}

/// Whether a file is there that we did not put there.
fn is_foreign(file: &Path) -> Result<bool, String> {
    match std::fs::read_to_string(file) {
        Ok(text) => Ok(!text.contains(OURS)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("{}: {e}", file.display())),
    }
}

/// Only the head is written, and that the rest is to be asked for: so it always fits the version that is
/// installed, also after an update.
fn install(all: &[Skill], home: &Path, own: &Path) -> Result<Vec<PathBuf>, String> {
    for (_, file) in files(all, home) {
        if is_foreign(&file)? {
            return Err(format!("{} is not from this program, so it stays\n  fix: move it away first", file.display()));
        }
    }
    let mut done = Vec::new();
    for (skill, file) in files(all, home) {
        let head = skill.text.split_inclusive("\n---\n").next().unwrap_or_default();
        let name = skill.name;
        let text = format!(
            "{head}\n{OURS}\n\nRun `ecad skill {name}` now, read all that it prints, and work by it. It fits the version that is\n\
             installed. If `ecad` is not found, the same program is here: `\"{}\" skill {name}`.\n",
            own.display()
        );
        let folder = file.parent().ok_or("no folder")?;
        std::fs::create_dir_all(folder).and_then(|()| std::fs::write(&file, text)).map_err(|e| format!("{}: {e}", file.display()))?;
        done.push(file);
    }
    Ok(done)
}

fn remove(all: &[Skill], home: &Path) -> Result<usize, String> {
    let mut gone = 0;
    for (_, file) in files(all, home) {
        if !file.exists() || is_foreign(&file)? {
            continue;
        }
        std::fs::remove_file(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        // Stays if somebody has put something of their own beside it.
        let _ = file.parent().map(std::fs::remove_dir);
        gone += 1;
    }
    Ok(gone)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_comes_and_goes_and_leaves_what_is_not_ours() {
        let home = std::env::temp_dir().join(format!("ecad-skill-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let own = Path::new("/somewhere/ecad");
        let done = install(&[BOARDS], &home, own).unwrap();
        assert_eq!(done.len(), 2);
        assert_eq!(install(&[BOARDS], &home, own).unwrap(), done, "a second time");
        let text = std::fs::read_to_string(&done[1]).unwrap();
        assert!(done[1].ends_with(".claude/skills/ecad/SKILL.md"));
        assert!(text.starts_with("---\nname: ecad\ndescription: ") && text.contains("`ecad skill ecad`"), "{text}");
        assert!(text.matches("\n---\n").count() == 1 && text.len() < 1500, "{text}");
        assert_eq!(remove(&[BOARDS], &home).unwrap(), 2);
        assert!(!done[0].parent().unwrap().exists());

        std::fs::create_dir_all(done[1].parent().unwrap()).unwrap();
        std::fs::write(&done[1], "my own").unwrap();
        assert!(install(&[BOARDS], &home, own).unwrap_err().contains("stays"));
        assert!(!done[0].exists(), "half of it was put there");
        assert_eq!(remove(&[BOARDS], &home).unwrap(), 0);
        assert_eq!(std::fs::read_to_string(&done[1]).unwrap(), "my own");
        std::fs::remove_dir_all(&home).unwrap();
    }

    /// What every reader of the format insists on.
    #[test]
    fn the_head_is_as_the_format_wants_it() {
        let head = BOARDS.text.strip_prefix("---\nname: ecad\ndescription: ").unwrap().split("\n---\n").next().unwrap();
        assert!(head.len() < 1024 && !head.contains('\n') && !head.contains(": "), "{head}");
    }
}
