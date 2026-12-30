//! What to tell people about circuits that were laid out like others.

use crate::{Fresh, Place};

/// `CH2`, `CH2 and CH3`, `CH2, CH3 and 6 more`.
pub fn listed(all: &[String]) -> String {
    match all {
        [] => String::new(),
        [one] => one.clone(),
        [most @ .., last] if all.len() <= 4 => format!("{} and {last}", most.join(", ")),
        [a, b, rest @ ..] => format!("{a}, {b} and {} more", rest.len()),
    }
}

pub fn is_or_are(n: usize) -> &'static str {
    if n == 1 { "is" } else { "are" }
}

/// What an update laid out by itself, in one sentence for each finished circuit. Empty if there was nothing.
pub fn told(fresh: &[Fresh]) -> String {
    let mut groups: Vec<((&str, bool), Vec<&Fresh>)> = Vec::new();
    for f in fresh {
        let key = (f.like.as_str(), f.is_kept);
        match groups.iter_mut().find(|g| g.0 == key) {
            Some(g) => g.1.push(f),
            None => groups.push((key, vec![f])),
        }
    }
    let one = |((like, is_kept), all): &((&str, bool), Vec<&Fresh>)| {
        let names: Vec<String> = all.iter().map(|f| f.name.clone()).collect();
        let like = if *is_kept { "as it was kept with the block".to_owned() } else { format!("like {like}") };
        let beside = all.iter().filter(|f| f.place == Place::Beside).count();
        let place = match beside {
            0 => "",
            n if n == all.len() => ", beside the board",
            _ => ", some beside the board as there is no more room",
        };
        format!("{} {} laid out {like}{place}", listed(&names), is_or_are(all.len()))
    };
    groups.iter().map(one).collect::<Vec<_>>().join(". ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_laid_out_is_told_in_one_sentence() {
        let fresh = |name: &str, like: &str, is_kept, place| Fresh {
            name: name.into(),
            like: like.into(),
            is_kept,
            place,
            parts: Vec::new(),
            others: Vec::new(),
            open: Vec::new(),
        };
        assert_eq!(told(&[]), "");
        let row = [fresh("CH2", "CH1", false, Place::InLine), fresh("CH3", "CH1", false, Place::InLine)];
        assert_eq!(told(&row), "CH2 and CH3 are laid out like CH1");
        let kept = [fresh("Amp", "amp", true, Place::Beside), row[0].clone()];
        assert_eq!(told(&kept), "Amp is laid out as it was kept with the block, beside the board. CH2 is laid out like CH1");
        let many: Vec<String> = (1..=8).map(|n| format!("CH{n}")).collect();
        assert_eq!(listed(&many), "CH1, CH2 and 6 more");
        assert_eq!(listed(&many[..4]), "CH1, CH2, CH3 and CH4");
    }
}
