//! What somebody writes into the form for a new part on GitHub.

/// The files have to lie there, so that nobody can make the check load something else.
const FILES: &str = "https://github.com/user-attachments/files/";
const MOST: usize = 10;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Request {
    pub maker: String,
    pub files: Vec<String>,
}

/// Reads the text of an issue: `### Maker` with the name below it, and links to files anywhere.
pub fn read(text: &str) -> Result<Request, String> {
    let mut lines = text.lines().map(str::trim);
    let is_title = |l: &str| l.strip_prefix("###").is_some_and(|t| t.trim().eq_ignore_ascii_case("maker"));
    lines.find(|l| is_title(l)).ok_or("the form has no maker")?;
    let maker = lines.find(|l| !l.is_empty()).filter(|l| !l.starts_with('#')).unwrap_or_default();
    let maker: String = maker.chars().filter(|c| !c.is_control() && !"<>`$\\\"".contains(*c)).take(60).collect();
    if crate::Collection::library_of(&maker).is_none() || maker == "_No response_" {
        return Err("the form does not say who makes the part".to_owned());
    }
    let mut files: Vec<String> = Vec::new();
    for (at, _) in text.match_indices(FILES) {
        let is_plain = |c: char| c.is_ascii_alphanumeric() || "/._-+%".contains(c);
        let end = text[at + FILES.len()..].find(|c| !is_plain(c)).unwrap_or(text.len() - at - FILES.len());
        let rest = text[at + FILES.len()..][..end].trim_end_matches('.');
        let file = format!("{FILES}{rest}");
        let is_number = rest.split('/').next().is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        if is_number && !rest.contains("..") && rest.to_lowercase().ends_with(".zip") && !files.contains(&file) {
            files.push(file);
        }
    }
    match files.len() {
        0 => Err("there is no zip file in the form. Drop the file that Falkonda made on it".to_owned()),
        n if n > MOST => Err(format!("{n} files are too many at once. Send {MOST} at most")),
        _ => Ok(Request { maker, files }),
    }
}
