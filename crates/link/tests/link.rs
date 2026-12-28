//! An AI program at one end, a window at the other.

use ecad_link::bridge;
use ecad_link::door::{Ask, Design, Door, What};
use ecad_link::mcp::Content;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn folder(test: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("ecad-link-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    folder
}

fn door(folder: &std::path::Path, title: &str) -> Door {
    let design = Design { title: title.to_owned(), kinds: vec!["board".to_owned()], files: Vec::new(), opens: Vec::new() };
    Door::open(folder, design, Arc::new(|| {})).unwrap()
}

fn next(door: &Door) -> Ask {
    let from = Instant::now();
    loop {
        if let Some(ask) = door.hear() {
            return ask;
        }
        assert!(from.elapsed() < Duration::from_secs(20), "nobody came");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Sends these calls one after the other and gives all answers.
fn talk(folder: PathBuf, calls: Vec<(&str, Value)>) -> std::thread::JoinHandle<Vec<Value>> {
    let hello = json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"clientInfo": {"name": "tester"}}});
    let mut lines = format!("{hello}\n");
    for (name, arguments) in calls {
        let params = json!({"name": name, "arguments": arguments});
        lines += &format!("{}\n", json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params}));
    }
    std::thread::spawn(move || {
        let mut out = Vec::new();
        bridge::run_over(&folder, lines.as_bytes(), &mut out).unwrap();
        let out = String::from_utf8(out).unwrap();
        out.lines().skip(1).map(|l| serde_json::from_str::<Value>(l).unwrap()["result"].take()).collect()
    })
}

#[test]
fn what_is_asked_comes_through_and_back() {
    let folder = folder("through");
    let door = door(&folder, "lamp");
    let program = talk(folder.clone(), vec![("look", json!({})), ("picture", json!({"on": "board"})), ("nothing", json!({}))]);
    let came = next(&door);
    assert!(matches!(&came.what, What::Came(name) if name == "tester"));
    let What::Call(call) = next(&door).what else { panic!("no call") };
    assert_eq!(call.tool, "look");
    call.reply.send(Ok(Content::Text("a lamp".to_owned())));
    let What::Call(call) = next(&door).what else { panic!("no call") };
    assert_eq!(call.arguments["on"], "board");
    call.reply.send(Ok(Content::Picture(vec![1, 2, 3, 4])));
    let last = next(&door);
    assert!(matches!(last.what, What::Left) && last.guest == came.guest);
    let answers = program.join().unwrap();
    assert_eq!(answers[0]["content"][0]["text"], "a lamp");
    assert_eq!(answers[1]["content"][0]["data"], "AQIDBA==");
    assert!(answers[2].is_null());
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn without_the_key_nobody_is_heard() {
    let folder = folder("key");
    let door = door(&folder, "lamp");
    let file = std::fs::read_dir(&folder).unwrap().next().unwrap().unwrap().path();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&folder), mode(&file)), (0o700, 0o600));
    }
    let known: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let port = known["port"].as_u64().unwrap() as u16;
    let proof = known["proof"].as_str().unwrap();
    // A page in a browser can only send such things.
    for first in ["POST / HTTP/1.1\r\n\r\n{\"tool\":\"look\"}\n", "{\"key\":\"\"}\n", "{\"key\":\"wrong\"}\n{\"tool\":\"look\"}\n"] {
        let mut way = TcpStream::connect(("127.0.0.1", port)).unwrap();
        way.write_all(first.as_bytes()).unwrap();
        let mut said = String::new();
        // It may be cut off instead of closed.
        let _ = way.read_to_string(&mut said);
        assert!(said.is_empty() && !said.contains(proof), "{said}");
    }
    assert!(door.hear().is_none());
    // The right key is answered with the proof that this is the window.
    let mut way = TcpStream::connect(("127.0.0.1", port)).unwrap();
    writeln!(way, "{}", json!({"key": known["key"], "program": "a\nb\u{7}"})).unwrap();
    let mut said = String::new();
    BufReader::new(way).read_line(&mut said).unwrap();
    assert!(said.contains(proof));
    assert!(matches!(next(&door).what, What::Came(name) if name == "a b"));
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_closed_door_is_told_in_words() {
    let folder = folder("closed");
    let text = |answers: Vec<Value>| answers[0]["content"][0]["text"].as_str().unwrap().to_owned();
    assert!(text(talk(folder.clone(), vec![("look", json!({}))]).join().unwrap()).contains("Let an AI in"));
    // A window that ended without tidying up leaves its file.
    let door = door(&folder, "lamp");
    let file = std::fs::read_dir(&folder).unwrap().next().unwrap().unwrap().path();
    let left = std::fs::read(&file).unwrap();
    drop(door);
    assert!(!file.exists());
    std::fs::write(&file, left).unwrap();
    assert!(text(talk(folder.clone(), vec![("look", json!({}))]).join().unwrap()).contains("Let an AI in"));
    assert!(!file.exists());
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_question_is_answered_even_if_the_door_closes() {
    let folder = folder("closes");
    let door = door(&folder, "lamp");
    let program = talk(folder.clone(), vec![("look", json!({})), ("look", json!({}))]);
    next(&door);
    let call = next(&door);
    drop(door);
    drop(call);
    let answers = program.join().unwrap();
    let text = |i: usize| answers[i]["content"][0]["text"].as_str().unwrap().to_owned();
    assert!(text(0).contains("closed"), "{}", text(0));
    assert!(answers.iter().all(|a| a["isError"] == true));
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn several_designs_are_told_apart() {
    let folder = folder("several");
    let (lamp, radio) = (door(&folder, "lamp"), door(&folder, "radio"));
    let program = talk(folder.clone(), vec![("look", json!({})), ("look", json!({"design": "radio"})), ("look", json!({"design": "tv"}))]);
    next(&radio);
    let What::Call(call) = next(&radio).what else { panic!("no call") };
    call.reply.send(Ok(Content::Text("a radio".to_owned())));
    let answers = program.join().unwrap();
    let text = |i: usize| answers[i]["content"][0]["text"].as_str().unwrap();
    assert!(text(0).contains("'lamp' (board), 'radio' (board)"), "{}", text(0));
    assert_eq!(text(1), "a radio");
    assert!(text(2).contains("no design 'tv'"));
    assert!(lamp.hear().is_none());
    std::fs::remove_dir_all(folder).unwrap();
}

/// A person thinks for a while before they allow something, and an AI before it asks for the next thing.
#[test]
fn both_ends_have_time() {
    let folder = folder("time");
    let door = door(&folder, "lamp");
    let program = talk(folder.clone(), vec![("look", json!({}))]);
    next(&door);
    let What::Call(call) = next(&door).what else { panic!("no call") };
    let file = std::fs::read_dir(&folder).unwrap().next().unwrap().unwrap().path();
    let known: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let mut quiet = TcpStream::connect(("127.0.0.1", known["port"].as_u64().unwrap() as u16)).unwrap();
    writeln!(quiet, "{}", json!({"key": known["key"], "program": "quiet"})).unwrap();
    assert!(matches!(next(&door).what, What::Came(name) if name == "quiet"));
    // Longer than either end waits for the first line of the other.
    std::thread::sleep(Duration::from_secs(7));
    writeln!(quiet, "{}", json!({"tool": "look"})).unwrap();
    assert!(matches!(next(&door).what, What::Call(_)));
    call.reply.send(Ok(Content::Text("a lamp".to_owned())));
    assert_eq!(program.join().unwrap()[0]["content"][0]["text"], "a lamp");
    std::fs::remove_dir_all(folder).unwrap();
}
