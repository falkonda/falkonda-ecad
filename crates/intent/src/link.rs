//! Pairs that one chip sends side by side with a clock of their own, as quick converters do.

use crate::{Bus, Finder, Net};
use ecad_board::NetId;
use std::collections::BTreeMap;

/// Pairs from one chip to an FPGA, which reads them with the clock that comes along.
#[derive(Clone, PartialEq, Debug)]
pub struct Link {
    /// The chip that sends, by its place among the parts.
    pub from: u32,
    /// The FPGA.
    pub to: u32,
    /// Both nets of each pair, those of the clocks first.
    pub nets: Vec<NetId>,
}

impl Finder<'_> {
    pub(crate) fn links(&self, nets: &[Net]) -> Vec<Link> {
        /// One pair beside a clock is as likely something else.
        const LANES: usize = 2;
        let mut found: BTreeMap<(u32, u32), [Vec<NetId>; 2]> = BTreeMap::new();
        for (net, it) in (0..).map(NetId).zip(nets) {
            let Some(other) = it.partner.filter(|_| it.is_positive && matches!(it.bus, Bus::Lvds | Bus::ClockPair)) else {
                continue;
            };
            let [a, b] = self.chips(net)[..] else { continue };
            let Some(to) = self.fpga_at(net, other) else { continue };
            let sorted = found.entry((if to == a { b } else { a }, to)).or_default();
            sorted[usize::from(it.bus == Bus::Lvds)].extend([net, other]);
        }
        let whole = found.into_iter().filter(|(_, [clocks, lanes])| !clocks.is_empty() && lanes.len() >= 2 * LANES);
        whole.map(|((from, to), all)| Link { from, to, nets: all.concat() }).collect()
    }
}
