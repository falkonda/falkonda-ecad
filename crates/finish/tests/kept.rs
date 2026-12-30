//! A circuit that was kept with its finished layout, used twice on a new board and once more on an old one.

#[path = "../../blocks/tests/ring/mod.rs"]
mod ring;

use ecad_blocks::{Layouts, Shelf};
use ecad_board::{BLANK, Board};
use ecad_compute::{Choice, Compute, Watch};
use ecad_finish::{Built, How, Wish, build_with};
use ecad_library::{Libraries, Places};
use ecad_schematic::{Design, Page};
use ecad_update::Options;
use std::fs;
use std::path::PathBuf;

struct Folder(PathBuf);

impl Folder {
    fn new() -> Folder {
        let folder = std::env::temp_dir().join(format!("ecad-finish-kept-{}", std::process::id()));
        fs::create_dir_all(folder.join("second")).unwrap();
        ring::project(&folder.join("first"));
        Folder(folder)
    }

    fn build(&self, design: &Design, board: Board, project: &str, layouts: &Layouts) -> Built {
        let mut libraries = Libraries::with(&Places {
            project: self.0.join(project),
            settings: self.0.join("none"),
            installed: self.0.join("none"),
            ..Places::default()
        });
        layouts.lend(&mut libraries);
        let update = Options::default();
        let wish = Wish { update: &update, anew: false, layers: None, how: How::default(), layouts, show: &|_| {} };
        build_with(design, board, &libraries, wish, &Compute::new(Choice::default()), &Watch::default()).unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// How the parts of a ring lie to each other: all distances between them, in micrometres.
fn shape(board: &Board, parts: &[usize]) -> Vec<i64> {
    let at = |r: usize| board.footprints.iter().find(|f| f.reference() == format!("R{r}")).unwrap().transform.translate;
    let pairs = parts.iter().enumerate().flat_map(|(i, &a)| parts[i + 1..].iter().map(move |&b| (a, b)));
    let far = |(a, b): (usize, usize)| f64::hypot((at(a).x - at(b).x).into(), (at(a).y - at(b).y).into());
    pairs.map(|p| (far(p) / 1e3).round() as i64).collect()
}

#[test]
fn a_kept_circuit_comes_with_its_layout() {
    let folder = Folder::new();
    let design = Design::load(&folder.0.join("first/p.kicad_sch")).unwrap();
    let first = folder.build(&design, Board::parse(BLANK).unwrap(), "first", &Layouts::default());
    assert_eq!(first.doubts, []);
    let shelf = Shelf::new(folder.0.join("Mine.kicad_blocks"));
    let kept = shelf.keep(&design, 1, "Ring", "", false, Some(&first.board)).unwrap();
    assert!(kept.layout.is_some());

    // Another project, without a library that has the footprint.
    let mut other = Design::new(&folder.0.join("second/q.kicad_sch"), Page::parse(ecad_schematic::BLANK).unwrap());
    let place = folder.0.join("second/q.kicad_pcb");
    shelf.put(&mut other, 0, &kept, None).unwrap();
    shelf.put(&mut other, 0, &kept, None).unwrap();
    let layouts = Layouts::of(&other, &place, Some(&shelf));
    let made = folder.build(&other, Board::parse(BLANK).unwrap(), "second", &layouts);
    assert_eq!(made.doubts, []);
    assert_eq!(made.board.footprints.len(), 8);
    let wanted = shape(&first.board, &[1, 2, 3, 4]);
    assert_eq!(shape(&made.board, &[1, 2, 3, 4]), wanted);
    assert_eq!(shape(&made.board, &[5, 6, 7, 8]), wanted);
    assert_eq!(made.board.tracks.len(), 2 * first.board.tracks.len());
    assert!(made.notes.iter().any(|n| n.ends_with("are laid out as it was kept with the block")), "{:?}", made.notes);

    // One more later. What is there stays, and the new one is like it.
    shelf.put(&mut other, 0, &kept, None).unwrap();
    let layouts = Layouts::of(&other, &place, Some(&shelf));
    let places = |b: &Board| b.footprints.iter().take(8).map(|f| f.transform).collect::<Vec<_>>();
    let before = places(&made.board);
    let more = folder.build(&other, made.board, "second", &layouts);
    assert_eq!(places(&more.board), before);
    assert_eq!(shape(&more.board, &[9, 10, 11, 12]), wanted);
}
