//! Pretends to be GitHub with one release, to try out a whole renewal with the real program.
//!
//! `pretend VERSION FILE [NOTES]` serves the file at an address that it prints. Then start the installed
//! program with `ECAD_RENEW_FROM` set to that address. `signed.txt` and `signed.txt.sig` beside the file
//! are served too. With `ECAD_RENEW_SIGNER` set to a public key the program wants to see them.

use ecad_renew::signed::{LIST, SIGNATURE};
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [version, file, notes @ ..] = &args[..] else { return Err("usage: pretend VERSION FILE [NOTES]".into()) };
    let bytes = std::fs::read(file)?;
    let sum: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    let name = Path::new(file).file_name().unwrap_or_default().to_string_lossy();
    let notes = notes.first().map_or("* Something new", String::as_str);
    let mut files = vec![serde_json::json!(
        { "name": name, "id": 1, "size": bytes.len(), "digest": format!("sha256:{sum}") }
    )];
    let beside = [LIST, SIGNATURE].map(|name| std::fs::read(Path::new(file).with_file_name(name)).ok());
    for (i, name) in [LIST, SIGNATURE].into_iter().enumerate().filter(|(i, _)| beside[*i].is_some()) {
        files.push(serde_json::json!({ "name": name, "id": i + 2 }));
    }
    let about = serde_json::json!({ "tag_name": format!("v{version}"), "body": notes, "assets": files });
    let listener = TcpListener::bind("127.0.0.1:0")?;
    println!("http://{}", listener.local_addr()?);
    for call in listener.incoming() {
        let mut call = call?;
        let asked = BufReader::new(call.try_clone()?);
        let lines: Vec<String> = asked.lines().map_while(Result::ok).take_while(|l| !l.is_empty()).collect();
        let path = lines.first().and_then(|l| l.split(' ').nth(1)).unwrap_or_default();
        eprintln!("{path}");
        let body = match path {
            p if p.ends_with("/releases/latest") => about.to_string().into_bytes(),
            p if p.ends_with("/assets/1") => bytes.clone(),
            p if p.ends_with("/assets/2") => beside[0].clone().unwrap_or_default(),
            p if p.ends_with("/assets/3") => beside[1].clone().unwrap_or_default(),
            _ => Vec::new(),
        };
        let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
        // Whoever has heard enough hangs up.
        let _ = call.write_all(head.as_bytes()).and_then(|()| call.write_all(&body));
    }
    Ok(())
}
