//! The notices of everybody whose work is in the program: `NOTICES.txt`, which the downloads carry and
//! the program shows. The packages come from Cargo itself, the rest from the list below.
//!
//!     cargo run -p xtask -- notices           writes the file again, after a change of packages or data
//!     cargo run -p xtask -- notices --check   fails if something is missing in it
//!
//! A package without the text of its licence needs that text in `notices/NAME.txt`, from where it is made.

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

type Outcome<T> = Result<T, Box<dyn Error>>;

/// What the downloads are made from, and for which systems.
const PROGRAMS: [&str; 2] = ["ecad-app", "ecad-cli"];
const TARGETS: [&str; 2] = ["x86_64-unknown-linux-gnu", "x86_64-pc-windows-msvc"];

/// Work of others that is in our own folders.
struct Piece {
    name: &'static str,
    /// Below `crates`.
    texts: &'static [&'static str],
    /// The files it is about, below `crates` too. One that ends in `/` is a whole folder.
    of: &'static [&'static str],
}

const PIECES: [Piece; 11] = [
    Piece { name: "KiCad", texts: &["xtask/notices/kicad.txt"], of: &[] },
    Piece {
        name: "Curves, triangles and points in areas after KiCad",
        texts: &["xtask/notices/kicad-shapes.txt"],
        of: &[],
    },
    Piece {
        name: "Symbols and footprints of the KiCad libraries, and names of pins counted in them",
        texts: &["library/data/README.md", "library/data/LICENSE.md"],
        of: &["library/data/", "package/data/"],
    },
    Piece {
        name: "3D models of the KiCad libraries",
        texts: &["models/data/README.md", "models/data/LICENSE.md"],
        of: &["models/data/"],
    },
    Piece {
        name: "The typeface of the boards, Newstroke",
        texts: &["text/data/LICENSE.newstroke.txt"],
        of: &["text/data/"],
    },
    Piece {
        name: "The typefaces of the window: IBM Plex Sans, Inter, JetBrains Mono",
        texts: &[
            "app/fonts/IBMPlexSans-OFL.txt",
            "app/fonts/Inter-OFL.txt",
            "app/fonts/JetBrainsMono-OFL.txt",
        ],
        of: &["app/fonts/"],
    },
    Piece { name: "Simulation after ngspice", texts: &["sim/NOTICE"], of: &["sim/NOTICE"] },
    Piece {
        name: "Barcodes after Zint",
        texts: &["barcode/ZINT-LICENSE"],
        of: &["barcode/ZINT-LICENSE"],
    },
    Piece {
        name: "Triangles after delaunator",
        texts: &["connect/DELAUNATOR-LICENSE"],
        of: &["connect/DELAUNATOR-LICENSE"],
    },
    Piece {
        name: "Files of the ESP32-C6, by Espressif",
        texts: &["mcu/data/LICENSE.md", "mcu/data/LICENSE-APACHE"],
        of: &["mcu/data/"],
    },
    Piece {
        name: "What the helper learnt from open designs",
        texts: &["helper/data/README.md"],
        of: &["helper/data/"],
    },
];

struct Package {
    name: String,
    version: String,
    licence: String,
    home: String,
    folder: PathBuf,
}

pub fn run(root: &Path, check: bool) -> Outcome<()> {
    let text = write(root)?;
    let file = root.join("NOTICES.txt");
    if !check {
        std::fs::write(&file, &text)?;
        println!("{} ({} KB)", file.display(), text.len() / 1000);
    } else if std::fs::read_to_string(&file)?.replace("\r\n", "\n") != text {
        return Err("NOTICES.txt is out of date: cargo run -p xtask -- notices".into());
    }
    Ok(())
}

fn write(root: &Path) -> Outcome<String> {
    let crates = root.join("crates");
    all_known(&crates)?;
    let mut out = String::from(
        "Falkonda is free software under the GNU General Public License, version 3 or later. The work of many \
         others is in\nit. These are their notices, first of what is part of our own source, then of the packages \
         it is built with.\n",
    );
    for piece in &PIECES {
        heading(&mut out, piece.name);
        for text in piece.texts {
            let text = read(&crates.join(text))?;
            writeln!(out, "{text}\n")?;
        }
    }
    heading(&mut out, "The standard library of Rust");
    writeln!(out, "{}\n", read(&crates.join("xtask/notices/rust.txt"))?)?;

    // Many have the same text, which is there once.
    let mut texts: BTreeMap<String, (String, Vec<String>)> = BTreeMap::new();
    let packages = packages(root)?;
    heading(&mut out, &format!("The {} packages", packages.len()));
    for p in packages.values() {
        writeln!(out, "{} {}  {}  {}", p.name, p.version, p.licence, p.home)?;
        for text in texts_of(p, &crates.join("xtask/notices"))? {
            // Some only break their lines elsewhere.
            let same = text.split_whitespace().collect::<Vec<_>>().join(" ");
            let name = format!("{} {}", p.name, p.version);
            let of = &mut texts.entry(same).or_insert_with(|| (text, Vec::new())).1;
            if !of.contains(&name) {
                of.push(name);
            }
        }
    }
    let mut texts: Vec<_> = texts.into_values().collect();
    texts.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    for (text, of) in texts {
        writeln!(out, "\n{}\n{}\n\n{text}", "-".repeat(100), wrapped(&of))?;
    }
    Ok(out)
}

fn heading(out: &mut String, name: &str) {
    let line = "=".repeat(100);
    let _ = write!(out, "\n{line}\n{name}\n{line}\n\n");
}

/// Names in lines of a readable length.
fn wrapped(names: &[String]) -> String {
    let mut out = String::from("For");
    let mut long = out.len();
    for (i, name) in names.iter().enumerate() {
        let end = if i + 1 < names.len() { "," } else { ":" };
        if long + name.len() + 2 > 100 {
            out.push('\n');
            long = 0;
        } else {
            out.push(' ');
        }
        out += name;
        out += end;
        long += name.len() + 2;
    }
    out
}

/// A text with the ends of lines that we use.
fn read(file: &Path) -> Outcome<String> {
    let bytes = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n").replace(['\r', '\u{c}'], "\n");
    let lines: Vec<&str> = text.trim_start_matches('\u{feff}').lines().map(str::trim_end).collect();
    Ok(lines.join("\n").trim_matches('\n').to_owned())
}

/// Every font, every file of data and every licence in our folders has to belong to a piece.
fn all_known(crates: &Path) -> Outcome<()> {
    let mut unknown = Vec::new();
    let mut folders = vec![crates.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder)? {
            let path = entry?.path();
            let own = path.strip_prefix(crates)?.to_string_lossy().replace('\\', "/");
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let foreign = own.split('/').nth(1).is_some_and(|f| matches!(f, "data" | "fonts"))
                || is_licence(&name);
            let known = |of: &str| own == of || of.ends_with('/') && own.starts_with(of);
            if foreign && !PIECES.iter().flat_map(|p| p.of).any(|of| known(of)) {
                unknown.push(own);
            }
        }
    }
    if unknown.is_empty() {
        return Ok(());
    }
    Err(format!("whose work is this? Say so in xtask/src/notices.rs: {}", unknown.join(", ")).into())
}

/// All that is linked into the programs, on any of the systems.
fn packages(root: &Path) -> Outcome<BTreeMap<(String, String), Package>> {
    let mut all = BTreeMap::new();
    for target in TARGETS {
        let said = Command::new("cargo")
            .args(["metadata", "--format-version", "1", "--locked", "--filter-platform", target])
            .current_dir(root)
            .output()?;
        if !said.status.success() {
            return Err(String::from_utf8_lossy(&said.stderr).into_owned().into());
        }
        let said: Value = serde_json::from_slice(&said.stdout)?;
        let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
        let word = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let packages = list(&said["packages"]);
        let packages: BTreeMap<String, &Value> =
            packages.iter().map(|p| (word(&p["id"]), p)).collect();
        let nodes = list(&said["resolve"]["nodes"]);
        let nodes: BTreeMap<String, &Value> = nodes.iter().map(|n| (word(&n["id"]), n)).collect();
        let is_ours = |p: &Value| PROGRAMS.iter().any(|name| p["name"] == *name);
        let mut open: Vec<String> =
            packages.iter().filter(|(_, p)| is_ours(p)).map(|(id, _)| id.clone()).collect();
        let mut seen = BTreeSet::new();
        while let Some(id) = open.pop() {
            if !seen.insert(id.clone()) {
                continue;
            }
            let (Some(node), Some(p)) = (nodes.get(&id), packages.get(&id)) else {
                return Err(format!("Cargo does not know {id}").into());
            };
            for d in list(&node["deps"]) {
                // The others are for tests and for building.
                if list(&d["dep_kinds"]).iter().any(|k| k["kind"].is_null()) {
                    open.push(word(&d["pkg"]));
                }
            }
            let source = word(&p["source"]);
            if source.is_empty() {
                continue;
            }
            let (name, version) = (word(&p["name"]), word(&p["version"]));
            let home = match source.strip_prefix("git+") {
                // With the very state that is in the program.
                Some(git) => git.split(['?', '#']).next().unwrap_or(git).to_owned() + " " + git.rsplit('#').next().unwrap_or(""),
                None if p["repository"].is_string() => word(&p["repository"]),
                None => format!("https://crates.io/crates/{name}"),
            };
            let manifest = PathBuf::from(word(&p["manifest_path"]));
            let package = Package {
                licence: word(&p["license"]),
                home,
                folder: manifest.parent().ok_or("a package without a folder")?.to_owned(),
                name: name.clone(),
                version: version.clone(),
            };
            all.insert((name, version), package);
        }
    }
    Ok(all)
}

fn is_licence(name: &str) -> bool {
    let name = name.to_lowercase();
    let is_text = !name.ends_with(".rs") && !name.ends_with(".html") && !name.ends_with(".py");
    let starts = ["license", "licence", "copying", "copyright", "notice", "unlicense", "authors"];
    is_text && (starts.iter().any(|s| name.starts_with(s)) || name.contains("license") || name.contains("-ofl"))
}

/// The licences and notices in a package, also those of what it brings along.
fn texts_of(p: &Package, more: &Path) -> Outcome<Vec<String>> {
    let mut files = Vec::new();
    let mut folders = vec![p.folder.clone()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder)? {
            let path = entry?.path();
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            // A folder may be called LICENSES.
            if path.is_dir() {
                folders.push(path);
            } else if is_licence(&name) || folder.file_name().is_some_and(|f| f == "LICENSES") {
                files.push(path);
            }
        }
    }
    // One of several packages in a repository: the texts are at its top.
    let top = p.folder.ancestors().skip(1).take(3).find(|f| f.join("Cargo.lock").is_file());
    if let Some(top) = top.filter(|_| files.is_empty()) {
        for entry in std::fs::read_dir(top)? {
            let path = entry?.path();
            if is_licence(&path.file_name().unwrap_or_default().to_string_lossy()) {
                files.push(path);
            }
        }
    }
    let own = more.join(format!("{}.txt", p.name));
    if own.is_file() {
        files.push(own);
    }
    if files.is_empty() {
        return Err(format!(
            "{} {} ({}) comes without its licence. Put the text from {} into {}",
            p.name,
            p.version,
            p.licence,
            p.home,
            more.join(format!("{}.txt", p.name)).display()
        )
        .into());
    }
    files.sort();
    let texts = files.iter().map(|f| read(f)).collect::<Outcome<Vec<_>>>()?;
    Ok(texts.into_iter().filter(|t| !t.is_empty()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// If this fails: `cargo run -p xtask -- notices`.
    #[test]
    fn nobody_is_left_out() {
        run(&crate::root(), true).unwrap();
    }

    /// Who ports something from KiCad has to name its authors in the first line.
    #[test]
    fn ported_files_name_the_authors_of_kicad() {
        let mut folders = vec![crate::root().join("crates")];
        let mut found = 0;
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with("xtask/src/notices.rs") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    let is_named = text.starts_with("// Made from KiCad's source and changed");
                    assert!(is_named || !text.to_lowercase().contains("port of `"), "{}", path.display());
                    found += is_named as usize;
                }
            }
        }
        assert!(found > 200);
    }
}
