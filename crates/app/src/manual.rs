//! The user guide of this repository, for a program around this one that shows it in its own window.

macro_rules! pages {
    ($($name:literal),*) => { &[$(($name, include_str!(concat!("../../../docs/guide/", $name)))),*] };
}

/// File name and text of each guide, in the order in which someone needs them. `install.md` is left out: it is about
/// the program for circuit boards alone.
pub const PAGES: &[(&str, &str)] = pages![
    "first-board.md", "schematics.md", "parts.md", "place-and-route.md", "routing-rules.md", "check.md", "run.md", "make.md",
    "import.md", "work-with-an-ai.md", "commands.md", "keys.md"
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
}
