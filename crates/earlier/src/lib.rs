//! Keeps what the files of a design were before they are saved over, so that nobody loses a
//! finished board to a new layout.
//!
//! All of it lies in a folder of the program's own, far from the projects. Each design has a folder
//! there, with the contents of files under a name made from what is in them, so that the same thing
//! is kept once, and with one small list for each version.

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const HOUR: u64 = 3600;
const DAY: u64 = 24 * HOUR;
/// The newest ones stay, however close together they are.
const NEWEST: usize = 10;
/// More than this many are never kept of one design.
const MOST: usize = 60;
/// A design whose files are gone is forgotten after this many seconds.
const GONE: u64 = 90 * DAY;

/// Where versions are kept.
#[derive(Clone, Debug)]
pub struct Store {
    root: PathBuf,
}

/// The files of a design as they once were.
#[derive(Clone, Debug, PartialEq)]
pub struct Version {
    /// When it was saved.
    pub when: SystemTime,
    /// What was done to it afterwards, before it was saved over.
    pub then: Vec<String>,
    /// Each file, and where its contents lie.
    files: Vec<(PathBuf, PathBuf)>,
    list: PathBuf,
}

/// What is to be kept: a file and what is in it.
pub type Content = (PathBuf, Vec<u8>);

impl Store {
    pub fn at(root: impl Into<PathBuf>) -> Store {
        Store { root: root.into() }
    }

    /// The usual place, beside what else the program keeps for itself.
    pub fn here() -> Option<Store> {
        let dir = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        let base = if cfg!(windows) {
            dir("APPDATA")?
        } else if cfg!(target_os = "macos") {
            dir("HOME")?.join("Library/Application Support")
        } else {
            dir("XDG_STATE_HOME").or_else(|| Some(dir("HOME")?.join(".local/state")))?
        };
        Some(Store::at(base.join("ecad").join("earlier")))
    }

    fn folder(&self, design: &Path) -> PathBuf {
        self.root.join(format!("{:016x}", hash(whole(design).as_os_str().as_encoded_bytes())))
    }

    /// Keeps the files of a design as they are on the disk now. Those that are not there are left
    /// out. Says whether this is a version that was not kept yet.
    pub fn keep(&self, design: &Path, files: &[PathBuf], then: &[String]) -> io::Result<bool> {
        let mut found = Vec::new();
        let mut when = UNIX_EPOCH;
        for path in files {
            match fs::read(path) {
                Ok(text) => {
                    when = when.max(fs::metadata(path)?.modified()?);
                    found.push((path.clone(), text));
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        self.keep_as(design, &found, when, then)
    }

    /// The same for contents that may be in no file.
    pub fn keep_as(
        &self,
        design: &Path,
        files: &[Content],
        when: SystemTime,
        then: &[String],
    ) -> io::Result<bool> {
        if files.is_empty() {
            return Ok(false);
        }
        let folder = self.folder(design);
        fs::create_dir_all(&folder)?;
        // Two programs may save the same design.
        let lock = File::create(folder.join("lock"))?;
        lock.lock()?;
        let mut names = Vec::new();
        for (path, text) in files {
            let name = format!("{:016x}-{:x}.gz", hash(text), text.len());
            let place = folder.join(&name);
            if !place.is_file() {
                let mut packed = GzEncoder::new(Vec::new(), Compression::fast());
                packed.write_all(text)?;
                put(&place, &packed.finish()?)?;
            }
            names.push((whole(path), place));
        }
        let known = read_all(&folder);
        // Saved twice without a change, or gone back to.
        if known.first().is_some_and(|v| v.files == names) {
            return Ok(false);
        }
        let seconds = when.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let mut text = format!("saved {seconds}\n");
        for label in then {
            text += &format!("then {}\n", label.replace('\n', " "));
        }
        for (path, place) in &names {
            let (Some(path), Some(name)) = (path.to_str(), place.file_name()) else {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, "a path that is no text"));
            };
            if path.contains('\n') {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, "a line break in a path"));
            }
            text += &format!("file {} {path}\n", name.to_string_lossy());
        }
        text += "end\n";
        // The order in which they were kept, whatever the clock of the files says.
        let number = known.iter().filter_map(|v| number(&v.list)).max().map_or(1, |n| n + 1);
        put(&folder.join(format!("{number:08}.version")), text.as_bytes())?;
        thin_out(&folder);
        self.forget_gone();
        Ok(true)
    }

    /// The versions of a design, the one kept last first.
    pub fn versions(&self, design: &Path) -> Vec<Version> {
        read_all(&self.folder(design))
    }

    /// Takes away what is left of designs that are no longer there, a good while after.
    fn forget_gone(&self) {
        for dir in fs::read_dir(&self.root).into_iter().flatten().flatten() {
            let all = read_all(&dir.path());
            let is_gone = all.iter().flat_map(|v| &v.files).all(|(path, _)| !path.exists());
            let last = fs::metadata(dir.path()).and_then(|m| m.modified());
            // Nobody comes back for what was made for a moment only.
            let brief = whole(&std::env::temp_dir());
            let was_brief = all.iter().flat_map(|v| &v.files).all(|(p, _)| p.starts_with(&brief));
            let wait = if was_brief { HOUR } else { GONE };
            if !all.is_empty() && is_gone && last.is_ok_and(|t| age(t) > wait) {
                let _ = fs::remove_dir_all(dir.path());
            }
        }
    }
}

impl Version {
    /// The files and what was in them.
    pub fn read(&self) -> io::Result<Vec<(PathBuf, String)>> {
        let read = |(path, place): &(PathBuf, PathBuf)| {
            let mut text = String::new();
            GzDecoder::new(File::open(place)?).read_to_string(&mut text)?;
            Ok((path.clone(), text))
        };
        self.files.iter().map(read).collect()
    }

    /// Whether the files still say the same, so that going back would change nothing.
    pub fn is_now(&self) -> bool {
        let same = |(path, text): &(PathBuf, String)| fs::read(path).is_ok_and(|now| now == text.as_bytes());
        self.read().is_ok_and(|files| files.iter().all(same))
    }

    /// How long ago it was saved, in words.
    pub fn age(&self) -> String {
        ago(self.when)
    }

    /// What was done to it afterwards, in a few words. Empty if that is not known.
    pub fn then(&self) -> String {
        let mut seen: Vec<&str> = Vec::new();
        for label in &self.then {
            if !seen.contains(&label.as_str()) {
                seen.push(label);
            }
        }
        match seen.len() {
            0 => String::new(),
            1..=3 => format!("Before: {}", seen.join(", ")),
            n => format!("Before: {}, and {} more", seen[..2].join(", "), n - 2),
        }
    }
}

/// How long ago that was, in words.
pub fn ago(when: SystemTime) -> String {
    let minutes = age(when) / 60;
    let (n, unit) = match minutes {
        0 => return "Less than a minute ago".to_owned(),
        m if m < 60 => (m, "minute"),
        m if m < 48 * 60 => (m / 60, "hour"),
        m => (m / 60 / 24, "day"),
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

fn age(t: SystemTime) -> u64 {
    t.elapsed().unwrap_or_default().as_secs()
}

/// The same file has the same name from every folder and through links. On Windows without `\\?\` before
/// it, as `Design` names its pages: else no page that was kept is found again.
fn whole(path: &Path) -> PathBuf {
    // A file that is being replaced, or is not there yet, still has its folder.
    let by_folder = || {
        let (folder, name) = (path.parent()?, path.file_name()?);
        let folder = if folder.as_os_str().is_empty() { Path::new(".") } else { folder };
        Some(dunce::canonicalize(folder).ok()?.join(name))
    };
    dunce::canonicalize(path)
        .ok()
        .or_else(by_folder)
        .or_else(|| std::path::absolute(path).ok())
        .unwrap_or_else(|| path.to_owned())
}

/// FNV-1a. The names have to be the same in every version of this program.
fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3))
}

/// A whole file or none.
fn put(path: &Path, text: &[u8]) -> io::Result<()> {
    let new = path.with_extension("new");
    let mut file = File::create(&new)?;
    file.write_all(text)?;
    file.sync_all()?;
    fs::rename(new, path)
}

fn number(list: &Path) -> Option<u64> {
    list.file_stem()?.to_str()?.parse().ok()
}

/// The versions as files, the one kept last first.
fn lists(folder: &Path) -> Vec<PathBuf> {
    let files = fs::read_dir(folder).into_iter().flatten().flatten().map(|f| f.path());
    let mut lists: Vec<_> =
        files.filter(|p| p.extension().is_some_and(|e| e == "version")).collect();
    lists.sort_by_key(|p| std::cmp::Reverse(number(p)));
    lists
}

fn read_all(folder: &Path) -> Vec<Version> {
    lists(folder).iter().filter_map(|l| understand(l)).collect()
}

fn understand(list: &Path) -> Option<Version> {
    let text = fs::read_to_string(list).ok()?;
    let mut v =
        Version { when: UNIX_EPOCH, then: Vec::new(), files: Vec::new(), list: list.to_owned() };
    for line in text.strip_suffix("end\n")?.lines() {
        match line.split_once(' ')? {
            ("saved", t) => v.when += Duration::from_secs(t.parse().ok()?),
            ("then", label) => v.then.push(label.to_owned()),
            ("file", rest) => {
                let (name, path) = rest.split_once(' ')?;
                v.files.push((path.into(), list.with_file_name(name)));
            }
            _ => {}
        }
    }
    (!v.files.is_empty() && v.files.iter().all(|f| f.1.is_file())).then_some(v)
}

/// Of old versions one stays for each hour, then for each day, then for each month.
fn thin_out(folder: &Path) {
    let all = read_all(folder);
    let mut taken = HashSet::new();
    let mut stay = HashSet::new();
    for (i, v) in all.iter().enumerate() {
        let at = v.when.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let slot = match age(v.when) {
            a if a < DAY => (0, at / HOUR),
            a if a < 60 * DAY => (1, at / DAY),
            _ => (2, at / (30 * DAY)),
        };
        if (taken.insert(slot) || i < NEWEST) && stay.len() < MOST {
            stay.insert(i);
        }
    }
    // One that cannot be read right now may be fine later, so what it needs has to stay.
    let is_new = |l: &PathBuf| fs::metadata(l).and_then(|m| m.modified()).is_ok_and(|t| age(t) < DAY);
    if lists(folder).iter().filter(|l| !all.iter().any(|v| v.list == **l)).any(is_new) {
        return;
    }
    let mut used = HashSet::new();
    for (i, v) in all.iter().enumerate() {
        if stay.contains(&i) {
            used.extend(v.files.iter().map(|f| f.1.clone()));
        } else {
            let _ = fs::remove_file(&v.list);
        }
    }
    for file in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = file.path();
        if path.extension().is_some_and(|e| e == "gz") && !used.contains(&path) {
            let _ = fs::remove_file(path);
        }
    }
}
