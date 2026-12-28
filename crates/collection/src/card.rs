//! A part as words, to compare it with its data sheet.

use crate::{Collection, field};
use ecad_schematic::{natural_order, read_lib_symbol, stacked_numbers};
use ecad_sexpr::Doc;
use std::fmt::Write;

/// Without what would break a table or turn into a link or a call.
fn cell(text: &str) -> String {
    let text = text.replace(['|', '`', '\n', '\r'], " ");
    if text.trim().is_empty() { String::new() } else { format!("`{}`", text.trim()) }
}

/// An address as a link, if it is nothing but that.
fn link(address: &str) -> String {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "/:._-+%?=&#~,".contains(c);
    match address.starts_with("http") && address.chars().all(is_plain) {
        true => format!("<{address}>"),
        false => cell(address),
    }
}

impl Collection {
    /// The pins and sizes of a part in Markdown. The file is given from the folder of the collection.
    /// `None` for other files than symbols.
    pub fn card(&self, file: &str) -> Option<String> {
        let path = self.folder.join(file);
        if path.extension()? != "kicad_sym" {
            return None;
        }
        let doc = Doc::parse(std::fs::read_to_string(path).ok()?).ok()?;
        let node = doc.find(doc.root(), "symbol")?;
        let (symbol, _) = read_lib_symbol(&doc)?;
        let says = |name: &str| field(&doc, node, name).unwrap_or_default();
        let mut out = format!("### {}\n\n{}\n\n", cell(&symbol.name), cell(&says("Description")));
        let _ = writeln!(out, "Maker {}, footprint {}", cell(&says("Manufacturer")), cell(&says("Footprint")));
        let _ = writeln!(out, "\nData sheet: {}\n\n| Pin | Name | Kind |\n| --- | --- | --- |", link(&says("Datasheet")));
        let mut pins: Vec<(String, &str, String)> = Vec::new();
        for pin in symbol.pins.iter().filter(|p| p.body < 2) {
            let kind = format!("{:?}", pin.kind);
            pins.extend(stacked_numbers(&pin.number).into_iter().map(|n| (n, &*pin.name, kind.clone())));
        }
        pins.sort_by(|a, b| natural_order(&a.0, &b.0));
        for (number, name, kind) in pins {
            let _ = writeln!(out, "| {} | {} | {} |", cell(&number), cell(name), words(&kind));
        }
        Some(out)
    }
}

/// `power in` for `PowerIn`.
fn words(kind: &str) -> String {
    let mut out = String::new();
    for c in kind.chars() {
        if c.is_uppercase() && !out.is_empty() {
            out.push(' ');
        }
        out.extend(c.to_lowercase());
    }
    out
}
