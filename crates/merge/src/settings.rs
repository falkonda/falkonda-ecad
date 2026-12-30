//! Project files, which are JSON.

use crate::{Clash, Merged, Winner};
use serde_json::{Map, Value};

pub(crate) fn merge(base: &str, mine: &str, theirs: &str, winner: Winner) -> Result<Merged, String> {
    let read = |text: &str| serde_json::from_str::<Value>(text).map_err(|e| format!("the project cannot be read: {e}"));
    let (mine, theirs) = (read(mine)?, read(theirs)?);
    let base = if base.trim().is_empty() { Value::Object(Map::new()) } else { read(base)? };
    let mut clashes = Vec::new();
    let out = value(Some(&base), Some(&mine), Some(&theirs), "", winner, &mut clashes).unwrap_or_default();
    let text = serde_json::to_string_pretty(&out).map_err(|e| e.to_string())? + "\n";
    Ok(Merged { text, clashes, is_mixed: true, twice: Vec::new() })
}

/// What a value of a list is known by.
fn name(v: &Value) -> Option<&str> {
    v.get("name")?.as_str()
}

fn by_name(v: &Value) -> Option<Vec<(&str, &Value)>> {
    let all = v.as_array()?.iter().map(|v| Some((name(v)?, v))).collect::<Option<Vec<_>>>()?;
    let mut names: Vec<&str> = all.iter().map(|a| a.0).collect();
    names.sort_unstable();
    names.dedup();
    (names.len() == all.len()).then_some(all)
}

fn value(
    base: Option<&Value>,
    mine: Option<&Value>,
    theirs: Option<&Value>,
    path: &str,
    winner: Winner,
    clashes: &mut Vec<Clash>,
) -> Option<Value> {
    if mine == theirs || base == theirs {
        return mine.cloned();
    }
    if base == mine {
        return theirs.cloned();
    }
    let below = |key: &str| if path.is_empty() { key.to_owned() } else { format!("{path}, {}", key.replace('_', " ")) };
    if let (Some(Value::Object(m)), Some(Value::Object(t))) = (mine, theirs) {
        let mut out = Map::new();
        for key in m.keys().chain(t.keys().filter(|k| !m.contains_key(*k))) {
            let base = base.and_then(|b| b.get(key));
            if let Some(v) = value(base, m.get(key), t.get(key), &below(key), winner, clashes) {
                out.insert(key.clone(), v);
            }
        }
        return Some(Value::Object(out));
    }
    if let (Some(m), Some(t)) = (mine.and_then(by_name), theirs.and_then(by_name)) {
        let b = base.and_then(by_name).unwrap_or_default();
        let of = |all: &[(&str, &Value)], key: &str| all.iter().find(|a| a.0 == key).map(|a| a.1.clone());
        let keys = m.iter().map(|a| a.0).chain(t.iter().map(|a| a.0).filter(|k| !m.iter().any(|a| a.0 == *k)));
        let all = keys.filter_map(|k| {
            value(of(&b, k).as_ref(), of(&m, k).as_ref(), of(&t, k).as_ref(), &below(k), winner, clashes)
        });
        return Some(Value::Array(all.collect()));
    }
    let say = |v: Option<&Value>| match v {
        None => "taken out".to_owned(),
        Some(Value::String(s)) => s.clone(),
        Some(v) => {
            let text = v.to_string();
            if text.chars().count() > 60 { "changed".to_owned() } else { text }
        }
    };
    clashes.push(Clash { what: path.to_owned(), mine: say(mine), theirs: say(theirs) });
    if winner == Winner::Mine { mine.cloned() } else { theirs.cloned() }
}
