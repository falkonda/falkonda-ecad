//! All boards of a product with their plugs joined: which wires there are, and which nets become one.

use crate::file::{By, End, Link, Product};
use crate::meet::{Fit, fit};
use crate::member::{Member, Net, Part, Pin, Sort};
use std::collections::BTreeMap;
use std::sync::Arc;

/// A net of one of the boards: the place of the board in the product, and of the net on it.
pub type At = (usize, usize);

/// A pin of one plug with the pin of the other one that it is joined to.
#[derive(Clone, PartialEq, Debug)]
pub struct Wire {
    pub numbers: [String; 2],
    /// Places in [`Part::pins`]. `None` if a plug has no such pin.
    pub pins: [Option<usize>; 2],
}

/// What a link really is.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    /// The board and the part of both ends, once both are there.
    pub ends: Option<[(usize, usize); 2]>,
    pub wires: Vec<Wire>,
    /// How one plug sits in the other, if there is no cable and both are on their boards.
    pub fit: Option<Fit>,
    /// Why it joins nothing.
    pub trouble: Option<String>,
}

pub struct Whole<'a> {
    pub product: &'a Product,
    /// In the order of the boards of the product. `None` for one that could not be read.
    pub members: Vec<Option<Arc<Member>>>,
    /// In the order of the links of the product.
    pub links: Vec<Seen>,
    /// Nets of several boards that are one, at least two in each.
    pub nets: Vec<Vec<At>>,
    of: BTreeMap<At, usize>,
}

/// Pins with the same number, first those of the first plug, then what the second has more.
pub fn by_number(a: &Part, b: &Part) -> Vec<[String; 2]> {
    let both = a.contacts().filter(|(_, p)| b.pin(&p.number).is_some());
    both.map(|(_, p)| [p.number.clone(), p.number.clone()]).collect()
}

impl<'a> Whole<'a> {
    pub fn new(product: &'a Product, members: Vec<Option<Arc<Member>>>) -> Whole<'a> {
        let mut out = Whole { product, members, links: Vec::new(), nets: Vec::new(), of: BTreeMap::new() };
        out.links = product.links.iter().map(|l| out.see(l)).collect();
        out.join();
        out
    }

    pub fn member(&self, board: usize) -> Option<&Member> {
        self.members.get(board)?.as_deref()
    }

    pub fn name(&self, board: usize) -> &str {
        &self.product.boards[board].name
    }

    pub fn net(&self, at: At) -> Option<&Net> {
        self.member(at.0)?.nets.get(at.1)
    }

    /// The plug at an end, with the place of its board.
    pub fn plug(&self, end: &End) -> Result<(usize, usize), String> {
        let board = self.product.place_of(&end.board).ok_or(format!("there is no board {}", end.board))?;
        let member = self.member(board).ok_or(format!("{} can't be read", end.board))?;
        let part = member.part(&end.plug).ok_or(format!("{} has no {}", end.board, end.plug))?;
        Ok((board, part))
    }

    pub fn part(&self, at: (usize, usize)) -> Option<&Part> {
        self.member(at.0)?.parts.get(at.1)
    }

    /// What a link would be, whether it is in the product or not.
    pub fn see(&self, link: &Link) -> Seen {
        let ends = self.plug(&link.ends[0]).and_then(|a| Ok([a, self.plug(&link.ends[1])?]));
        let ends = match ends {
            Ok(ends) => ends,
            Err(why) => return Seen { trouble: Some(why), ..Seen::default() },
        };
        let [Some(a), Some(b)] = ends.map(|e| self.part(e)) else { return Seen::default() };
        let fit = match (link.by, &a.stands, &b.stands) {
            (By::Plugged, Some(a), Some(b)) => Some(fit(a, b)),
            _ => None,
        };
        // Where pins touch counts more than their numbers, but what a person said counts most.
        let touching = fit.as_ref().and_then(Fit::meeting).map(|m| m.pairs.clone());
        let pairs = link.pins.clone().or(touching).unwrap_or_else(|| by_number(a, b));
        let wires = pairs.into_iter().map(|numbers| Wire { pins: [a.pin(&numbers[0]), b.pin(&numbers[1])], numbers });
        let mut wires: Vec<Wire> = wires.collect();
        wires.sort_by(|a, b| ecad_schematic::natural_order(&a.numbers[0], &b.numbers[0]));
        Seen { ends: Some(ends), wires, fit, trouble: None }
    }

    /// The nets at both ends of a wire. A net that leads to nothing but the plug counts, too.
    pub fn nets_of(&self, seen: &Seen, wire: &Wire) -> [Option<At>; 2] {
        let Some(ends) = seen.ends else { return [None; 2] };
        [0, 1].map(|i| {
            let (board, part) = ends[i];
            Some((board, self.part((board, part))?.pins[wire.pins[i]?].net?))
        })
    }

    /// `3V3 of Main`.
    pub fn says(&self, at: At) -> String {
        format!("{} of {}", self.title(at), self.name(at.0))
    }

    /// The name of a net, or a pin on it if nobody gave it one.
    pub fn title(&self, at: At) -> String {
        self.net(at).and_then(Net::title).unwrap_or_else(|| self.by_pin(at))
    }

    /// A net that nobody named goes by a pin of a chip on it.
    pub(crate) fn by_pin(&self, at: At) -> String {
        let (Some(member), Some(net)) = (self.member(at.0), self.net(at)) else { return String::new() };
        let on: Vec<(&Part, &Pin)> = net.pins.iter().map(|&(p, i)| (&member.parts[p], &member.parts[p].pins[i])).collect();
        let Some((part, pin)) = on.iter().find(|(p, _)| p.sort == Sort::Chip).or(on.first()) else { return net.name.clone() };
        let name = if pin.name.is_empty() { &pin.number } else { &pin.name };
        format!("{} pin {}", part.reference, ecad_sexpr::markup::unescape(name))
    }

    fn join(&mut self) {
        let mut groups: Vec<Vec<At>> = Vec::new();
        let mut of: BTreeMap<At, usize> = BTreeMap::new();
        for seen in &self.links {
            for wire in &seen.wires {
                let [Some(a), Some(b)] = self.nets_of(seen, wire) else { continue };
                match [of.get(&a).copied(), of.get(&b).copied()] {
                    [Some(x), Some(y)] if x == y => {}
                    [Some(x), Some(y)] => {
                        let moved = std::mem::take(&mut groups[y]);
                        of.extend(moved.iter().map(|n| (*n, x)));
                        groups[x].extend(moved);
                    }
                    [Some(x), None] => {
                        groups[x].push(b);
                        of.insert(b, x);
                    }
                    [None, Some(y)] => {
                        groups[y].push(a);
                        of.insert(a, y);
                    }
                    [None, None] => {
                        of.insert(a, groups.len());
                        of.insert(b, groups.len());
                        groups.push(if a == b { vec![a] } else { vec![a, b] });
                    }
                }
            }
        }
        self.nets = groups;
        self.of = of;
    }

    /// The nets of all boards that are one with this one, itself among them.
    pub fn one_with(&self, at: At) -> Vec<At> {
        self.of.get(&at).map_or(vec![at], |g| self.nets[*g].clone())
    }

    /// Whether a plug is joined to another one.
    pub fn is_joined(&self, board: usize, reference: &str) -> bool {
        self.product.links.iter().zip(&self.links).any(|(l, s)| {
            s.ends.is_some() && l.ends.iter().any(|e| e.board == self.name(board) && e.plug == reference)
        })
    }

    /// The nets with this name, on one board or on all, without regard to capitals and sheets.
    pub fn find(&self, name: &str, board: Option<usize>) -> Vec<At> {
        let wanted = name.rsplit('/').next().unwrap_or(name).to_uppercase();
        let mut out = Vec::new();
        for (b, member) in self.members.iter().enumerate() {
            let Some(member) = member.as_deref().filter(|_| board.is_none_or(|w| w == b)) else { continue };
            let is_it = |n: &Net| n.name.eq_ignore_ascii_case(name) || n.own_name().is_some_and(|o| o == wanted);
            out.extend(member.nets.iter().enumerate().filter(|(_, n)| is_it(n)).map(|(i, _)| (b, i)));
        }
        out
    }
}
