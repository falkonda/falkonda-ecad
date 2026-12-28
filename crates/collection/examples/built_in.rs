//! Checks the libraries of the program as if they were a collection, to see what the rules get wrong.
//!
//! `built_in FOLDER LIBRARY...` writes them to an empty folder first. With `own` instead of names it
//! takes those made from data sheets.

use ecad_collection::Collection;
use ecad_library::pack::{PackedLibrary, built_in, of_kicad};
use ecad_library::{Libraries, Places};
use std::collections::BTreeMap;
use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [folder, names @ ..] = &args[..] else { return Err("built_in FOLDER LIBRARY...".into()) };
    let (all, folder) = (built_in(), Path::new(folder));
    let is_wanted = |l: &PackedLibrary| match names {
        [own] if own == "own" => {
            !of_kicad().symbols.iter().chain(&of_kicad().footprints).any(|k| k.name == l.name)
        }
        names => names.contains(&l.name),
    };
    for (list, ending, file) in
        [(&all.symbols, "kicad_symdir", "kicad_sym"), (&all.footprints, "pretty", "kicad_mod")]
    {
        for library in list.iter().filter(|l| is_wanted(l)) {
            let to = folder.join(format!("{}.{ending}", library.name));
            std::fs::create_dir_all(&to)?;
            for (part, text) in library.parts.iter().zip(all.texts(library)?) {
                std::fs::write(to.join(format!("{}.{file}", part.name.replace('/', "_"))), text)?;
            }
        }
    }
    let mut known = Libraries::with(&Places { built_in: true, ..Places::default() });
    known.symbols.clear();
    let found = Collection::at(folder)?.check(&known)?;
    let mut kinds: BTreeMap<(bool, String), Vec<String>> = BTreeMap::new();
    for f in found {
        let kind: String = f.text.split_whitespace().take(4).collect::<Vec<_>>().join(" ");
        kinds.entry((!f.is_bad, kind)).or_default().push(format!("{}: {}", f.file, f.text));
    }
    for ((is_good, kind), all) in kinds {
        println!("{} {:5} {kind}\n        {}", if is_good { "look" } else { "BAD " }, all.len(), all[0]);
        all.iter().skip(1).take(2).for_each(|a| println!("        {a}"));
    }
    Ok(())
}
