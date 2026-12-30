//! The small drawings of `mini.rs`, kept on the disk. Reading a large board takes seconds, its
//! drawing takes a moment. A drawing counts as long as its board and schematic are the same files.

use crate::mini::{Mini, Seen, Stroke, What};
use ecad_board::Layer;
use ecad_scene::{Ink, Surface};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

/// Goes up when boards are drawn differently, so that they are drawn again.
const FIRST: &[u8; 8] = b"mini 1\0\0";
/// Each takes about 100 kB. The oldest go when there are more.
const MOST: usize = 64;
/// A stroke is five numbers and what it is.
const STROKE: usize = 21;

/// What a stroke can be, by its number in the file. New ones go to the end.
const KINDS: [What; 13] = [
    What::Body,
    What::Behind,
    What::Metal,
    What::Hole,
    What::On(Surface::Layer(Layer::F_CU)),
    What::On(Surface::Layer(Layer::F_SILK)),
    What::On(Surface::Layer(Layer::EDGE)),
    What::On(Surface::Ink(Ink::Note, None)),
    What::On(Surface::Ink(Ink::Sheet, None)),
    What::On(Surface::Ink(Ink::Bus, None)),
    What::On(Surface::Ink(Ink::Wire, None)),
    What::On(Surface::Ink(Ink::Body, None)),
    What::On(Surface::Ink(Ink::Pin, None)),
];

/// When the board and its schematic were changed, and how large they are.
type Stamp = [u8; 32];

fn stamp(path: &Path) -> Stamp {
    let mut to = [0; 32];
    for (end, to) in ["kicad_pcb", "kicad_sch"].into_iter().zip(to.chunks_exact_mut(16)) {
        let Ok(file) = std::fs::metadata(path.with_extension(end)) else { continue };
        let time = file.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok());
        to[..8].copy_from_slice(&(time.map_or(0, |t| t.as_nanos()) as u64).to_le_bytes());
        to[8..].copy_from_slice(&file.len().to_le_bytes());
    }
    to
}

/// Where the drawings of this computer lie.
fn folder() -> Option<PathBuf> {
    Some(crate::space::caches()?.join("minis"))
}

/// The drawing of a file, from the disk if it is there.
pub(crate) fn of(path: &Path) -> Seen {
    match folder() {
        Some(folder) => of_in(&folder, path),
        None => Mini::of(path),
    }
}

fn of_in(folder: &Path, path: &Path) -> Seen {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    let name = path
        .with_extension("")
        .to_string_lossy()
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325, |h: u64, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
    let file = folder.join(format!("{name:016x}"));
    // Before the board is read: if it changes meanwhile, it is drawn once more the next time.
    let stamp = stamp(&path);
    if let Some(mini) = std::fs::read(&file).ok().and_then(|bytes| read(&bytes, &stamp)) {
        return Seen::Drawn(Arc::new(mini));
    }
    let seen = Mini::of(&path);
    if let Seen::Drawn(mini) = &seen {
        // Without it, it only takes longer the next time.
        let _ = keep(folder, &file, &write(mini, &stamp));
    }
    seen
}

fn keep(folder: &Path, file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    // Two windows may write at once.
    let beside = file.with_extension(std::process::id().to_string());
    std::fs::write(&beside, bytes)?;
    std::fs::rename(&beside, file)?;
    let mut all: Vec<_> = std::fs::read_dir(folder)?
        .flatten()
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    all.sort();
    for (_, old) in all.iter().rev().skip(MOST) {
        let _ = std::fs::remove_file(old);
    }
    Ok(())
}

fn write(mini: &Mini, stamp: &Stamp) -> Vec<u8> {
    let mut to = [&FIRST[..], stamp].concat();
    to.extend(mini.size.iter().flat_map(|v| v.to_le_bytes()));
    let [x, y] = mini.middle;
    to.extend([x, y, mini.long].iter().flat_map(|v| v.to_le_bytes()));
    for s in &mini.strokes {
        let kind = KINDS.iter().position(|k| *k == s.what).unwrap_or(0) as u8;
        let numbers = [s.center[0], s.center[1], s.along[0], s.along[1], s.across];
        to.extend(numbers.iter().flat_map(|v| v.to_le_bytes()));
        to.push(kind);
    }
    to
}

/// `None` if it is of another state of the board, or damaged.
fn read(bytes: &[u8], stamp: &Stamp) -> Option<Mini> {
    let rest = bytes.strip_prefix(FIRST)?.strip_prefix(stamp)?;
    let number = |b: &[u8]| f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let (size, rest) = rest.split_at_checked(8)?;
    let (place, rest) = rest.split_at_checked(24)?;
    let place = |i: usize| Some(f64::from_le_bytes(place[8 * i..][..8].try_into().ok()?));
    if rest.len() % STROKE != 0 {
        return None;
    }
    let strokes = rest.chunks_exact(STROKE).map(|b| {
        let v = |i: usize| Some(number(&b[4 * i..])).filter(|v| v.is_finite());
        Some(Stroke {
            center: [v(0)?, v(1)?],
            along: [v(2)?, v(3)?],
            across: v(4)?,
            what: *KINDS.get(usize::from(b[20]))?,
        })
    });
    let strokes = strokes.collect::<Option<_>>()?;
    let size = [number(size), number(&size[4..])];
    Some(Mini { size, middle: [place(0)?, place(1)?], long: place(2)?, strokes })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drawing_is_kept_until_the_board_changes() {
        let folder = std::env::temp_dir().join(format!("ecad-minis-{}", std::process::id()));
        let kept = folder.join("minis");
        std::fs::create_dir_all(&folder).unwrap();
        let board = folder.join("lamp.kicad_pcb");
        let text = include_str!("../courses/light.kicad_pcb");
        std::fs::write(&board, text).unwrap();
        let bytes = |seen: Seen| match seen {
            Seen::Drawn(mini) => write(&mini, &[0; 32]),
            _ => Vec::new(),
        };
        let new = bytes(of_in(&kept, &board));
        assert!(new.len() > 1000);
        let file = std::fs::read_dir(&kept).unwrap().next().unwrap().unwrap().path();
        // The next time it comes from the disk: a mark that was put into the file shows.
        let mut marked = std::fs::read(&file).unwrap();
        marked[40..44].copy_from_slice(&0.123_f32.to_le_bytes());
        std::fs::write(&file, &marked).unwrap();
        let again = bytes(of_in(&kept, &board));
        assert_eq!(again[40..44], 0.123_f32.to_le_bytes());
        assert_eq!(again[44..], new[44..]);
        // A damaged one is made again, and so is one of a board that was changed.
        std::fs::write(&file, &marked[..marked.len() - 3]).unwrap();
        assert_eq!(bytes(of_in(&kept, &board)), new);
        std::fs::write(&file, &marked).unwrap();
        std::fs::write(&board, format!("{text}\n")).unwrap();
        assert_eq!(bytes(of_in(&kept, &board)), new);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn every_kind_of_stroke_has_a_number() {
        let made = [
            include_str!("../courses/light.kicad_pcb"),
            include_str!("../courses/blinker.kicad_pcb"),
        ];
        for text in made {
            let mini = Mini::of_board(&ecad_board::Board::parse(text.to_owned()).unwrap()).unwrap();
            assert!(mini.strokes.iter().all(|s| KINDS.contains(&s.what)));
        }
    }
}
