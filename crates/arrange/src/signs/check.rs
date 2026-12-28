//! Words that somebody typed on the board and that stand at the wrong pin: a "+" beside a ground test
//! point, "5V" beside one with 3.3 V.

use super::{Reader, Sign, is_for_people, sign};
use crate::labels::GAP;
use crate::loose::{Label, Piece, PinRooms, around, from_pin, is_seen, is_sign, pad_room, pin_rooms, side_of, Taken};
use crate::state::middle;
use ecad_board::{Board, Edit, EditError, Footprint, NetId, Text};
use ecad_geom::{Angle, MM, Nm, Rect};
use ecad_roles::{Kind, NetKind, Roles};
use ecad_sexpr::NodeId;
use std::collections::HashSet;

/// A word that is read for this pin, in millimetres from it.
const READ: f64 = 4.0;
/// The pin that it means is not further away.
const MEANT: f64 = 9.0;
const CLEAR: f64 = 0.1;

/// A word at the wrong pin.
#[derive(Clone, Debug, PartialEq)]
pub struct Stray {
    pub text: NodeId,
    pub word: String,
    /// The part and the pin that people read it for.
    pub at: [NodeId; 2],
    /// Those that it means, if there are any near it.
    pub means: Option<[NodeId; 2]>,
    /// It is a plus or a minus.
    pub is_sign: bool,
}

struct Pin {
    part: NodeId,
    pad: NodeId,
    net: NetId,
    rooms: [Vec<Rect>; 2],
    /// The word for it, and only for pins where people connect something.
    word: Option<String>,
    is_for_people: bool,
}

fn plain(word: &str) -> String {
    match word.trim() {
        "\u{2212}" | "\u{2013}" => "-".into(),
        "+" => "+".into(),
        w => w.trim_start_matches('+').to_uppercase(),
    }
}

/// Finds words at the wrong pin. Only those that name another pin nearby, and signs for plus at a ground or for
/// minus at a supply.
pub fn strays(board: &Board, roles: &Roles) -> Vec<Stray> {
    let texts = board.texts.iter().filter(|t| t.visible && side_of(t.layer).is_some());
    let texts: Vec<_> = texts.filter(|t| (1..=12).contains(&t.text.trim().len())).collect();
    if texts.is_empty() {
        return Vec::new();
    }
    let reader = Reader { board, roles };
    let mut pins: Vec<Pin> = Vec::new();
    for (i, f) in board.footprints.iter().enumerate() {
        let is_for_people = is_for_people(f, roles.parts[i].kind);
        let words = if is_for_people { sign(board, &reader, i) } else { None };
        let on = [0, 1].map(|side| PinRooms::new(f, side));
        for (k, p) in f.pads.iter().enumerate() {
            // Several pads of one net are one pin for people.
            let same = |n: &NodeId| f.pads.iter().any(|o| o.node == *n && o.net == p.net);
            let word = words.as_ref().and_then(|s| {
                let own = s.pins.iter().find(|w| w.0 == p.node || same(&w.0)).map(|w| &w.1);
                own.or(s.title.as_ref().filter(|_| roles.parts[i].kind == Kind::TestPoint)).map(|w| plain(w))
            });
            let rooms = [0, 1].map(|side| if is_seen(p, side) { on[side].of(k) } else { vec![Rect::EMPTY] });
            pins.push(Pin { part: f.node, pad: p.node, net: p.net, rooms, word, is_for_people });
        }
    }
    let kind = |p: &Pin| roles.nets[p.net.0 as usize].kind;
    let mut out = Vec::new();
    for t in texts {
        let side = side_of(t.layer).unwrap_or(0);
        let room = around(t);
        let away = |p: &Pin| if p.rooms[side][0].is_empty() { f64::INFINITY } else { from_pin(&room, &p.rooms[side]) };
        let nearest = |all: &mut dyn Iterator<Item = &Pin>| -> Option<(f64, usize)> {
            all.map(|p| (away(p), pins.iter().position(|o| o.pad == p.pad).unwrap_or(0))).min_by(|a, b| a.0.total_cmp(&b.0))
        };
        let Some((near, read)) = nearest(&mut pins.iter().filter(|p| p.is_for_people)).filter(|n| n.0 <= READ) else { continue };
        let is_sign = is_sign(&t.text);
        // A plus at a capacitor is that of the capacitor.
        if nearest(&mut pins.iter()).is_some_and(|n| n.0 < near) && is_sign {
            continue;
        }
        let (word, read) = (plain(&t.text), &pins[read]);
        if read.word.as_ref() == Some(&word) || crate::loose::names_net(&t.text, &board.nets[read.net.0 as usize]) {
            continue;
        }
        // The plus of a battery is right at a test point of the battery too.
        if pins.iter().any(|p| p.net == read.net && p.word.as_ref() == Some(&word) && away(p) <= MEANT) {
            continue;
        }
        let means = nearest(&mut pins.iter().filter(|p| p.word.as_ref() == Some(&word) && p.net != read.net));
        let means = means.filter(|m| m.0 <= MEANT && m.0 > near + CLEAR).map(|m| [pins[m.1].part, pins[m.1].pad]);
        let is_false = match word.as_str() {
            // The net itself may have no name, as behind a fuse, but the plug says which pin is which.
            "+" if read.word.as_deref() == Some("-") => true,
            "-" if read.word.as_deref() == Some("+") => true,
            "+" => kind(read) == NetKind::Ground,
            "-" => kind(read) == NetKind::Supply,
            _ => false,
        };
        // What names a pin on the other side of the same part may still be above it on purpose.
        if is_false || means.is_some_and(|m| m[0] != read.part) {
            out.push(Stray { text: t.node, word: t.text.trim().to_owned(), at: [read.part, read.pad], means, is_sign });
        }
    }
    out
}

/// The plus and minus signs that are printed anywhere on the board.
fn printed_signs(board: &Board) -> Vec<&Text> {
    let is_shown = |t: &&Text| t.visible && side_of(t.layer).is_some() && is_sign(&t.text);
    let mut shown: Vec<&Text> = board.texts.iter().chain(board.footprints.iter().flat_map(|f| &f.texts)).filter(is_shown).collect();
    shown.retain(|t| ["+", "-"].contains(&plain(&t.text).as_str()));
    shown
}

/// Which of the two pins of a connector have their sign, that stands nearer to them than to the other one.
fn marked(shown: &[&Text], f: &Footprint, own: &Sign) -> [bool; 2] {
    let away = |t: &Text, pad: NodeId| {
        let side = side_of(t.layer).unwrap_or(0);
        let rooms = pin_rooms(f, pad, side);
        if rooms[0].is_empty() { f64::INFINITY } else { from_pin(&around(t), &rooms) }
    };
    [0, 1].map(|i| {
        let ((pad, word), other) = (&own.pins[i], own.pins[1 - i].0);
        shown.iter().any(|t| plain(&t.text) == *word && away(t, *pad) <= READ && away(t, *pad) < away(t, other))
    })
}

/// Takes connectors out that have a sign at one of their pins, also if it is nearer to a lamp beside them.
pub(super) fn without_marked(board: &Board, signs: &mut Vec<Sign>) {
    let shown = printed_signs(board);
    signs.retain(|s| !s.is_polar || s.pins.len() != 2 || {
        board.footprints.iter().find(|f| f.node == s.part).is_none_or(|f| marked(&shown, f, s) == [false; 2])
    });
}

/// Connectors where only one of plus and minus is printed, with the sign that is missing.
pub fn half_marked(board: &Board, roles: &Roles) -> Vec<Sign> {
    let reader = Reader { board, roles };
    let shown = printed_signs(board);
    if shown.is_empty() {
        return Vec::new();
    }
    let all = board.footprints.iter().enumerate().filter(|(i, _)| matches!(roles.parts[*i].kind, Kind::Connector | Kind::Battery));
    all.filter_map(|(i, f)| {
        let mut own = sign(board, &reader, i).filter(|s| s.is_polar && s.pins.len() == 2)?;
        let marked = marked(&shown, f, &own);
        if marked[0] == marked[1] {
            return None;
        }
        own.pins.remove(usize::from(marked[1]));
        own.title = None;
        Some(own)
    }).collect()
}

/// Moves such a word to the pin that it means. Gives whether there is a place for it.
pub fn straighten(e: &mut Edit, stray: &Stray) -> Result<bool, EditError> {
    let Some([part, pad]) = stray.means else { return Ok(false) };
    let board = e.refresh().clone();
    let (Some(t), Some(f)) = (board.texts.iter().find(|t| t.node == stray.text), board.footprints.iter().find(|f| f.node == part)) else { return Ok(false) };
    let side = side_of(t.layer).unwrap_or(0);
    let (room, pin) = (around(t), pad_room(f, pad, side));
    let (center, to) = (middle(&room), middle(&pin));
    // From where it is straight towards its pin, up to beside it.
    let far = center.distance(to).max(1.0);
    let beside = (f64::from(pin.size().0.max(pin.size().1) as Nm) / 2.0 + f64::from(GAP + MM)).min(far);
    let by = center - to;
    let wanted = to + ecad_geom::pt((f64::from(by.x) * beside / far) as Nm, (f64::from(by.y) * beside / far) as Nm);
    let piece = Piece { nodes: vec![t.node], side, room, text: Some(t.clone()) };
    let label = Label { piece, part, pad: Some(pad), away: beside / f64::from(MM), was_wrong: false };
    let mut taken = Taken::new(&board, &HashSet::from([t.node]), &HashSet::new());
    let place = label.best(&board, &taken, side, wanted, Angle(0.0)).1;
    let mut lost = Vec::new();
    label.put(e, &mut taken, center, side, place, &mut lost)?;
    let room = around(e.refresh().texts.iter().find(|n| n.node == t.node).unwrap_or(t));
    taken.things[side].pop();
    Ok(lost.is_empty() && taken.is_clear(&room, side))
}
