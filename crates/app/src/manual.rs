//! The user guide of this repository, for a program around this one that shows it in its own window.

macro_rules! pages {
    ($($name:literal),*) => { &[$(($name, include_str!(concat!("../../../docs/guide/", $name)))),*] };
}

/// File name and text of each guide, in the order in which someone needs them. `install.md` is left out: it is about
/// the program for circuit boards alone.
pub const PAGES: &[(&str, &str)] = pages![
    "first-board.md", "schematics.md", "parts.md", "place-and-route.md", "routing-rules.md", "check.md", "run.md", "make.md",
    "import.md", "commands.md", "keys.md"
];

#[cfg(test)]
mod tests {
    use super::*;

    /// A new guide is either shown or named here.
    #[test]
    fn every_guide_is_there() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/guide");
        let mut files: Vec<String> = std::fs::read_dir(folder)
            .unwrap()
            .map(|f| f.unwrap().file_name().into_string().unwrap())
            .filter(|n| n.ends_with(".md") && n != "install.md")
            .collect();
        let mut shown: Vec<String> = PAGES.iter().map(|p| p.0.to_string()).collect();
        files.sort();
        shown.sort();
        assert_eq!(files, shown);
        assert!(PAGES.iter().all(|p| p.1.starts_with("# ")));
    }

    /// The parts of a text between two marks, without the blocks of code.
    fn marked<'a>(text: &'a str, mark: &str) -> Vec<&'a str> {
        let prose = text.split("```").step_by(2);
        prose.flat_map(|p| p.split(mark).skip(1).step_by(2)).collect()
    }

    fn sources() -> String {
        fn read(folder: &std::path::Path, all: &mut String) {
            for f in std::fs::read_dir(folder).unwrap().map(|f| f.unwrap().path()) {
                match f.extension() {
                    _ if f.is_dir() => read(&f, all),
                    Some(e) if e == "rs" && !f.ends_with("manual.rs") => *all += &std::fs::read_to_string(&f).unwrap(),
                    _ => {}
                }
            }
        }
        let mut all = String::new();
        read(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut all);
        // The steps of the courses, and what is said of each file for the factory.
        read(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../guide/src"), &mut all);
        read(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../finish/src"), &mut all);
        all
    }

    /// Whoever renames something in the window sees here which guide speaks of it.
    #[test]
    fn what_the_guides_name_is_in_the_window() {
        // Said by the program around this one, or no name of a button.
        let others = ["New circuit board", "Schematic, Place, Route, Check, Simulate, Make", "Open the file of any sheet"];
        let window = sources();
        let mut lost = Vec::new();
        for (file, text) in PAGES {
            // A name may go on in the next line.
            let text = &text.replace('\n', " ");
            let bold = marked(text, "**").into_iter().filter(|b| !b.ends_with(['.', ':', '?', ',']));
            let bold = bold.filter(|b| !others.contains(b) && !window.contains(*b));
            // *Place → Shape and size of the board*: the list of a job, and what is chosen there.
            let menus = marked(text, "*").into_iter().filter_map(|m| m.split_once(" → "));
            let menus = menus.map(|m| m.1).filter(|m| !window.contains(&format!("\"{m}")));
            lost.extend(bold.chain(menus).map(|b| format!("{file}: {b}")));
        }
        assert_eq!(lost, [""; 0]);
    }

    /// Each key in the guides does something.
    #[test]
    fn the_keys_of_the_guides_are_those_of_the_window() {
        let known: Vec<&str> = crate::app::Command::ALL.iter().map(|c| c.keys()).collect();
        // What is no command, or has a second key.
        let others = ["Esc", "Enter", "Tab"];
        let is_key = |k: &str| {
            let last = k.rsplit(' ').next().unwrap_or(k);
            let first = k.split(' ').next().unwrap_or(k);
            let is_one = last.chars().count() == 1 || k.starts_with("Page ") || ["Home", "Esc", "Tab", "Enter"].contains(&last);
            let is_f = last.strip_prefix('F').is_some_and(|n| n.parse::<u8>().is_ok());
            (is_one || is_f) && (first == last || ["Ctrl", "Shift", "Alt", "Page"].contains(&first))
        };
        let mut lost = Vec::new();
        for (file, text) in PAGES {
            let keys = marked(text, "`").into_iter().filter(|k| is_key(k) && !others.contains(k));
            lost.extend(keys.filter(|k| !known.contains(k)).map(|k| format!("{file}: {k}")));
        }
        assert_eq!(lost, [""; 0]);
    }
}
