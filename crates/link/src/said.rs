//! What a command is about to do to files, in words. A window that has them open finds the words and
//! shows them with the change. If they are lost, only the words are.

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Words that are older than this are about something else.
const FRESH: Duration = Duration::from_secs(60);

fn place() -> Option<PathBuf> {
    Some(crate::folder()?.with_file_name("said.json"))
}

fn real(files: &[PathBuf]) -> Vec<PathBuf> {
    files.iter().filter_map(|f| dunce::canonicalize(f).ok()).collect()
}

/// To be called before the files are written.
pub fn leave(files: &[PathBuf], words: &str) {
    if let Some(place) = place() {
        let _ = leave_at(&place, files, words);
    }
}

/// The words that were left about one of these files a moment ago.
pub fn about(files: &[PathBuf]) -> Option<String> {
    about_at(&place()?, files)
}

fn leave_at(place: &Path, files: &[PathBuf], words: &str) -> std::io::Result<()> {
    if let Some(folder) = place.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let when = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
    let new = place.with_extension(format!("{}.new", std::process::id()));
    std::fs::write(&new, json!({"files": real(files), "words": words, "when": when as u64}).to_string())?;
    std::fs::rename(&new, place)
}

fn about_at(place: &Path, files: &[PathBuf]) -> Option<String> {
    let said: Value = serde_json::from_str(&std::fs::read_to_string(place).ok()?).ok()?;
    let when = UNIX_EPOCH + Duration::from_millis(said["when"].as_u64()?);
    if SystemTime::now().duration_since(when).is_ok_and(|d| d > FRESH) {
        return None;
    }
    let files = real(files);
    let is_about = said["files"].as_array()?.iter().filter_map(Value::as_str).any(|f| files.iter().any(|o| o == Path::new(f)));
    let words = said["words"].as_str().filter(|w| is_about && !w.is_empty())?;
    Some(words.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_only_about_their_files() {
        let folder = std::env::temp_dir().join(format!("ecad-said-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (a, b, place) = (folder.join("a"), folder.join("b"), folder.join("said.json"));
        [&a, &b].map(|f| std::fs::write(f, "x").unwrap());
        leave_at(&place, std::slice::from_ref(&a), "Move the plug").unwrap();
        assert_eq!(about_at(&place, &[b.clone(), a]).as_deref(), Some("Move the plug"));
        assert_eq!(about_at(&place, &[b]), None);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
