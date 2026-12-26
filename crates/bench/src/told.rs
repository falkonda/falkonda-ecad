//! What a part takes, as the person who draws it writes it in its field `Load`: `2A`, `5W`, `0.8A 2A`
//! for what it takes normally and at most, or `+1V0=3A +1V8=0.4A 1A` for each of its supplies.

use crate::element::Does;
use crate::Grade;
use crate::stand::Builder;
use crate::view::Rails;
use ecad_board::NetId;
use ecad_roles::value::number;

/// The field that says it.
pub(crate) const FIELD: &str = "Load";

#[derive(Clone, Copy, PartialEq, Debug)]
enum Amount {
    Amps(f64),
    Watts(f64),
}

/// What one supply takes, or all of them that aren't named.
#[derive(Clone, PartialEq, Debug)]
struct Told {
    net: Option<String>,
    normal: Amount,
    most: Amount,
}

fn amount(word: &str) -> Option<Amount> {
    let word = word.trim();
    let value = |unit: [char; 2]| number(word.strip_suffix(unit)?.trim()).filter(|v| (0.0..1e4).contains(v));
    value(['A', 'a']).map(Amount::Amps).or_else(|| value(['W', 'w']).map(Amount::Watts))
}

/// `None` if there is something in it that can't be read.
fn read(text: &str) -> Option<Vec<Told>> {
    let mut out: Vec<Told> = Vec::new();
    let mut has_most = true;
    for word in text.split([' ', ',', ';', '/']).filter(|w| !w.is_empty()) {
        let (net, value) = match word.rsplit_once('=') {
            Some((net, value)) => (Some(net.to_owned()), amount(value)?),
            None => (None, amount(word)?),
        };
        match out.last_mut() {
            Some(last) if net.is_none() && !has_most => {
                last.most = value;
                has_most = true;
            }
            _ => {
                out.push(Told { net, normal: value, most: value });
                has_most = false;
            }
        }
    }
    (!out.is_empty()).then_some(out)
}

/// The name of a supply without its sheet and sign.
fn plain(net: &str) -> String {
    net.rsplit('/').next().unwrap_or("").trim_start_matches('+').to_uppercase()
}

/// Gives each part the loads that its field tells.
pub(crate) fn take(b: &mut Builder, rails: &Rails) {
    let v = b.view;
    for part in 0..v.roles.parts.len() as u32 {
        let Some(text) = v.footprint(part).field(FIELD).filter(|t| !t.trim().is_empty()) else {
            continue;
        };
        let text = text.trim().to_owned();
        let mine: Vec<(usize, Option<NetId>, f64)> = b
            .elements
            .iter()
            .enumerate()
            .filter(|(_, e)| e.part == part)
            .filter_map(|(i, e)| match e.does {
                Does::Load { normal, .. } => Some((i, e.ends[0].net(&v), normal)),
                _ => None,
            })
            .collect();
        // Loudspeakers and terminals have such a field as well, for something else.
        if mine.is_empty() {
            continue;
        }
        let Some(told) = read(&text) else {
            let says = format!("its field Load says \"{text}\", which can't be read as 2A or 5W");
            b.say(part, Grade::Guess, says);
            continue;
        };
        let is_called = |told: &Told, net: Option<NetId>| {
            net.is_some_and(|n| told.net.as_deref().is_some_and(|t| plain(t) == plain(v.net_name(n))))
        };
        let is_named = |net: Option<NetId>| told.iter().any(|t| is_called(t, net));
        let mut missing = Vec::new();
        for t in &told {
            let own: Vec<_> = mine
                .iter()
                .filter(|(_, net, _)| if t.net.is_some() { is_called(t, *net) } else { !is_named(*net) })
                .collect();
            let sum: f64 = own.iter().map(|o| o.2).sum();
            for (i, net, before) in &own {
                let share = if sum > 0.0 { before / sum } else { 1.0 / own.len() as f64 };
                let volts = net.and_then(|n| rails.volts(n)).unwrap_or(3.3f64).abs().max(0.5);
                let amps = |amount: Amount| match amount {
                    Amount::Amps(amps) => amps * share,
                    Amount::Watts(watts) => watts * share / volts,
                };
                if let Does::Load { normal, most, .. } = &mut b.elements[*i].does {
                    (*normal, *most) = (amps(t.normal), amps(t.most).max(amps(t.normal)));
                }
            }
            missing.extend(t.net.clone().filter(|_| own.is_empty()));
        }
        let mut says = format!("a load of {text}, as its field Load says");
        if !missing.is_empty() {
            says += &format!(", but it takes nothing from {}", missing.join(", "));
        }
        b.say(part, if missing.is_empty() { Grade::Value } else { Grade::Guess }, says);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_people_write() {
        use Amount::{Amps, Watts};
        let one = |net: Option<&str>, normal, most| Told { net: net.map(str::to_owned), normal, most };
        assert_eq!(read("2A"), Some(vec![one(None, Amps(2.0), Amps(2.0))]));
        assert_eq!(read("5W 12W"), Some(vec![one(None, Watts(5.0), Watts(12.0))]));
        let two = vec![one(Some("+1V0"), Amps(3.0), Amps(3.0)), one(Some("1V8"), Amps(0.4), Amps(1.0))];
        assert_eq!(read("+1V0=3A, 1V8=400mA 1A"), Some(two));
        assert_eq!(read("much"), None);
        assert_eq!(read(""), None);
    }
}
