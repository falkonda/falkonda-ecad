//! What a signal goes to. That tells more than the name of the pin it comes from: `PA01_SWCLK` can
//! send the clock of a programmer, and here it may drive a loudspeaker.

use crate::Finder;
use crate::words::Words;
use ecad_board::NetId;
use ecad_roles::{Kind, NetKind};

/// Loudspeakers, microphones, motors and lamps, by the letters of the part.
const DOERS: [&str; 14] =
    ["LS", "SPK", "SPKR", "BZ", "BZR", "BUZ", "BUZZER", "MK", "MIC", "M", "MOT", "MOTOR", "LA", "LAMP"];
const DOER_NAMES: [&str; 5] = ["SPEAKER", "BUZZER", "EARPHONE", "HEADPHONE", "MICROPHONE"];

impl Finder<'_> {
    /// Whether these nets, which carry one signal, join one chip only with things that are slow for a
    /// person: lamps, buttons, relays, loudspeakers, motors.
    pub(crate) fn only_does_something(&self, line: &[NetId]) -> bool {
        let is_steady = |net| matches!(self.roles.kind(net), NetKind::Ground | NetKind::Supply);
        let is_coil = |p: &ecad_roles::Pad| {
            let is_named = |name: &str| matches!(name, "A1" | "A2") || name.contains("COIL");
            is_named(&p.function.to_uppercase()) || is_named(&p.number.to_uppercase())
        };
        let mut chip = None;
        let mut does = false;
        for r in line.iter().flat_map(|&n| self.pads(n)) {
            let part = self.roles.part(*r);
            let is_doer = || {
                let reference = part.reference.to_uppercase();
                let letters = reference.trim_end_matches(|c: char| !c.is_ascii_alphabetic());
                let about = self.board.footprints[r.part as usize].lib_id.to_uppercase();
                // One with a supply of its own takes orders, as those of a digital microphone.
                let is_fed = part.pads.iter().any(|p| self.roles.kind(p.net) == NetKind::Supply);
                let is_named = DOERS.contains(&letters) || DOER_NAMES.iter().any(|n| about.contains(n));
                is_named && !(is_fed && part.pads.len() > 2)
            };
            match part.kind {
                // A button to ground or to a supply. Others lead signals on, as contacts of relays do.
                Kind::Switch if part.pads.iter().all(|p| p.net == NetId::NONE || line.contains(&p.net) || is_steady(p.net)) => {
                    does = true;
                }
                Kind::Relay if is_coil(self.roles.pad(*r)) => does = true,
                // Lamps with a chip inside are told their colours by quick signals.
                Kind::Led => {
                    let has_input = |p: &ecad_roles::Pad| {
                        Words::of(&p.function).any(&["DI", "DIN", "CI", "CKI", "CLK", "SDI", "IN", "DATA"])
                    };
                    if part.pads.iter().any(has_input) {
                        return false;
                    }
                    does = true;
                }
                k if k.is_passive() || matches!(k, Kind::Jumper | Kind::NetTie | Kind::TestPoint) => {}
                _ if is_doer() => does = true,
                Kind::Chip if chip.is_none_or(|c| c == r.part) => chip = Some(r.part),
                _ => return false,
            }
        }
        does && chip.is_some()
    }

    /// Whether the pin of a chip that a net is at says something else than the pin of the same chip that
    /// the other line of the pair is at, such as `SWCLK` and `SWDIO`. Then neither name is about the pair.
    pub(crate) fn pins_disagree(&self, chip: u32, net: NetId, partner: NetId) -> bool {
        let bus = |net: NetId| {
            let mut pads = self.pads(net).iter().filter(|r| r.part == chip);
            pads.next().map(|r| {
                let words = Words::of(&self.roles.pad(*r).function);
                (words.is_empty(), crate::find::pin_pair(&words))
            })
        };
        match (bus(net), bus(partner)) {
            (Some((false, a)), Some((false, b))) => a != b,
            _ => false,
        }
    }
}
