use ecad_earlier::Store;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

/// A folder with a design, and a store beside it.
fn place(name: &str) -> (PathBuf, Store) {
    let folder = std::env::temp_dir().join(format!("ecad-earlier-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    let store = Store::at(folder.join("kept"));
    (folder.join("a b.kicad_pcb"), store)
}

#[test]
fn what_is_saved_over_can_be_read_again() {
    let (board, store) = place("read");
    assert!(!store.keep(&board, std::slice::from_ref(&board), &[]).unwrap(), "there is no file yet");
    fs::write(&board, "finished").unwrap();
    let then = ["Move R1".to_owned(), "Place parts".to_owned(), "Move R1".to_owned()];
    assert!(store.keep(&board, std::slice::from_ref(&board), &then).unwrap());
    fs::write(&board, "new layout").unwrap();
    let all = store.versions(&board);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].read().unwrap()[0].1, "finished");
    assert_eq!(all[0].then(), "Before: Move R1, Place parts");
    assert_eq!(all[0].age(), "Less than a minute ago");
}

#[test]
fn the_same_thing_is_kept_once() {
    let (board, store) = place("once");
    fs::write(&board, "finished").unwrap();
    let files = [board.clone()];
    assert!(store.keep(&board, &files, &[]).unwrap());
    assert!(!store.keep(&board, &files, &[]).unwrap());
    fs::write(&board, "other").unwrap();
    assert!(store.keep(&board, &files, &[]).unwrap());
    let texts: Vec<_> =
        store.versions(&board).iter().map(|v| v.read().unwrap()[0].1.clone()).collect();
    assert_eq!(texts, ["other", "finished"]);
}

#[test]
fn designs_with_the_same_name_in_two_folders_are_apart() {
    let (board, store) = place("apart");
    let copy = board.with_file_name("copy");
    fs::create_dir_all(&copy).unwrap();
    let copy = copy.join(board.file_name().unwrap());
    fs::write(&board, "one").unwrap();
    store.keep(&board, std::slice::from_ref(&board), &[]).unwrap();
    assert!(store.versions(&copy).is_empty());
}

#[test]
fn old_ones_get_fewer_but_never_all_go() {
    let (board, store) = place("fewer");
    // One each ten minutes for three days, the oldest first.
    for i in (0..432u64).rev() {
        let when = SystemTime::now() - Duration::from_secs(i * 600);
        let text = format!("state {i}").into_bytes();
        store.keep_as(&board, &[(board.clone(), text)], when, &[]).unwrap();
    }
    let all = store.versions(&board);
    assert!((30..=40).contains(&all.len()), "{}", all.len());
    assert!(all.windows(2).all(|w| w[0].when >= w[1].when));
    let oldest = all.last().unwrap().when.elapsed().unwrap();
    assert!(oldest > Duration::from_secs(2 * 86400), "{oldest:?}");
    // What nobody needs any more is not left lying about.
    let folder = fs::read_dir(board.with_file_name("kept")).unwrap().next().unwrap().unwrap().path();
    let packed = fs::read_dir(folder).unwrap().flatten();
    let packed = packed.filter(|f| f.path().extension().is_some_and(|e| e == "gz")).count();
    assert_eq!(packed, all.len());
}

#[test]
fn a_broken_version_is_left_out() {
    let (board, store) = place("broken");
    fs::write(&board, "finished").unwrap();
    store.keep(&board, std::slice::from_ref(&board), &[]).unwrap();
    fs::write(&board, "other").unwrap();
    store.keep(&board, std::slice::from_ref(&board), &[]).unwrap();
    let folder = fs::read_dir(board.with_file_name("kept")).unwrap().next().unwrap().unwrap().path();
    fs::write(folder.join("00000002.version"), "saved 12\nfile").unwrap();
    assert_eq!(store.versions(&board).len(), 1);
}
