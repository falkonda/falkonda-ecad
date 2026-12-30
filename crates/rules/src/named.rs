//! Parts of conditions that only ask what nets are called, answered from a table.
//!
//! Boards from other programs name hundreds of nets in one rule, two for each pair, and every two tracks near each other ask it.

use crate::expr::{Expr, Field, Op, Subject};
use crate::pattern::{matches_ignoring_case, same_ignoring_case};
use ecad_board::NetId;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

/// Not worked out yet.
const OPEN: u8 = 2;

/// Such a part, with the nets sorted by which of its names fit them.
#[derive(Debug)]
pub struct Named {
    pub(crate) expr: Expr,
    test: Test,
    /// By net.
    groups: Vec<u32>,
    /// The names that fit the nets of each group. None fits those of the first one.
    fitting: Vec<Vec<u32>>,
    /// For each two groups.
    answers: Vec<AtomicU8>,
    asks: [bool; 2],
}

impl PartialEq for Named {
    fn eq(&self, other: &Named) -> bool {
        self.expr == other.expr
    }
}

#[derive(Debug)]
enum Test {
    Is { of_b: bool, name: u32, wanted: bool },
    Not(Box<Test>),
    Both(Box<[Test; 2]>),
    Either(Box<[Test; 2]>),
}

impl Test {
    /// `None` if it asks for anything else.
    fn of<'e>(e: &'e Expr, names: &mut HashMap<(&'e str, bool), u32>) -> Option<Test> {
        match e {
            Expr::Not(x) => Some(Test::Not(Test::of(x, names)?.into())),
            Expr::Binary(op @ (Op::And | Op::Or), sides) => {
                let both = Box::new([Test::of(&sides.0, names)?, Test::of(&sides.1, names)?]);
                Some(if *op == Op::And { Test::Both(both) } else { Test::Either(both) })
            }
            Expr::Binary(op @ (Op::Equal | Op::NotEqual), sides) => {
                let (Expr::Field(place, Field::NetName), Expr::Text { text, pattern }) = &**sides else { return None };
                if place.up > 0 || place.subject == Subject::Pair {
                    return None;
                }
                let new = names.len() as u32;
                let name = *names.entry((text, *pattern)).or_insert(new);
                Some(Test::Is { of_b: place.subject == Subject::B, name, wanted: *op == Op::Equal })
            }
            _ => None,
        }
    }

    fn holds(&self, fitting: [&[u32]; 2]) -> bool {
        match self {
            Test::Is { of_b, name, wanted } => fitting[usize::from(*of_b)].contains(name) == *wanted,
            Test::Not(x) => !x.holds(fitting),
            Test::Both(both) => both.iter().all(|t| t.holds(fitting)),
            Test::Either(both) => both.iter().any(|t| t.holds(fitting)),
        }
    }
}

impl Named {
    fn new(expr: &Expr, nets: &[String]) -> Option<Named> {
        let mut names = HashMap::new();
        let test = Test::of(expr, &mut names)?;
        let mut plain: HashMap<String, Vec<u32>> = HashMap::new();
        let mut others = Vec::new();
        for (&(text, pattern), &i) in &names {
            if pattern || !text.is_ascii() { others.push((text, pattern, i)) } else { plain.entry(text.to_ascii_lowercase()).or_default().push(i) }
        }
        let mut fitting = vec![Vec::new()];
        let mut known = HashMap::from([(Vec::new(), 0)]);
        let group = |net: &String| {
            let is_met = |&&(text, pattern, _): &&(&str, bool, u32)| if pattern { matches_ignoring_case(text, net) } else { same_ignoring_case(net, text) };
            let mut fits: Vec<u32> = others.iter().filter(is_met).map(|o| o.2).collect();
            fits.extend(plain.get(&net.to_ascii_lowercase()).into_iter().flatten());
            fits.sort_unstable();
            *known.entry(fits).or_insert_with_key(|fits| {
                fitting.push(fits.clone());
                fitting.len() as u32 - 1
            })
        };
        let groups = nets.iter().map(group).collect();
        let answers = (0..fitting.len() * fitting.len()).map(|_| AtomicU8::new(OPEN)).collect();
        let asks = [Subject::A, Subject::B].map(|s| expr.any(|e| e.place().is_some_and(|p| p.subject == s)));
        Some(Named { expr: expr.clone(), test, groups, fitting, answers, asks })
    }

    fn answer(&self, a: usize, b: usize) -> bool {
        let slot = &self.answers[a * self.fitting.len() + b];
        match slot.load(Ordering::Relaxed) {
            OPEN => {
                let holds = self.test.holds([&self.fitting[a], &self.fitting[b]]);
                slot.store(u8::from(holds), Ordering::Relaxed);
                holds
            }
            known => known == 1,
        }
    }

    /// Whether it holds for two nets. `None` if one that it asks for is missing or new.
    pub(crate) fn holds(&self, a: Option<NetId>, b: Option<NetId>) -> Option<bool> {
        let group = |net: Option<NetId>, is_asked: bool| match net.and_then(|n| self.groups.get(n.0 as usize)) {
            Some(&g) => Some(g as usize),
            None => (!is_asked).then_some(0),
        };
        Some(self.answer(group(a, self.asks[0])?, group(b, self.asks[1])?))
    }

    /// How it sees a net next to others: which of them it holds for, with the net as `A` and as `B`. Those that it does not
    /// name come as [`NetId::NONE`]. `but` is left out.
    pub(crate) fn meets(&self, net: NetId, but: Option<NetId>, out: &mut Vec<(NetId, [bool; 2])>) {
        let Some(&own) = self.groups.get(net.0 as usize) else { return };
        let with: Vec<[bool; 2]> = (0..self.fitting.len()).map(|g| [self.answer(own as usize, g), self.answer(g, own as usize)]).collect();
        if with[0] != [false; 2] {
            out.push((NetId::NONE, with[0]));
        }
        if with.iter().all(|w| *w == with[0]) {
            return;
        }
        let others = self.groups.iter().enumerate().map(|(n, &g)| (NetId(n as u32), with[g as usize]));
        out.extend(others.filter(|&(n, w)| w != with[0] && n != NetId::NONE && n != net && Some(n) != but));
    }
}

/// Puts tables in place of the parts that only ask for names of nets.
pub(crate) fn look_up(e: &mut Expr, nets: &[String]) {
    if let Some(named) = Named::new(e, nets) {
        *e = Expr::Named(Arc::new(named));
        return;
    }
    match e {
        Expr::Not(x) => look_up(x, nets),
        Expr::Binary(Op::And | Op::Or, sides) => {
            look_up(&mut sides.0, nets);
            look_up(&mut sides.1, nets);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::expr::Units;

    #[test]
    fn a_table_says_what_the_condition_says() {
        let nets = ["", "D1_P", "D1_N", "d2_p", "D2_N", "CLK", "GND"].map(str::to_owned);
        let text = "(A.NetName == 'D1_P' && B.NetName == 'D1_N') || (A.NetName == 'D2_P' && B.NetName == 'D2_N') || !(A.NetName != 'clk') && B.NetName != 'G*'";
        let mut e = Expr::parse(text, Units::Wanted).unwrap();
        look_up(&mut e, &nets);
        let Expr::Named(named) = &e else { panic!("{e:?}") };
        let id = |n: usize| Some(NetId(n as u32));
        for a in 0..nets.len() {
            for b in 0..nets.len() {
                // `||` binds tighter than `&&`.
                let wanted = (matches!((a, b), (1, 2) | (3, 4)) || a == 5) && b != 6;
                assert_eq!(named.holds(id(a), id(b)), Some(wanted), "{a} {b}");
                assert_eq!(named.holds(id(a), id(b)), Some(wanted), "{a} {b} again");
            }
        }
        assert_eq!([named.holds(id(1), None), named.holds(id(7), id(1))], [None; 2]);
        let meets = |n: u32, but| {
            let mut out = Vec::new();
            named.meets(NetId(n), but, &mut out);
            out.iter().map(|m| m.0.0).collect::<Vec<u32>>()
        };
        // Next to all others the nets of a pair are like any net.
        assert_eq!([meets(1, id(2)), meets(4, id(3)), meets(0, None)], [vec![5], vec![5], vec![5]]);
        assert_eq!(meets(1, None), [2, 5]);
    }

    #[test]
    fn what_asks_for_more_stays() {
        let mut e = Expr::parse("A.Type == 'Via' && (A.NetName == 'X' || B.NetName == 'Y') && A.NetName == B.NetName", Units::Wanted).unwrap();
        look_up(&mut e, &["X".to_owned()]);
        let mut tables = 0;
        e.walk(&mut |e| tables += u32::from(matches!(e, Expr::Named(_))));
        assert_eq!(tables, 1);
    }
}
