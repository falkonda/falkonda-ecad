//! Whole renewals, with a server of our own and small programs that install themselves.
#![cfg(unix)]

use ecad_renew::{Memory, Place, Renewal, Source, Step, Version, Way, renew};
use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
use base64::{Engine, prelude::BASE64_STANDARD};
use sha2::{Digest, Sha256, Sha512};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Pages = Arc<Mutex<HashMap<String, (u16, Vec<u8>)>>>;

/// Answers with these pages. Notes the first line and the key of each question.
struct Server {
    address: &'static str,
    pages: Pages,
    asked: Arc<Mutex<Vec<String>>>,
    /// Only who shows a key sees anything.
    private: Arc<AtomicBool>,
}

impl Server {
    fn new() -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap()).leak();
        let (pages, asked) = (Pages::default(), Arc::new(Mutex::new(Vec::new())));
        let private = Arc::new(AtomicBool::new(false));
        let closed = private.clone();
        let (from, note) = (pages.clone(), asked.clone());
        std::thread::spawn(move || {
            for call in listener.incoming() {
                let mut call = call.unwrap();
                let lines: Vec<String> = BufReader::new(call.try_clone().unwrap())
                    .lines()
                    .map_while(Result::ok)
                    .take_while(|l| !l.is_empty())
                    .collect();
                let path = lines[0].split(' ').nth(1).unwrap().to_owned();
                let key = lines.iter().find(|l| l.to_lowercase().starts_with("authorization"));
                note.lock().unwrap().push(format!("{path} {}", key.cloned().unwrap_or_default()));
                let hidden = key.is_none() && closed.load(Ordering::Relaxed);
                let found = from.lock().unwrap().get(&path).cloned().filter(|_| !hidden);
                let (code, body) = found.unwrap_or((404, Vec::new()));
                let head = format!(
                    "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = call.write_all(head.as_bytes()).and_then(|()| call.write_all(&body));
            }
        });
        Server { address, pages, asked, private }
    }

    fn put(&self, path: &str, body: impl Into<Vec<u8>>) {
        self.pages.lock().unwrap().insert(path.to_owned(), (200, body.into()));
    }

    /// Publishes a version. What arrives may be other than what the checksum says.
    fn publish(&self, version: &str, file: &[u8], arrives: &[u8]) {
        let sum: String = Sha256::digest(file).iter().map(|b| format!("{b:02x}")).collect();
        let about = format!(
            r#"{{"tag_name":"v{version}","body":"* News","assets":[{{"name":"app-linux.tar.xz","id":7,"size":{},"digest":"sha256:{sum}"}}]}}"#,
            file.len()
        );
        self.put("/repos/us/app/releases/latest", about);
        self.put("/repos/us/app/releases/assets/7", arrives);
    }

    fn source(&self) -> Source {
        Source {
            server: self.address,
            repository: "us/app",
            file: ("app-linux", ".tar.xz"),
            key: None,
            signers: &[],
        }
    }
}

/// A program that puts itself and what lies beside it into the folder of the test.
fn program(home: &Path, version: &str) -> String {
    format!(
        "#!/bin/sh\n# {version}\nset -e\n[ \"$1\" = --install ] || exit 0\nfrom=$(dirname \"$0\")\n\
         cp \"$0\" '{h}/app.new'; mv '{h}/app.new' '{h}/app'\n\
         cp \"$from/beside\" '{h}/beside.new'; mv '{h}/beside.new' '{h}/beside'\n",
        h = home.display()
    )
}

fn pack(files: &[(&str, &str)]) -> Vec<u8> {
    let options = lzma_rust2::XzOptions::with_preset(1);
    let mut all = tar::Builder::new(lzma_rust2::XzWriter::new(Vec::new(), options).unwrap());
    for (name, text) in files {
        let mut head = tar::Header::new_gnu();
        head.set_size(text.len() as u64);
        head.set_mode(0o755);
        all.append_data(&mut head, format!("App/{name}"), text.as_bytes()).unwrap();
    }
    all.into_inner().unwrap().finish().unwrap()
}

/// A home with version 0.1.0 in it.
fn installed(name: &str) -> Place {
    let home = std::env::temp_dir().join(format!("renew {name} {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("app"), program(&home, "0.1.0")).unwrap();
    std::fs::set_permissions(home.join("app"), PermissionsExt::from_mode(0o755)).unwrap();
    std::fs::write(home.join("beside"), "0.1.0").unwrap();
    at(home, "0.1.0")
}

fn at(home: PathBuf, version: &str) -> Place {
    let now = Version::parse(version).unwrap();
    Place { home, program: "app", parts: &["app", "beside"], now, way: Way::Folder }
}

fn state(p: &Place) -> (String, String) {
    let read = |f: &str| std::fs::read_to_string(p.home.join(f)).unwrap();
    (read("app").lines().nth(1).unwrap().replace("# ", ""), read("beside"))
}

fn both(version: &str) -> (String, String) {
    (version.to_owned(), version.to_owned())
}

fn new_version(p: &Place, version: &str) -> Vec<u8> {
    pack(&[("Install App", &program(&p.home, version)), ("beside", version), ("Read me.txt", "")])
}

fn until(r: &Renewal, fits: impl Fn(&Step) -> bool) -> Step {
    let from = Instant::now();
    loop {
        let step = r.step();
        if fits(&step) {
            return step;
        }
        assert!(from.elapsed() < Duration::from_secs(20), "{step:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_new_version_comes_and_the_old_one_comes_back() {
    let (server, p) = (Server::new(), installed("whole"));
    let file = new_version(&p, "0.2.0");
    server.publish("0.2.0", &file, &file);
    let r = Renewal::new(server.source(), p.clone(), true, Arc::new(|| {}));
    assert_eq!((r.step(), r.looked()), (Step::Quiet, None));
    r.look();
    until(&r, |s| matches!(s, Step::Ready(_)));
    // Until somebody wants it, nothing has changed.
    assert_eq!(state(&p), both("0.1.0"));
    assert!(r.looked().is_some_and(|s| s < 60));

    // A later start knows that it is there, without asking again.
    let asked = server.asked.lock().unwrap().len();
    let r = Renewal::new(server.source(), p.clone(), true, Arc::new(|| {}));
    assert!(matches!(r.step(), Step::Ready(_)));
    let other = Renewal::new(server.source(), p.clone(), true, Arc::new(|| {}));
    assert_eq!(server.asked.lock().unwrap().len(), asked);

    assert_eq!(r.install(None).unwrap().to_string(), "0.2.0");
    assert_eq!(state(&p), both("0.2.0"));
    assert!(!p.home.join("next").exists());
    // A second window that is still open finds it done.
    assert!(other.install(None).is_ok());

    // The new version, as it starts.
    let new = at(p.home.clone(), "0.2.0");
    assert!(new.is_proving() && new.ready().is_none());
    assert_eq!(new.before().unwrap().to_string(), "0.1.0");
    assert_eq!(new.news().unwrap().notes, "* News");
    let started = Renewal::new(server.source(), new.clone(), true, Arc::new(|| {}));
    assert_eq!(started.greeting().unwrap(), "This is version 0.2.0 now");

    // It does not work, so the old one is back and does not take it again by itself.
    assert_eq!(new.go_back(false).unwrap().to_string(), "0.1.0");
    assert_eq!(state(&p), both("0.1.0"));
    let r = Renewal::new(server.source(), p.clone(), true, Arc::new(|| {}));
    assert_eq!(r.greeting().unwrap(), "Version 0.2.0 did not open here, so 0.1.0 is back");
    assert_eq!(r.greeting(), None);
    // A person who asks for it gets it.
    r.look();
    until(&r, |s| matches!(s, Step::Found(_)));
    r.fetch();
    until(&r, |s| matches!(s, Step::Ready(_)));
    // One that was left by hand needs no word.
    let r = Renewal::new(server.source(), p.clone(), true, Arc::new(|| {}));
    r.install(None).unwrap();
    new.go_back(true).unwrap();
    assert_eq!(r.greeting(), None);
    assert_eq!(r.left().unwrap().to_string(), "0.2.0");
    Place::forget(&p.home).unwrap();
    assert_eq!(std::fs::read_dir(&p.home).unwrap().count(), 2);
    std::fs::remove_dir_all(&p.home).unwrap();
}

#[test]
fn what_another_program_fetched_is_not_offered() {
    let (server, p) = (Server::new(), installed("other"));
    let file = new_version(&p, "0.2.0");
    server.publish("0.2.0", &file, &file);
    let r = Renewal::new(server.source(), p.clone(), true, Arc::new(|| {}));
    r.look();
    until(&r, |s| matches!(s, Step::Ready(_)));
    let first = |repository| {
        let source = Source { repository, ..server.source() };
        Renewal::new(source, p.clone(), false, Arc::new(|| {})).step()
    };
    assert!(matches!(first("us/app"), Step::Ready(_)));
    // Two programs in the same folder, one after the other, as on Windows. The names may begin alike.
    assert_eq!((first("us/ap"), first("us/app-more")), (Step::Quiet, Step::Quiet));
    std::fs::remove_dir_all(&p.home).unwrap();
}

#[test]
fn a_version_that_works_is_trusted() {
    let p = installed("proof");
    Memory::change(&p.home, |m| m.proving = Some(p.now)).unwrap();
    assert!(p.is_proving());
    p.is_proven();
    assert!(!p.is_proving());
    std::fs::remove_dir_all(&p.home).unwrap();
}

#[test]
fn nothing_wrong_is_ever_installed() {
    let (server, p) = (Server::new(), installed("wrong"));
    let good = new_version(&p, "0.2.0");
    let mut bad = good.clone();
    let middle = bad.len() / 2;
    bad[middle] ^= 1;
    let more = [&good[..], b"more"].concat();
    for arrives in [&bad[..], &good[..middle], &more[..]] {
        server.publish("0.2.0", &good, arrives);
        let why = renew(&server.source(), &p, |_| {}).unwrap_err().to_string();
        assert!(why.contains("thrown away"), "{why}");
        assert!(p.ready().is_none());
    }
    // A whole file without a program in it.
    let empty = pack(&[("beside", "0.2.0")]);
    server.publish("0.2.0", &empty, &empty);
    assert!(renew(&server.source(), &p, |_| {}).unwrap_err().to_string().contains("lacks its program"));
    // One that fails half way through.
    let half = program(&p.home, "0.2.0").replace("cp \"$from/beside\"", "echo no room >&2; exit 3; cp ");
    let half = pack(&[("Install App", &half), ("beside", "0.2.0")]);
    server.publish("0.2.0", &half, &half);
    let why = renew(&server.source(), &p, |_| {}).unwrap_err().to_string();
    assert!(why.contains("does not run here, so 0.1.0 stays: no room"), "{why}");
    assert_eq!(state(&p), both("0.1.0"));
    assert_eq!(p.memory().proving, None);
    // Nothing of it stays, or it would seem to be ready.
    assert!(p.ready().is_none() && !p.home.join("next").exists() && !p.home.join("news.json").exists());

    // Older ones and the same one are nothing new.
    for version in ["0.1.0", "0.0.9"] {
        server.publish(version, &good, &good);
        assert_eq!(renew(&server.source(), &p, |_| {}).unwrap(), None);
    }
    std::fs::remove_dir_all(&p.home).unwrap();
}

#[test]
fn nothing_is_fetched_without_being_asked_for() {
    let (server, p) = (Server::new(), installed("by hand"));
    let file = new_version(&p, "0.2.0");
    server.publish("0.2.0", &file, &file);
    let r = Renewal::new(server.source(), p.clone(), false, Arc::new(|| {}));
    r.look();
    until(&r, |s| matches!(s, Step::Found(_)));
    assert_eq!(server.asked.lock().unwrap().len(), 1);
    assert!(r.install(None).is_err());
    server.pages.lock().unwrap().clear();
    r.fetch();
    let Step::Failed { by_hand, .. } = until(&r, |s| matches!(s, Step::Failed { .. })) else { panic!() };
    assert!(by_hand);
    std::fs::remove_dir_all(&p.home).unwrap();
}

#[test]
fn the_key_is_shown_only_where_it_is_needed() {
    let (server, p) = (Server::new(), installed("key"));
    let source = Source { key: Some(|| Some("secret".to_owned())), ..server.source() };
    let file = new_version(&p, "0.2.0");
    server.publish("0.2.0", &file, &file);
    let asked = || std::mem::take(&mut *server.asked.lock().unwrap());
    // everybody may see it: the key stays at home
    assert!(renew(&source, &p, |_| {}).unwrap().is_some());
    let all = asked();
    assert!(all.len() == 2 && !all.iter().any(|a| a.contains("secret")), "{all:?}");
    // private: without the key it is "not found"
    server.private.store(true, Ordering::Relaxed);
    assert!(renew(&source, &p, |_| {}).unwrap().is_some());
    let all = asked();
    let with: Vec<bool> = all.iter().map(|a| a.contains("Bearer secret")).collect();
    assert_eq!(with, [false, true, false, true], "{all:?}");
    let source = Source { key: Some(|| None), ..source };
    assert!(renew(&source, &p, |_| {}).unwrap_err().to_string().contains("sign in"));
    std::fs::remove_dir_all(&p.home).unwrap();
}

/// As OpenSSH writes a piece: its length first.
fn string(bytes: &[u8]) -> Vec<u8> {
    [&(bytes.len() as u32).to_be_bytes(), bytes].concat()
}

#[test]
fn only_what_is_signed_is_fetched_where_that_is_asked_for() {
    use ecad_renew::signed::{LIST, PURPOSE, SIGNATURE, list};
    let (server, p) = (Server::new(), installed("signed"));
    let key = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
    let public = [string(b"ssh-ed25519"), string(key.public_key().as_ref())].concat();
    let line = format!("ssh-ed25519 {} test", BASE64_STANDARD.encode(&public));
    let signers: &'static [&'static str] = vec![&*line.leak()].leak();
    let source = Source { signers, ..server.source() };
    let file = new_version(&p, "0.2.0");
    let publish = |version: &str, signed: Option<&str>| {
        server.publish(version, &file, &file);
        let Some(text) = signed else { return };
        let about = [string(PURPOSE.as_bytes()), string(b""), string(b"sha512")].concat();
        let sum = string(&Sha512::digest(text));
        let signature = key.sign(&[b"SSHSIG", &about[..], &sum].concat());
        let signature = string(&[string(b"ssh-ed25519"), string(signature.as_ref())].concat());
        let all = [b"SSHSIG\0\0\0\x01", &string(&public)[..], &about, &signature].concat();
        let all = BASE64_STANDARD.encode(all);
        let signature = format!("-----BEGIN SSH SIGNATURE-----\n{all}\n-----END SSH SIGNATURE-----\n");
        let mut pages = server.pages.lock().unwrap();
        let about = pages.get_mut("/repos/us/app/releases/latest").unwrap();
        let more = format!(r#""assets":[{{"name":"{LIST}","id":8}},{{"name":"{SIGNATURE}","id":9}},"#);
        about.1 = String::from_utf8(about.1.clone()).unwrap().replace(r#""assets":["#, &more).into();
        pages.insert("/repos/us/app/releases/assets/8".into(), (200, text.into()));
        pages.insert("/repos/us/app/releases/assets/9".into(), (200, signature.into()));
    };
    let why = || {
        server.asked.lock().unwrap().clear();
        let why = renew(&source, &p, |_| {}).unwrap_err().to_string();
        let asked = server.asked.lock().unwrap().clone();
        assert!(!asked.iter().any(|a| a.contains("/assets/7")), "fetched all the same: {asked:?}");
        assert_eq!(state(&p), both("0.1.0"));
        why
    };
    let v = |text| Version::parse(text).unwrap();
    let on_disk = p.home.join("app-linux.tar.xz");
    std::fs::write(&on_disk, &file).unwrap();
    let good = list("us/app", v("0.2.0"), &[&on_disk]).unwrap();

    publish("0.2.0", None);
    assert!(why().contains("0.2.0 is not signed"));
    // An old release under a new number, with the signature it had.
    publish("0.3.0", Some(&good));
    assert!(why().contains("not for version 0.3.0"));
    // A file that is not the signed one, though GitHub's checksum fits.
    std::fs::write(&on_disk, "another").unwrap();
    publish("0.2.0", Some(&list("us/app", v("0.2.0"), &[&on_disk]).unwrap()));
    assert!(renew(&source, &p, |_| {}).unwrap_err().to_string().contains("thrown away"));
    assert_eq!(state(&p), both("0.1.0"));
    // The version that is here already needs none.
    publish("0.1.0", None);
    assert_eq!(renew(&source, &p, |_| {}).unwrap(), None);

    publish("0.2.0", Some(&good));
    assert_eq!(renew(&source, &p, |_| {}).unwrap(), Some(v("0.2.0")));
    assert_eq!(state(&p), both("0.2.0"));
    // Who asks for no signature takes a signed one as well: so the versions of before come along.
    std::fs::remove_dir_all(&p.home).unwrap();
    let p = installed("signed 2");
    let file = new_version(&p, "0.2.0");
    server.publish("0.2.0", &file, &file);
    let mut pages = server.pages.lock().unwrap();
    let about = pages.get_mut("/repos/us/app/releases/latest").unwrap();
    let more = format!(r#""assets":[{{"name":"{LIST}","id":8}},{{"name":"{SIGNATURE}","id":9}},"#);
    about.1 = String::from_utf8(about.1.clone()).unwrap().replace(r#""assets":["#, &more).into();
    drop(pages);
    assert_eq!(renew(&server.source(), &p, |_| {}).unwrap(), Some(v("0.2.0")));
    std::fs::remove_dir_all(&p.home).unwrap();
}
