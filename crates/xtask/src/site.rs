//! `cargo run -p xtask -- site`: the website, with the user guide in it.
//!
//! The pages of the guide stay where people read them on GitHub (`docs/`), in the order of
//! `docs/SUMMARY.md`. This copies them into `target/site/source` beside the theme (`site/`), points
//! their links at the website, and runs `zola` (the pages) and `pagefind` (the search). Both are
//! programs in Rust and have to be in the PATH. The result is `target/site/html`, which any server
//! for plain files can show.
//!
//! Its address and that of the repository stand in `site/config.toml`, and nowhere else.
//! `--base ADDRESS` builds it for another address, such as a server on your own computer.

use std::error::Error;
use std::fmt::Write;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

struct Page {
    /// Below `docs/`, such as `guide/install.md`.
    source: PathBuf,
    /// Its name in the menu.
    title: String,
    group: String,
}

impl Page {
    /// The name of its file in the content of the website, and so of its address.
    fn name(&self) -> String {
        let stem = self.source.file_stem().unwrap_or_default().to_string_lossy();
        if stem == "README" { "_index".into() } else { stem.into_owned() }
    }
}

pub fn build(root: &Path, args: &[&str]) -> Result<(), Box<dyn Error>> {
    let config = fs::read_to_string(root.join("site/config.toml"))?;
    let repository = setting(&config, "repository")?;
    let base = match args {
        [] => setting(&config, "base_url")?,
        ["--base", base] => base.trim_end_matches('/'),
        _ => return Err("usage: xtask site [--base ADDRESS]".into()),
    };
    let out = root.join("target/site");
    let source = out.join("source");
    if source.exists() {
        fs::remove_dir_all(&source)?;
    }
    copy(&root.join("site"), &source)?;
    copy(&root.join("docs/pictures"), &source.join("static/pictures"))?;

    let docs = root.join("docs");
    let pages = contents(&fs::read_to_string(docs.join("SUMMARY.md"))?);
    let folder = source.join("content/docs");
    fs::create_dir_all(&folder)?;
    for (at, page) in pages.iter().enumerate() {
        let text = fs::read_to_string(docs.join(&page.source))?;
        let text = with_head(&text, page, at, |link| point(link, page, &pages, base, repository))
            .ok_or_else(|| format!("{}: no title in the first line", page.source.display()))?;
        fs::write(folder.join(page.name() + ".md"), text)?;
    }

    let html = out.join("html");
    run(Command::new("zola").arg("--root").arg(&source).args(["build", "--force"]).args([
        "--base-url",
        base,
        "--output-dir",
    ]).arg(&html))?;
    run(Command::new("pagefind").arg("--site").arg(&html))?;
    println!("{}", html.display());
    Ok(())
}

/// The text that `name = "..."` sets in the configuration of the website.
fn setting<'a>(config: &'a str, name: &str) -> Result<&'a str, String> {
    let value = config.lines().find_map(|l| l.strip_prefix(name)?.trim_start().strip_prefix('='));
    let value = value.map(|v| v.trim().trim_matches('"')).filter(|v| !v.is_empty());
    value.ok_or_else(|| format!("site/config.toml: {name} is missing"))
}

/// The pages that the table of contents lists.
fn contents(summary: &str) -> Vec<Page> {
    let mut group = String::new();
    let mut pages = Vec::new();
    for line in summary.lines() {
        if let Some(name) = line.strip_prefix("# ") {
            group = name.trim().to_owned();
        }
        let link = line.trim_start().trim_start_matches("- ");
        if let Some((title, path)) = link.strip_prefix('[').and_then(|l| l.split_once("](")) {
            pages.push(Page {
                source: path.trim_end().trim_end_matches(')').into(),
                title: title.to_owned(),
                group: group.clone(),
            });
        }
    }
    pages
}

/// The page with what Zola wants to know about it in front, and with its links changed.
fn with_head(text: &str, page: &Page, at: usize, link: impl Fn(&str) -> String) -> Option<String> {
    let (title, body) = text.strip_prefix("# ")?.split_once('\n')?;
    let mut out = String::from("+++\n");
    let about = body.split("\n\n").map(str::trim).find(|p| !p.is_empty()).unwrap_or_default();
    let is_text = about.starts_with(|c: char| c.is_alphanumeric());
    let about = if is_text { plain(about) } else { String::new() };
    writeln!(out, "title = {title:?}\ndescription = {about:?}").ok()?;
    if page.name() == "_index" {
        writeln!(out, "sort_by = \"weight\"\ntemplate = \"docs.html\"\npage_template = \"docs.html\"").ok()?;
    } else {
        writeln!(out, "weight = {at}").ok()?;
    }
    writeln!(out, "[extra]\nmenu = {:?}\ngroup = {:?}", page.title, page.group).ok()?;
    writeln!(out, "source = {:?}\n+++", page.source.to_string_lossy()).ok()?;

    let mut is_code = false;
    for line in body.lines() {
        is_code ^= line.starts_with("```");
        if is_code {
            out.push_str(line);
        } else {
            let mut rest = line;
            while let Some((before, after)) = rest.split_once("](") {
                let (target, after) = after.split_once(')').unwrap_or((after, ""));
                write!(out, "{before}]({})", link(target)).ok()?;
                rest = after;
            }
            out.push_str(rest);
        }
        out.push('\n');
    }
    Some(out)
}

/// Text without the marks of Markdown, in one line.
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("](") {
        out.push_str(before);
        rest = after.split_once(')').map_or("", |(_, r)| r);
    }
    out.push_str(rest);
    out.replace(['*', '`', '['], "").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Where a link of the guide leads on the website: to a page of it, to a picture, or to the
/// repository.
fn point(link: &str, from: &Page, pages: &[Page], base: &str, repository: &str) -> String {
    if link.starts_with('#') || link.contains("://") {
        return link.to_owned();
    }
    let (path, anchor) = link.split_once('#').map_or((link, None), |(p, a)| (p, Some(a)));
    let mut target = PathBuf::from("docs");
    target.extend(from.source.parent());
    for part in Path::new(path).components() {
        match part {
            Component::ParentDir => drop(target.pop()),
            Component::Normal(name) => target.push(name),
            _ => {}
        }
    }
    let inside = target.strip_prefix("docs").ok();
    let mut to = if let Some(page) = pages.iter().find(|p| Some(p.source.as_path()) == inside) {
        format!("@/docs/{}.md", page.name())
    } else if inside.is_some_and(|i| i.starts_with("pictures")) {
        format!("{base}/{}", web(inside.unwrap_or(&target)))
    } else {
        format!("{repository}/blob/main/{}", web(&target))
    };
    if let Some(anchor) = anchor {
        write!(to, "#{anchor}").expect("text can be written");
    }
    to
}

/// A path as it is in an address, also when the website is made on Windows.
fn web(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn copy(from: &Path, to: &Path) -> Result<(), Box<dyn Error>> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn run(command: &mut Command) -> Result<(), Box<dyn Error>> {
    let name = command.get_program().to_string_lossy().into_owned();
    let end = command.status().map_err(|e| format!("{name}: {e}. Is it installed?"))?;
    if end.success() { Ok(()) } else { Err(format!("{name}: {end}").into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUMMARY: &str = "# Falkonda\n\n[Welcome](README.md)\n\n# Start\n\n- [Install](guide/install.md)\n";

    #[test]
    fn links_lead_to_the_website_or_to_the_repository() {
        let pages = contents(SUMMARY);
        let at = |link| point(link, &pages[1], &pages, "https://a.b/c", "https://g.h/r");
        assert_eq!(at("install.md#build"), "@/docs/install.md#build");
        assert_eq!(at("../README.md"), "@/docs/_index.md");
        assert_eq!(at("../pictures/a.webp"), "https://a.b/c/pictures/a.webp");
        assert_eq!(at("../../LICENSE"), "https://g.h/r/blob/main/LICENSE");
        assert_eq!(at("https://x.y"), "https://x.y");
        assert_eq!(at("#here"), "#here");
    }

    #[test]
    fn addresses_come_from_the_configuration() {
        let config = "base_url = \"https://a.b/c\"\n[extra]\nrepository = \"https://g.h/r\"\n";
        assert_eq!(setting(config, "base_url").unwrap(), "https://a.b/c");
        assert_eq!(setting(config, "repository").unwrap(), "https://g.h/r");
        assert!(setting(config, "other").is_err());
    }

    #[test]
    fn a_page_gets_its_title_and_group() {
        let pages = contents(SUMMARY);
        let text = "# Install it\n\nRuns on [Linux](a.md).\n\n```sh\necho [a](b)\n```\n";
        let page = with_head(text, &pages[1], 1, |_| "x".into()).unwrap();
        assert!(page.contains("title = \"Install it\"\ndescription = \"Runs on Linux.\""), "{page}");
        assert!(page.contains("group = \"Start\""));
        assert!(page.contains("[Linux](x)") && page.contains("echo [a](b)"));
    }
}
