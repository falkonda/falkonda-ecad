//! Checks a collection of parts, takes in new ones and makes the pack that Falkonda reads. The same
//! as `ecad parts check` and `ecad parts collect`, but it is built in a minute, for the checks on GitHub.

use ecad_collection::command;
use std::process::ExitCode;

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let result = match &words[..] {
        ["check", rest @ ..] => command::check(rest),
        ["collect", rest @ ..] => command::collect(rest),
        ["pack", rest @ ..] => command::pack(rest),
        ["request", rest @ ..] => command::request(rest),
        _ => Err("say: ecad-collection check, collect, pack or request".into()),
    };
    result.unwrap_or_else(|e| {
        eprintln!("error: {e}");
        ExitCode::FAILURE
    })
}
