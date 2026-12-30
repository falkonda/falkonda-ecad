//! All that has to be ordered for a product, in one folder: the files for the factory of each board, one list of
//! the parts of all boards, and the tables of the cables.

use crate::cables::{cables, orders_csv, row, wires_csv};
use crate::file::Product;
use crate::member::Member;
use crate::whole::Whole;
use ecad_board::Board;
use ecad_shops::Need;
use rayon::prelude::*;
use std::path::Path;
use std::sync::Arc;

/// What was written.
#[derive(Clone, Debug, Default)]
pub struct Folder {
    pub files: usize,
    /// What is not finished yet, by board.
    pub doubts: Vec<String>,
}

/// A board with how many of it are in the product, and by which names.
struct Kind<'a> {
    names: Vec<&'a str>,
    board: Board,
}

/// Writes everything into a folder, for a product that lies at `file`.
pub fn make(product: &Product, members: &[Option<Arc<Member>>], file: &Path, folder: &Path) -> Result<Folder, String> {
    let mut groups: Vec<(&str, Vec<&crate::Used>)> = Vec::new();
    for b in &product.boards {
        match groups.iter_mut().find(|g| g.0 == b.project) {
            Some(g) => g.1.push(b),
            None => groups.push((&b.project, vec![b])),
        }
    }
    let mut out = Folder::default();
    let write = |name: &str, bytes: &[u8]| -> Result<(), String> {
        let path = folder.join(name);
        let parent = path.parent().unwrap_or(folder);
        std::fs::create_dir_all(parent).and_then(|()| std::fs::write(&path, bytes)).map_err(|e| format!("{}: {e}", path.display()))
    };
    let kinds: Vec<Result<(Kind, usize, Vec<String>), String>> = groups
        .into_par_iter()
        .map(|(_, used)| {
            let path = Product::project_of(file, used[0]).with_extension("kicad_pcb");
            let name = used[0].name.clone();
            if !path.is_file() {
                return Err(format!("{name} has no board yet"));
            }
            let mut board = Board::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            ecad_connect::settle_nets(&mut board);
            let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let files = ecad_finish::files(&board, &stem);
            for f in &files {
                write(&format!("{}/{}", in_a_path(&name), f.name), &f.bytes)?;
            }
            let doubts = ecad_finish::doubts(&board, false).into_iter().map(|d| format!("{name}: {}", d.text)).collect();
            Ok((Kind { names: used.iter().map(|u| &*u.name).collect(), board }, files.len(), doubts))
        })
        .collect();
    let mut all = Vec::new();
    for k in kinds {
        match k {
            Ok((kind, files, doubts)) => {
                all.push(kind);
                out.files += files;
                out.doubts.extend(doubts);
            }
            // The others can be made all the same.
            Err(why) => out.doubts.push(why),
        }
    }
    let whole = Whole::new(product, members.to_vec());
    let made = cables(&whole);
    write("parts.csv", parts(&all).as_bytes())?;
    out.files += 1;
    if !made.is_empty() {
        write("cables.csv", wires_csv(&whole, &made).as_bytes())?;
        write("cable-parts.csv", orders_csv(&made).as_bytes())?;
        out.files += 2;
    }
    Ok(out)
}

/// A name that can be one of a folder everywhere.
fn in_a_path(name: &str) -> String {
    let name: String = name.chars().map(|c| if c.is_control() || r#"/\:*?"<>|"#.contains(c) { '_' } else { c }).collect();
    name.trim_matches(['.', ' ']).to_owned()
}

/// One list for the parts of all boards, those that are the same in one line, with how many each board has.
fn parts(all: &[Kind]) -> String {
    let mut lines: Vec<(Need, Vec<u64>)> = Vec::new();
    for (i, kind) in all.iter().enumerate() {
        for need in ecad_shops::needs_of_board(&kind.board) {
            let at = lines.iter().position(|(n, _)| n.key() == need.key()).unwrap_or_else(|| {
                lines.push((need.clone(), vec![0; all.len()]));
                lines.len() - 1
            });
            lines[at].1[i] += need.each() * kind.names.len() as u64;
        }
    }
    let mut head: Vec<String> = ["Value", "Package", "Maker", "Order number", "All"].map(str::to_owned).to_vec();
    head.extend(all.iter().map(|k| k.names.join(" + ")));
    let mut out = row(&head);
    for (need, counts) in lines {
        let mut cells = vec![need.value.clone(), need.package.clone(), need.maker.clone(), need.number.clone().unwrap_or_default(), counts.iter().sum::<u64>().to_string()];
        cells.extend(counts.iter().map(u64::to_string));
        out += &row(&cells);
    }
    out
}
