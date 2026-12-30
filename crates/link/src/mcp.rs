//! The Model Context Protocol over standard input and output: one JSON-RPC message per line. It
//! answers one request after another.

use serde_json::{Value, json};
use std::io::{BufRead, Write};

/// Newest first. A client that asks for another one gets the newest.
const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// What a tool gives.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Content {
    Text(String),
    /// A PNG file.
    Picture(Vec<u8>),
}

/// What came of a call, or what went wrong and how to go on.
pub type Answer = Result<Content, String>;

/// What an AI program can use.
pub trait Tools {
    /// How to go about it, for the model.
    fn instructions(&self) -> String;
    /// The tools, made with [`tool`].
    fn list(&self) -> Vec<Value>;
    /// `None` if there is no such tool.
    fn call(&mut self, tool: &str, arguments: &Value) -> Option<Answer>;
    /// What the program at the other end calls itself.
    fn meet(&mut self, _program: &str) {}
}

pub fn tool(name: &str, what: &str, properties: Value, required: Value) -> Value {
    let input = json!({"type": "object", "properties": properties, "required": required});
    json!({"name": name, "description": what, "inputSchema": input})
}

/// Answers until the input ends.
pub fn serve(tools: &mut impl Tools, input: impl BufRead, mut output: impl Write) -> std::io::Result<()> {
    let mut say = |m: &Value| {
        writeln!(output, "{m}")?;
        output.flush()
    };
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str(&line) {
            Ok(Value::Array(all)) => {
                let answers: Vec<Value> = all.iter().filter_map(|m| message(tools, m)).collect();
                if !answers.is_empty() {
                    say(&answers.into())?;
                }
            }
            Ok(m) => message(tools, &m).map_or(Ok(()), |a| say(&a))?,
            Err(_) => say(&error(Value::Null, -32700, "this is not JSON"))?,
        }
    }
    Ok(())
}

fn error(id: Value, code: i32, why: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": why}})
}

fn text(t: &str) -> Value {
    json!({"type": "text", "text": t.trim_end()})
}

/// The answer to a message, if it wants one.
fn message(tools: &mut impl Tools, m: &Value) -> Option<Value> {
    let id = m.get("id").filter(|i| !i.is_null()).cloned();
    let Some(method) = m["method"].as_str() else {
        // An answer to a request; this server makes none.
        let is_answer = m.get("result").is_some() || m.get("error").is_some();
        let why = "this is not a request";
        return (!is_answer).then(|| error(id.unwrap_or_default(), -32600, why));
    };
    let id = id?;
    let params = &m["params"];
    let result = match method {
        "initialize" => {
            let client = &params["clientInfo"];
            let name = client["title"].as_str().or_else(|| client["name"].as_str());
            tools.meet(name.unwrap_or_default());
            let asked = params["protocolVersion"].as_str().unwrap_or_default();
            let version = VERSIONS.into_iter().find(|v| *v == asked).unwrap_or(VERSIONS[0]);
            json!({
                "protocolVersion": version,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "ecad", "version": env!("CARGO_PKG_VERSION")},
                "instructions": tools.instructions(),
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools": tools.list()}),
        "tools/call" => {
            let tool = params["name"].as_str().unwrap_or_default();
            match tools.call(tool, &params["arguments"]) {
                Some(Ok(Content::Text(t))) => json!({"content": [text(&t)], "isError": false}),
                Some(Ok(Content::Picture(png))) => {
                    let image = json!({"type": "image", "data": base64(&png), "mimeType": "image/png"});
                    json!({"content": [image], "isError": false})
                }
                Some(Err(why)) => json!({"content": [text(&why)], "isError": true}),
                None => return Some(error(id, -32602, &format!("there is no tool '{tool}'"))),
            }
        }
        _ => return Some(error(id, -32601, &format!("there is no method {method}"))),
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

const SIGNS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub(crate) fn base64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for three in data.chunks(3) {
        let n = three.iter().fold(0u32, |n, b| n << 8 | u32::from(*b)) << (8 * (3 - three.len()));
        for k in 0..4 {
            let sign = SIGNS[(n >> (18 - 6 * k) & 63) as usize] as char;
            out.push(if k <= three.len() { sign } else { '=' });
        }
    }
    out
}

pub(crate) fn from_base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut n, mut bits) = (0u32, 0);
    for b in text.trim_end_matches('=').bytes() {
        n = n << 6 | SIGNS.iter().position(|s| *s == b)? as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((n >> bits) as u8);
            n &= (1 << bits) - 1;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_fills_up_the_end() {
        let words = ["", "f", "fo", "foo", "foob"];
        let all = words.map(|s| base64(s.as_bytes()));
        assert_eq!(all, ["", "Zg==", "Zm8=", "Zm9v", "Zm9vYg=="]);
        assert_eq!(all.map(|t| from_base64(&t).unwrap()), words.map(|w| w.as_bytes().to_vec()));
        assert_eq!(from_base64("Zm 8="), None);
    }
}
