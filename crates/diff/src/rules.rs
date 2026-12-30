//! The rules in two project files.

use crate::{Change, Did, Kind, sorted, turned};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// How people call what the file has short names for.
fn called(key: &str) -> String {
    let known = [
        ("clearance", "Gap"),
        ("track_width", "Track width"),
        ("via_diameter", "Via size"),
        ("via_drill", "Via hole"),
        ("microvia_diameter", "Laser via size"),
        ("microvia_drill", "Laser via hole"),
        ("diff_pair_width", "Pair width"),
        ("diff_pair_gap", "Pair gap"),
        ("diff_pair_via_gap", "Gap between the vias of a pair"),
        ("min_clearance", "Least gap"),
        ("min_track_width", "Least track width"),
        ("min_via_diameter", "Least via size"),
        ("min_through_hole_diameter", "Least hole"),
        ("min_copper_edge_clearance", "Least gap to the edge"),
        ("min_hole_clearance", "Least gap to holes"),
        ("min_hole_to_hole", "Least gap between holes"),
        ("min_via_annular_width", "Least copper around holes"),
    ];
    if let Some(k) = known.iter().find(|k| k.0 == key) {
        return k.1.to_owned();
    }
    let words = key.replace('_', " ");
    let mut letters = words.chars();
    letters.next().map_or(String::new(), |c| c.to_uppercase().chain(letters).collect())
}

fn text(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(v) => v.to_string(),
    }
}

/// What two objects say otherwise, leaving out what is only how it is shown.
fn between(a: &Value, b: &Value) -> Vec<String> {
    let none = serde_json::Map::new();
    let (a, b) = (a.as_object().unwrap_or(&none), b.as_object().unwrap_or(&none));
    let is_look = |k: &str| k.contains("color") || k == "name" || k == "line_style" || k == "priority";
    let keys: BTreeSet<&String> = a.keys().chain(b.keys()).filter(|k| !is_look(k)).collect();
    let words = keys.into_iter().filter_map(|k| {
        let (x, y) = (text(a.get(k)), text(b.get(k)));
        (x != y).then(|| turned(&called(k), &x, &y))
    });
    words.collect()
}

/// What is different in the rules and net classes of two `.kicad_pro` files. Files that cannot be read say nothing.
pub fn rules(old: &str, new: &str) -> Vec<Change> {
    let read = |t: &str| serde_json::from_str::<Value>(t).unwrap_or_default();
    let (old, new) = (read(old), read(new));
    let mut out = Vec::new();
    if old.is_null() || new.is_null() {
        return out;
    }
    let classes = |v: &Value| -> BTreeMap<String, Value> {
        let all = v["net_settings"]["classes"].as_array().cloned().unwrap_or_default();
        all.into_iter().map(|c| (text(c.get("name")), c)).collect()
    };
    let (then, now) = (classes(&old), classes(&new));
    for name in then.keys().chain(now.keys()).collect::<BTreeSet<_>>() {
        let title = format!("Net class {name}");
        match (then.get(name), now.get(name)) {
            (Some(a), Some(b)) => {
                let words = between(a, b);
                if !words.is_empty() {
                    out.push(Change::new(Kind::Rules, Did::Changed, title, words.join(". ")));
                }
            }
            (None, _) => out.push(Change::new(Kind::Rules, Did::Added, title, "")),
            (_, None) => out.push(Change::new(Kind::Rules, Did::Removed, title, "")),
        }
    }
    for key in ["netclass_patterns", "netclass_assignments"] {
        if old["net_settings"][key] != new["net_settings"][key] {
            out.push(Change::new(Kind::Rules, Did::Changed, "Nets of the classes", "Other nets are in them"));
            break;
        }
    }
    let limits = |v: &Value| v["board"]["design_settings"]["rules"].clone();
    for words in between(&limits(&old), &limits(&new)) {
        out.push(Change::new(Kind::Rules, Did::Changed, "Limits of the board", words));
    }
    sorted(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_and_limits() {
        let of = |gap: f64, least: f64, more: &str| {
            format!(
                r#"{{"net_settings": {{"classes": [{{"name": "Default", "clearance": {gap}, "pcb_color": "{gap}"}}{more}]}},
                "board": {{"design_settings": {{"rules": {{"min_track_width": {least}}}}}}}}}"#
            )
        };
        let all = rules(&of(0.2, 0.1, ""), &of(0.15, 0.09, r#", {"name": "USB"}"#));
        let words: Vec<String> = all.iter().map(|c| format!("{}: {}", c.name, c.words)).collect();
        assert_eq!(words, ["Limits of the board: Least track width 0.1 → 0.09", "Net class Default: Gap 0.2 → 0.15", "Net class USB: "]);
        assert!(rules("", &of(0.2, 0.1, "")).is_empty());
    }
}
