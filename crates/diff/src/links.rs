//! Which pins are joined otherwise than before. A net that only has another name is one change and not many.

use std::collections::{BTreeMap, HashMap, HashSet};

/// Part and pin.
pub(crate) type Pin = (String, String);

#[derive(Default, Debug, PartialEq)]
pub(crate) struct Links {
    /// Nets that people named, with another name now.
    pub renamed: Vec<(String, String)>,
    /// Pins on another net, with the names of both. None if nothing else was or is on it.
    pub moved: Vec<(Pin, Option<String>, Option<String>)>,
    /// What each old net is called now.
    pub now: HashMap<String, String>,
}

/// A name that a program made up.
fn is_made_up(net: &str) -> bool {
    net.rsplit('/').next().is_some_and(|n| n.starts_with("Net-(") || n.starts_with("unconnected-("))
}

/// The nets by pin on both sides. Pins that are only on one side say nothing here, as their parts came or went.
pub(crate) fn compare(old: &BTreeMap<Pin, String>, new: &BTreeMap<Pin, String>) -> Links {
    let alone = |all: &BTreeMap<Pin, String>| {
        let mut count: HashMap<String, usize> = HashMap::new();
        all.values().for_each(|n| *count.entry(n.clone()).or_default() += 1);
        move |n: &str| n.is_empty() || count.get(n).is_none_or(|c| *c < 2)
    };
    let (alone_then, alone_now) = (alone(old), alone(new));
    let mut shared: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    for (pin, a) in old {
        if let Some(b) = new.get(pin)
            && !a.is_empty()
            && !b.is_empty()
        {
            *shared.entry((a, b)).or_default() += 1;
        }
    }
    // Those with the most pins in common are the same net. The name decides between equal ones.
    let mut order: Vec<((&str, &str), usize)> = shared.into_iter().collect();
    order.sort_by_key(|((a, b), n)| (std::cmp::Reverse(*n), a != b));
    let (mut now, mut taken) = (HashMap::new(), HashSet::new());
    for ((a, b), _) in order {
        if !now.contains_key(a) && !taken.contains(b) {
            now.insert(a.to_owned(), b.to_owned());
            taken.insert(b);
        }
    }
    let mut renamed: Vec<(String, String)> = now
        .iter()
        .filter(|(a, b)| a != b && !(is_made_up(a) && is_made_up(b)) && !(alone_then(a) && alone_now(b)))
        .map(|(a, b)| (a.clone(), b.clone()))
        .collect();
    renamed.sort();
    let mut moved = Vec::new();
    for (pin, a) in old {
        let Some(b) = new.get(pin) else { continue };
        let (was, is) = (!alone_then(a), !alone_now(b));
        if (!was && !is) || (was && is && now.get(a) == Some(b)) {
            continue;
        }
        // Its neighbour came or went as a whole, but the net is the same.
        if was != is && (a == b || now.get(a) == Some(b)) {
            continue;
        }
        moved.push((pin.clone(), was.then(|| a.clone()), is.then(|| b.clone())));
    }
    Links { renamed, moved, now }
}

pub(crate) fn words(old: Option<&str>, new: Option<&str>) -> String {
    let name = |n: &str| {
        if is_made_up(n) { "a net without a name".to_owned() } else { ecad_schematic::unescape(n) }
    };
    match (old, new) {
        (Some(a), Some(b)) if is_made_up(a) && is_made_up(b) => "Joined with other pins than before".to_owned(),
        (Some(a), Some(b)) => format!("On {} now, was on {}", name(b), name(a)),
        (None, Some(b)) => format!("On {} now, was open", name(b)),
        (Some(a), None) => format!("Open now, was on {}", name(a)),
        (None, None) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nets(all: &[(&str, &str, &str)]) -> BTreeMap<Pin, String> {
        all.iter().map(|(p, n, net)| (((*p).to_owned(), (*n).to_owned()), (*net).to_owned())).collect()
    }

    #[test]
    fn another_name_is_one_change() {
        let old = nets(&[("R1", "1", "SDA"), ("U1", "3", "SDA"), ("U1", "4", "SCL"), ("U2", "4", "SCL")]);
        let new = nets(&[("R1", "1", "DATA"), ("U1", "3", "DATA"), ("U1", "4", "SCL"), ("U2", "4", "SCL")]);
        let l = compare(&old, &new);
        assert_eq!(l.renamed, [("SDA".to_owned(), "DATA".to_owned())]);
        assert!(l.moved.is_empty());
    }

    #[test]
    fn swapped_pins_are_named() {
        let all = [("U1", "3", "SDA"), ("U1", "4", "SCL"), ("U2", "3", "SDA"), ("U2", "4", "SCL"), ("R1", "1", "SDA"), ("R2", "1", "SCL")];
        let old = nets(&all);
        let mut new = old.clone();
        new.insert(("U1".into(), "3".into()), "SCL".into());
        new.insert(("U1".into(), "4".into()), "SDA".into());
        let l = compare(&old, &new);
        assert!(l.renamed.is_empty());
        assert_eq!(l.moved.len(), 2);
        assert_eq!(words(l.moved[0].1.as_deref(), l.moved[0].2.as_deref()), "On SCL now, was on SDA");
    }

    #[test]
    fn made_up_names_are_no_change() {
        let old = nets(&[("R1", "1", "Net-(R1-Pad1)"), ("U1", "3", "Net-(R1-Pad1)"), ("U1", "5", "unconnected-(U1-Pad5)")]);
        let new = nets(&[("R1", "1", "Net-(U1-A)"), ("U1", "3", "Net-(U1-A)"), ("U1", "5", "")]);
        let l = compare(&old, &new);
        assert_eq!((l.renamed.len(), l.moved.len()), (0, 0));
        let open = nets(&[("R1", "1", ""), ("U1", "3", "Net-(U1-A)"), ("U1", "5", "")]);
        let l = compare(&old, &open);
        assert_eq!(l.moved.len(), 1);
        assert_eq!(words(l.moved[0].1.as_deref(), l.moved[0].2.as_deref()), "Open now, was on a net without a name");
    }
}
