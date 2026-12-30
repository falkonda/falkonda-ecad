//! A design as it was at some time: from its files, from texts that were kept, or from a commit of git.

use crate::{Change, boards, designs, rules};
use ecad_board::Board;
use ecad_schematic::{Design, Page};
use std::path::{Path, PathBuf};
use std::process::Command;

pub enum What {
    Board(Box<Board>),
    Pages(Box<Design>),
}

pub struct State {
    pub what: What,
    /// The text of the project file, which holds the rules. None if it is not known what it was.
    pub project: Option<String>,
}

/// A state that git keeps.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Commit {
    pub id: String,
    /// Seconds since 1970.
    pub when: u64,
    pub title: String,
}

fn is_schematic(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "kicad_sch")
}

impl State {
    /// The files as they are on the disk.
    pub fn open(path: &Path) -> Result<State, String> {
        let say = |e: String| format!("{}: {e}", path.display());
        let what = if is_schematic(path) {
            What::Pages(Box::new(Design::load(path).map_err(|e| say(e.to_string()))?))
        } else {
            What::Board(Box::new(Board::open(path).map_err(|e| say(e.to_string()))?))
        };
        Ok(State { what, project: std::fs::read_to_string(path.with_extension("kicad_pro")).ok() })
    }

    /// The design at `path` with these texts instead of what is in its files.
    pub fn of_texts(path: &Path, texts: Vec<(PathBuf, String)>) -> Result<State, String> {
        // Pages are looked up by their whole names.
        let whole = |p: &Path| dunce::canonicalize(p).unwrap_or_else(|_| p.to_owned());
        let path = whole(path);
        let (mut known, mut project, mut board) = (Vec::new(), None, None);
        for (name, text) in texts {
            let name = whole(&name);
            match name.extension().and_then(|e| e.to_str()) {
                Some("kicad_sch") => known.push((name.clone(), Page::parse(text).map_err(|e| format!("{}: {e}", name.display()))?)),
                Some("kicad_pro") if name == path.with_extension("kicad_pro") => project = Some(text),
                Some("kicad_pcb") if name == path => board = Some(text),
                _ => {}
            }
        }
        let what = if is_schematic(&path) {
            if !known.iter().any(|k| k.0 == path) {
                return Err("it was not there yet".to_owned());
            }
            What::Pages(Box::new(Design::load_with(&path, known).map_err(|e| e.to_string())?))
        } else {
            What::Board(Box::new(Board::open_as(&path, board.ok_or("it was not there yet")?).map_err(|e| e.to_string())?))
        };
        Ok(State { what, project })
    }

    /// The design as it was in a commit, such as `HEAD~1`, a tag or a branch.
    pub fn of_git(path: &Path, commit: &str) -> Result<State, String> {
        State::of_texts(path, git_texts(path, commit)?).map_err(|e| format!("{} in {commit}: {e}", path.display()))
    }
}

/// The files of a design as they were in a commit.
pub fn git_texts(path: &Path, commit: &str) -> Result<Vec<(PathBuf, String)>, String> {
    if commit.starts_with('-') || commit.contains(':') {
        return Err(format!("{commit} is no commit"));
    }
    let folder = folder(path);
    // Alike with those from git, also without a folder in front.
    let path = &folder.join(path.file_name().ok_or("this is no file")?);
    let list = git(&folder, &["ls-tree", "-r", "-z", "--name-only", commit, "--", "."])?;
    let mut texts = Vec::new();
    for name in list.split('\0').filter(|n| !n.is_empty()) {
        let file = folder.join(name);
        // A board needs no pages, and pages no boards.
        let is_wanted = file.with_extension("") == path.with_extension("") && !name.ends_with(".kicad_prl")
            || is_schematic(path) && is_schematic(&file);
        if is_wanted && [".kicad_sch", ".kicad_pcb", ".kicad_pro"].iter().any(|e| name.ends_with(e)) {
            texts.push((file, git(&folder, &["show", "--no-textconv", &format!("{commit}:./{name}")])?));
        }
    }
    Ok(texts)
}

/// What is different in `new`, seen from `old`.
pub fn between(old: &State, new: &State) -> Result<Vec<Change>, String> {
    let mut all = match (&old.what, &new.what) {
        (What::Board(a), What::Board(b)) => boards(a, b),
        (What::Pages(a), What::Pages(b)) => designs(a, b),
        _ => return Err("a board and a schematic cannot be compared: take two boards or two schematics".to_owned()),
    };
    if let (Some(a), Some(b), What::Board(_)) = (&old.project, &new.project, &new.what) {
        all.extend(rules(a, b));
    }
    Ok(crate::in_order(all))
}

fn folder(path: &Path) -> PathBuf {
    path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")).to_owned()
}

fn git(folder: &Path, words: &[&str]) -> Result<String, String> {
    let out = Command::new("git").arg("-C").arg(folder).args(words).output().map_err(|e| format!("git cannot be started: {e}"))?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        return Err(format!("git says: {}", why.lines().next().unwrap_or("no")));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The newest commits that changed this design, the newest first. None if git doesn't keep it.
pub fn commits(path: &Path, most: usize) -> Vec<Commit> {
    let folder = folder(path);
    let count = format!("-n{most}");
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let board = format!("{stem}.kicad_pcb");
    let mut words = vec!["log", &count, "--format=%h%x00%ct%x00%s", "--"];
    if is_schematic(path) { words.push("*.kicad_sch") } else { words.push(&board) }
    let Ok(all) = git(&folder, &words) else { return Vec::new() };
    let one = |l: &str| {
        let mut parts = l.splitn(3, '\0');
        Some(Commit { id: parts.next()?.to_owned(), when: parts.next()?.parse().ok()?, title: parts.next()?.to_owned() })
    };
    all.lines().filter_map(one).collect()
}

/// The files of a design as they are on the disk, without its project.
pub fn file_texts(path: &Path) -> Result<Vec<(PathBuf, String)>, String> {
    if is_schematic(path) {
        let design = Design::load(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let used = design.pages.iter().enumerate().filter(|(i, _)| design.is_used(*i));
        return Ok(used.map(|(_, (p, page))| (p.clone(), page.doc.write(Default::default()))).collect());
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(vec![(path.to_owned(), text)])
}

/// The other side of a merge that git could not finish, if there is one.
pub fn other_side(path: &Path) -> Option<String> {
    let id = git(&folder(path), &["rev-parse", "--short", "-q", "--verify", "MERGE_HEAD"]).ok()?;
    Some(id.trim().to_owned()).filter(|i| !i.is_empty())
}
