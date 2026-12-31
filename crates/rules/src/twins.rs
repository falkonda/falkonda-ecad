//! Pairs that rules tell of.
//!
//! KiCad knows the two lines of a pair by the ends of their names, `_P` and `_N`. Other programs keep a list of them, and what they
//! are called does not matter. Of that list, only rules are left in a board that came from there: each names two nets that may
//! be closer to each other than to others.

use crate::expr::{Expr, Field, Op, Subject};
use crate::netclass::Size;
use crate::{Kind, Rules};
use ecad_board::NetId;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// The names of two nets if an expression asks for just these, one for each item.
fn both<'e>(sides: &'e (Expr, Expr)) -> Option<[&'e str; 2]> {
    let name = |e: &'e Expr| match e {
        Expr::Binary(Op::Equal, sides) => match &**sides {
            (Expr::Field(place, Field::NetName), Expr::Text { text, pattern: false }) if place.up == 0 => Some((place.subject, text.as_str())),
            _ => None,
        },
        _ => None,
    };
    match (name(&sides.0)?, name(&sides.1)?) {
        ((Subject::A, a), (Subject::B, b)) | ((Subject::B, b), (Subject::A, a)) => Some([a, b]),
        _ => None,
    }
}

fn collect<'e>(e: &'e Expr, out: &mut Vec<[&'e str; 2]>) {
    match e {
        Expr::Binary(Op::And, sides) => match both(sides) {
            Some(names) => out.push(names),
            None => [&sides.0, &sides.1].into_iter().for_each(|s| collect(s, out)),
        },
        Expr::Binary(Op::Or, sides) => [&sides.0, &sides.1].into_iter().for_each(|s| collect(s, out)),
        Expr::Named(named) => collect(&named.expr, out),
        _ => {}
    }
}

impl Rules {
    /// Nets that rules name two by two, each only with that other one, to let them be as close to each other as to others or
    /// closer, or to say how far apart they lie side by side. `nets` are those of the board.
    pub fn named_pairs(&self, nets: &[String]) -> Vec<[NetId; 2]> {
        let numbers: HashMap<&str, u32> = nets.iter().zip(0..).map(|(n, i)| (n.as_str(), i)).collect();
        let mut others: BTreeMap<NetId, BTreeSet<NetId>> = BTreeMap::new();
        for rule in self.all().iter().filter(|r| r.is_custom()) {
            let Some(condition) = &rule.condition else { continue };
            let gap = rule.constraints.iter().find(|c| c.kind == Kind::Clearance).and_then(|c| c.range.min);
            let is_of_pairs = rule.constraints.iter().any(|c| c.kind == Kind::PairGap);
            let mut names = Vec::new();
            collect(condition, &mut names);
            for [a, b] in names {
                let (Some(&a), Some(&b)) = (numbers.get(a), numbers.get(b)) else { continue };
                let (a, b) = (NetId(a), NetId(b));
                let usual = [a, b].map(|n| self.net_class(n).get(Size::Clearance).unwrap_or(0));
                // Two that have to stay further apart have another reason to be named together.
                if a != b && (is_of_pairs || gap.is_some_and(|g| g <= usual[0].max(usual[1]))) {
                    others.entry(a).or_default().insert(b);
                    others.entry(b).or_default().insert(a);
                }
            }
        }
        let only = |n: &NetId| others.get(n).filter(|o| o.len() == 1).and_then(|o| o.first().copied());
        others.keys().filter_map(|a| only(a).filter(|b| a < b && only(b) == Some(*a)).map(|b| [*a, b])).collect()
    }
}
