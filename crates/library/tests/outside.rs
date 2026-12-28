//! Packs that are not part of the program. The tests with a server need `--features net`.

use ecad_library::outside::Outside;
use ecad_library::pack::{About, Packer, built_in, compress};
use ecad_library::{Libraries, Places, Scope};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// A pack with many parts of the program under other names, so that it has several pieces.
fn bytes() -> &'static [u8] {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    BYTES.get_or_init(|| {
        let all = built_in();
        let about = About {
            name: "Test".into(),
            licence: "CC-BY-SA 4.0".into(),
            credits: "The KiCad library team".into(),
        };
        let mut packer = Packer::new(about);
        let mut count = 0;
        for library in all.footprints.iter().filter(|l| l.name.starts_with("Connector_")) {
            let texts = all.texts(library).unwrap();
            count += texts.iter().map(String::len).sum::<usize>();
            let texts = library.parts.iter().zip(texts).map(|(p, t)| Ok((p.name.clone(), t)));
            packer.add_footprint_texts(&format!("Far_{}", library.name), "", texts).unwrap();
            if count > 14_000_000 {
                break;
            }
        }
        packer.write(compress)
    })
}

/// A new empty folder.
fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("ecad-outside-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn libraries(own: &Path) -> Libraries {
    Libraries::with(&Places { own: own.to_owned(), built_in: true, ..Places::default() })
}

/// Every part of the pack is found and is the same as before.
fn check(own: &Path) {
    let all = libraries(own);
    assert_eq!(all.warnings, Vec::<String>::new());
    let far: Vec<_> = all.footprints.iter().filter(|l| l.scope == Scope::Outside).collect();
    assert!(far.len() > 3, "{}", far.len());
    for library in far {
        let name = &library.footprint_names().unwrap()[0];
        let got = all.footprint(&format!("{}:{name}", library.name)).unwrap();
        let was = libraries(Path::new(""));
        let was = was.footprint(&format!("{}:{name}", &library.name["Far_".len()..])).unwrap();
        assert!(got.doc.same_tokens(&was.doc), "{name}");
    }
}

#[test]
fn a_pack_in_a_file() {
    let own = folder("file");
    let file = own.join("test.pack");
    std::fs::write(&file, bytes()).unwrap();
    let packs = Outside::in_own(&own);
    let added = packs.add(file.to_str().unwrap()).unwrap();
    assert_eq!(added.pack.about.licence, "CC-BY-SA 4.0");
    let (size, here) = added.size();
    assert!(size == bytes().len() && here * 4 < size, "{here} of {size}");
    check(&own);
    // Without the file, what was loaded stays, and all that is loaded is enough.
    added.load_all().unwrap();
    assert_eq!(added.size().1, size);
    std::fs::remove_file(&file).unwrap();
    check(&own);
    packs.remove(file.to_str().unwrap()).unwrap();
    assert!(libraries(&own).footprints.iter().all(|l| l.scope != Scope::Outside));
    std::fs::remove_dir_all(own).unwrap();
}

#[test]
fn damage_is_seen() {
    let own = folder("damage");
    let file = own.join("test.pack");
    let path = file.to_str().unwrap();
    let packs = Outside::in_own(&own);
    let write = |bytes: &[u8]| std::fs::write(&file, bytes).unwrap();
    write(b"<html>not found</html>");
    assert!(packs.add(path).unwrap_err().to_string().contains("not a pack"));
    write(&bytes()[..5000]);
    assert!(packs.add(path).is_err());
    // A damaged index is not taken, and the pack from before stays.
    write(bytes());
    let added = packs.add(path).unwrap();
    let mut other = bytes().to_vec();
    let at = added.size().1 - 100;
    other[at] ^= 1;
    write(&other);
    assert!(packs.add(path).is_err());
    assert_eq!(packs.all().0.len(), 1);
    // Nor is a damaged piece.
    let mut other = bytes().to_vec();
    let last = other.len() - 100;
    other[last] ^= 1;
    write(&other);
    let e = added.load_all().unwrap_err();
    assert!(e.to_string().contains("not the same any more"), "{e}");
    std::fs::remove_dir_all(own).unwrap();
}

/// A collection with these parts of a library of the program.
fn grown(names: impl Fn(&str) -> bool) -> Vec<u8> {
    let all = built_in();
    let library = all.footprints.iter().find(|l| l.name == "Package_SO").unwrap();
    let texts = library.parts.iter().zip(all.texts(library).unwrap());
    let texts = texts.filter(|(p, _)| names(&p.name)).map(|(p, t)| Ok((p.name.clone(), t)));
    let mut packer = Packer::growing(About::default());
    packer.add_footprint_texts("Far", "", texts).unwrap();
    packer.write(compress)
}

/// New parts come along, and what was taken before is still there without the source.
#[test]
fn a_collection_grows() {
    let own = folder("grows");
    let far = own.join("far");
    std::fs::create_dir_all(&far).unwrap();
    let newest = far.join("newest.txt");
    let address = newest.to_str().unwrap();
    let put = |name: &str, bytes: &[u8]| {
        std::fs::write(far.join(name), bytes).unwrap();
        std::fs::write(&newest, format!("{name}\n")).unwrap();
    };
    let (packs, now, day) = (Outside::in_own(&own), Default::default(), std::time::Duration::from_secs(86400));
    assert!(packs.follow(address, now).is_err() && packs.collection(address).is_none());
    let late = "SOIC-8_3.9x4.9mm_P1.27mm";
    put("a.pack", &grown(|n| n != late));
    assert!(packs.follow(address, now).unwrap());
    assert!(!packs.follow(address, now).unwrap());
    let find = |name: &str| libraries(&own).footprint(&format!("Far:{name}"));
    let taken = ["SOIC-14_3.9x8.7mm_P1.27mm", "SOIC-16_3.9x9.9mm_P1.27mm", "TSSOP-8_4.4x3mm_P0.65mm"];
    taken.iter().for_each(|n| drop(find(n).unwrap()));
    assert!(find(late).is_err());

    let more = grown(|_| true);
    put("b.pack", &more);
    assert!(!packs.follow(address, day).unwrap(), "it was asked today");
    assert!(packs.follow(address, now).unwrap());
    assert_eq!(packs.all().0.len(), 1, "the old one is gone");
    let (size, here) = packs.collection(address).unwrap().size();
    assert!(here * 2 < size, "{here} of {size}");
    std::fs::remove_dir_all(&far).unwrap();
    taken.iter().for_each(|n| drop(find(n).unwrap()));
    // Neither a wrong answer nor none harms what is there.
    std::fs::create_dir_all(&far).unwrap();
    for wrong in ["", "../x.pack", "<html>", "c.pack"] {
        std::fs::write(&newest, wrong).unwrap();
        assert!(packs.follow(address, now).is_err(), "{wrong}");
    }
    taken.iter().for_each(|n| drop(find(n).unwrap()));
    packs.unfollow(address).unwrap();
    assert!(packs.all().0.is_empty() && find(taken[0]).is_err());
    std::fs::remove_dir_all(own).unwrap();
}

#[cfg(feature = "net")]
mod web {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    /// A server for the pack that counts what it sends. It may not know parts of files.
    fn server(knows_parts: bool) -> (String, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/test.pack", listener.local_addr().unwrap());
        let sent = Arc::new(AtomicUsize::new(0));
        let count = sent.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let mut range = (0, bytes().len() - 1);
                let mut head = lines.by_ref().map_while(Result::ok);
                let mut is_part = false;
                for line in head.by_ref().take_while(|l| !l.is_empty()) {
                    let line = line.to_lowercase();
                    if let Some(r) = line.strip_prefix("range: bytes=").filter(|_| knows_parts) {
                        let (a, b) = r.split_once('-').unwrap();
                        range.0 = a.parse().unwrap();
                        range.1 = b.parse::<usize>().unwrap().min(range.1);
                        is_part = true;
                    }
                }
                let body = &bytes()[range.0..=range.1];
                count.fetch_add(body.len(), Relaxed);
                let status = if is_part { "206 Partial Content" } else { "200 OK" };
                let length = body.len();
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
                );
                let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(body));
            }
        });
        (address, sent)
    }

    #[test]
    fn only_what_is_taken_is_loaded() {
        let own = folder("web");
        let (address, sent) = server(true);
        Outside::in_own(&own).add(&address).unwrap();
        let first = sent.load(Relaxed);
        assert!(first * 4 < bytes().len(), "{first} of {}", bytes().len());
        let all = libraries(&own);
        let far = all.footprints.iter().find(|l| l.scope == Scope::Outside).unwrap();
        // To search costs nothing.
        assert!(!far.footprint_infos().unwrap().is_empty());
        assert_eq!(sent.load(Relaxed), first);
        let id = format!("{}:{}", far.name, far.footprint_names().unwrap()[0]);
        all.footprint(&id).unwrap();
        let second = sent.load(Relaxed);
        assert!(second > first && second < bytes().len(), "{second}");
        // The second time it is here.
        libraries(&own).footprint(&id).unwrap();
        assert_eq!(sent.load(Relaxed), second);
        check(&own);
        std::fs::remove_dir_all(own).unwrap();
    }

    #[test]
    fn a_server_that_sends_only_whole_files() {
        let own = folder("whole");
        let (address, _) = server(false);
        Outside::in_own(&own).add(&address).unwrap();
        check(&own);
        std::fs::remove_dir_all(own).unwrap();
    }
}
