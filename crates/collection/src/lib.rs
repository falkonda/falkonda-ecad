//! A folder with parts that many people add to, such as github.com/falkonda/parts.
//!
//! Each maker has a library of its own, in the form of any KiCad library, with a file for each part:
//! `Maker.kicad_symdir`, `Maker.pretty` and `Maker.3dshapes`. So a change can be read and reviewed,
//! and KiCad opens the same folder.
//!
//! What a program can see is checked here. Whether a pin has the right name only the data sheet
//! tells, so [`Collection::card`] shows the pins as a table to compare with it.

mod card;
mod check;
pub mod command;
pub mod request;

pub use check::Finding;

use ecad_library::pack::About;
use ecad_parts::{Added, FOLDER_VARIABLE, Found, Same, Store};
use ecad_sexpr::{Doc, NodeId, Style};
use sha2::{Digest, Sha256};
use std::io;
use std::path::{Path, PathBuf};

/// The part of the name before `.kicad_symdir`, `.pretty` or `.3dshapes`.
const ENDINGS: [&str; 3] = ["kicad_symdir", "pretty", "3dshapes"];

/// The file that names the newest pack, see `ecad_library::outside::Outside::follow`.
pub const NEWEST: &str = "newest.txt";

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Collection {
    folder: PathBuf,
}

impl Collection {
    pub fn at(folder: &Path) -> io::Result<Collection> {
        Ok(Collection { folder: std::path::absolute(folder)? })
    }

    /// The library of a maker, as a name that every system and every address takes.
    pub fn library_of(maker: &str) -> Option<String> {
        let mut out = String::new();
        for c in maker.trim().chars() {
            match c {
                c if c.is_ascii_alphanumeric() || c == '-' => out.push(c),
                ' ' | '_' | '.' | ',' | '/' | '&' if !out.ends_with('_') => out.push('_'),
                _ => {}
            }
        }
        let name = out.trim_matches(['_', '-']).to_owned();
        (!name.is_empty() && name.len() <= 60).then_some(name)
    }

    /// Adds parts to the library of a maker, in place of those with the same name.
    pub fn take(&self, found: &Found, maker: &str) -> io::Result<Vec<Added>> {
        let Some(library) = Collection::library_of(maker) else {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "the name of the maker is missing"));
        };
        // Two spellings of a maker must not become two libraries.
        let there = self.libraries()?.into_iter().find(|l| l.eq_ignore_ascii_case(&library));
        let library = there.unwrap_or(library);
        let store = Store::at(&self.folder).library(&library);
        let added = store.add(found, Same::Replace)?;
        for part in &added {
            if let Some(name) = own(&part.footprint, &library) {
                let path = self.folder.join(format!("{library}.pretty/{name}.kicad_mod"));
                change(&path, |doc| self.without_folder(doc))?;
            }
            if let Some(symbol) = own(&part.symbol, &library) {
                let path = store.symbol_file(symbol);
                change(&path, |doc| name_maker(doc, maker.trim()))?;
            }
        }
        Ok(added)
    }

    /// The libraries, by name.
    pub fn libraries(&self) -> io::Result<Vec<String>> {
        let mut out = Vec::new();
        for entry in self.folder.read_dir()? {
            let path = entry?.path();
            let is_one = path.extension().is_some_and(|e| ENDINGS.iter().any(|x| e == *x));
            if let Some(name) = path.file_stem().and_then(|s| s.to_str()).filter(|_| is_one && path.is_dir()) {
                out.push(name.to_owned());
            }
        }
        out.sort();
        out.dedup();
        Ok(out)
    }

    /// Writes the pack that Falkonda reads into a folder. Its name comes from what is in it, so an
    /// older one beside it stays as it is for those who still read it. Gives the name and what the
    /// pack doesn't have.
    pub fn pack(&self, to: &Path) -> Result<(String, Vec<String>), Box<dyn std::error::Error>> {
        let text = |name: &str| std::fs::read_to_string(self.folder.join(name)).unwrap_or_default();
        let about = text("about.txt");
        let says = |key: &str| {
            let mut lines = about.lines().filter_map(|l| l.split_once(':'));
            let line = lines.find(|(k, _)| k.trim().eq_ignore_ascii_case(key));
            line.map(|(_, v)| v.trim().to_owned()).ok_or(format!("about.txt does not say {key}"))
        };
        let about = About { name: says("name")?, licence: says("licence")?, credits: says("credits")? };
        let shared = Store::at(&self.folder).share(&[], about)?;
        let sum = Sha256::digest(&shared.bytes);
        let sum: String = sum[..6].iter().map(|b| format!("{b:02x}")).collect();
        let name = format!("falkonda-parts-{sum}.pack");
        std::fs::create_dir_all(to)?;
        std::fs::write(to.join(&name), &shared.bytes)?;
        std::fs::write(to.join(NEWEST), format!("{name}\n"))?;
        Ok((name, shared.notes))
    }

    /// 3D files are named from where the collection is, not from where it was on this computer.
    fn without_folder(&self, doc: &mut Doc) {
        let own = self.folder.to_string_lossy().replace('\\', "/");
        let models: Vec<NodeId> = doc.find_all(doc.root(), "model").collect();
        for name in models.into_iter().filter_map(|m| doc.arg(m, 0)).collect::<Vec<_>>() {
            let path = doc.text(name).replace('\\', "/");
            if let Some(rest) = path.strip_prefix(&own) {
                doc.set_str(name, &format!("{FOLDER_VARIABLE}{rest}"));
            }
        }
    }
}

/// The name without its library, if it is from this one.
fn own<'a>(id: &'a Option<String>, library: &str) -> Option<&'a str> {
    id.as_ref()?.strip_prefix(library)?.strip_prefix(':')
}

fn change(path: &Path, what: impl FnOnce(&mut Doc)) -> io::Result<()> {
    let text = std::fs::read_to_string(path)?;
    let mut doc = Doc::parse(text.clone()).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    what(&mut doc);
    let new = doc.write(Style::Normal);
    if new == text { Ok(()) } else { std::fs::write(path, new) }
}

/// The value of a field of the first symbol in a library.
fn field(doc: &Doc, symbol: NodeId, name: &str) -> Option<String> {
    let is_it = |p: &NodeId| doc.arg(*p, 0).is_some_and(|a| doc.text(a) == name);
    let field = doc.find_all(symbol, "property").find(is_it)?;
    Some(doc.text(doc.arg(field, 1)?).trim().to_owned())
}

fn name_maker(doc: &mut Doc, maker: &str) {
    let known = doc.find(doc.root(), "symbol").and_then(|s| field(doc, s, "Manufacturer"));
    if known.is_none_or(|m| m.is_empty()) {
        ecad_parts::set_field(doc, "Manufacturer", maker);
    }
}
