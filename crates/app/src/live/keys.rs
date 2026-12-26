//! Keys of the keyboard that work the buttons of a running board, for as long as they are held.
//! Each button gets one by itself, by its name, and a person can choose another one.

use super::{Live, name_of};
use crate::app::App;
use crate::document::Document;
use crate::input::{Key, Mods};
use crate::theme;
use crate::ui::{Area, Side, Ui, id, text};
use ecad_bench::{Hand, Touch};

/// The least width of a key in the list, and what is left and right of its letters.
const CAP: f32 = 26.0;
const ROOM: f32 = 7.0;
/// Words that only say that something is a button, or what it hangs on.
const PLAIN: [&str; 24] = [
    "btn",
    "button",
    "key",
    "sw",
    "switch",
    "push",
    "tact",
    "tactile",
    "taster",
    "smd",
    "tht",
    "io",
    "gpio",
    "pin",
    "gnd",
    "vcc",
    "vdd",
    "vss",
    "net",
    "unconnected",
    "pad",
    "spst",
    "omron",
    "dip",
];
const WAYS: [(Key, &[&str]); 4] = [
    (Key::Up, &["up", "north"]),
    (Key::Down, &["down", "dn", "south"]),
    (Key::Left, &["left", "west"]),
    (Key::Right, &["right", "east"]),
];
/// For buttons without a name, in the order of the keyboard.
const ROW: &str = "asdfghjklqwertyuiopzxcvbnm";

/// The keys of the running board.
#[derive(Default)]
pub(super) struct Keys {
    /// By the places of the hands. Empty until they are given out.
    of: Vec<Option<Key>>,
    /// Those that a person chose, by the names of the buttons.
    pub chosen: Vec<(String, Key)>,
    /// The hands that are held down by keys.
    held: Vec<(usize, Key)>,
    /// The button that gets the next key that is pressed.
    asks: Option<usize>,
}

impl Keys {
    /// Another board, or none, is plugged in.
    pub fn clear(&mut self) {
        *self = Keys { chosen: std::mem::take(&mut self.chosen), ..Keys::default() };
    }

    pub fn of(&self, hand: usize) -> Option<Key> {
        self.of.get(hand).copied().flatten()
    }
}

/// What is written on a key.
pub(super) fn cap(key: Key) -> String {
    match key {
        Key::Letter(c) => c.to_uppercase().collect(),
        Key::Up => "↑".to_owned(),
        Key::Down => "↓".to_owned(),
        Key::Left => "←".to_owned(),
        Key::Right => "→".to_owned(),
        Key::PageUp => "Page up".to_owned(),
        Key::PageDown => "Page down".to_owned(),
        other => format!("{other:?}"),
    }
}

/// Words that say what a button is for, in lower case.
fn words_of(name: &str) -> Vec<String> {
    let words = name.split(|c: char| !c.is_alphabetic()).map(str::to_lowercase);
    words.filter(|w| !w.is_empty() && !PLAIN.contains(&w.as_str())).collect()
}

/// Gives each button a key: the arrows to those that are named so, a letter of its name to others.
fn give(buttons: &[Vec<String>], chosen: &[Option<Key>]) -> Vec<Option<Key>> {
    let mut out = chosen.to_vec();
    let mut take = |i: usize, key: Key| {
        if out[i].is_none() && !out.contains(&Some(key)) {
            out[i] = Some(key);
        }
    };
    let way = |word: &String| WAYS.iter().find(|w| w.1.contains(&word.as_str())).map(|w| w.0);
    // "Left" comes before "Left side".
    let mut by_length: Vec<usize> = (0..buttons.len()).collect();
    by_length.sort_by_key(|i| buttons[*i].len());
    for &i in &by_length {
        buttons[i].iter().filter_map(way).for_each(|key| take(i, key));
    }
    let letters = |c: char| c.is_ascii_lowercase().then_some(Key::Letter(c));
    for (i, words) in buttons.iter().enumerate() {
        words.iter().filter_map(|w| letters(w.chars().next()?)).for_each(|key| take(i, key));
    }
    for (i, words) in buttons.iter().enumerate() {
        words.iter().flat_map(|w| w.chars()).filter_map(letters).for_each(|key| take(i, key));
    }
    for i in 0..buttons.len() {
        ROW.chars().filter_map(letters).for_each(|key| take(i, key));
    }
    out
}

/// What a button is for: by its value, or else by the net that it pulls.
fn button_words(doc: &Document, hand: &Hand) -> Vec<String> {
    let Some(footprint) = hand.part.and_then(|p| doc.board.footprints.get(p as usize)) else {
        return Vec::new();
    };
    let own = words_of(footprint.value());
    // `SW_Push` and `B3F-1000` are kinds of buttons. A name has no numbers.
    let is_kind = footprint.value().chars().any(|c| c.is_ascii_digit() || c == '_');
    if !own.is_empty() && !is_kind {
        return own;
    }
    let nets = footprint.pads.iter().map(|p| super::short(doc.net_name(p.net)));
    // Names that KiCad makes up tell the pin of a part.
    let nets = nets.filter(|n| !n.starts_with("Net-(") && !n.contains('+'));
    nets.map(words_of).find(|w| !w.is_empty()).unwrap_or_default()
}

/// Whether a key can work a button. The others keep what they do in the window.
fn is_free(key: Key) -> bool {
    use Key::{Down, End, Enter, Left, Letter, PageDown, PageUp, Right, Space, Up};
    matches!(key, Letter(_) | Up | Down | Left | Right | Space | Enter | PageUp | PageDown | End)
}

impl Live {
    /// Gives out the keys once the board is plugged in.
    pub(super) fn give_keys(&mut self, doc: &Document) {
        let hands = &self.shown.hands;
        if self.keys.of.len() == hands.len() {
            return;
        }
        let is_button = |h: &&Hand| h.touch == Touch::Button;
        let chosen = |h: &Hand| {
            let name = name_of(doc, h);
            self.keys.chosen.iter().find(|c| c.0 == name).map(|c| c.1)
        };
        let words: Vec<_> = hands.iter().filter(is_button).map(|h| button_words(doc, h)).collect();
        let chosen: Vec<_> = hands.iter().filter(is_button).map(chosen).collect();
        let mut keys = give(&words, &chosen).into_iter();
        let one = |h: &Hand| (h.touch == Touch::Button).then(|| keys.next().flatten()).flatten();
        self.keys.of = hands.iter().map(one).collect();
    }

    /// A key goes down. Tells whether it was for the board.
    fn key_down(&mut self, doc: &Document, key: Key) -> bool {
        if let Some(hand) = self.keys.asks {
            if key != Key::Escape && !is_free(key) {
                return false;
            }
            self.keys.asks = None;
            if key != Key::Escape {
                self.choose_key(doc, hand, key);
            }
            return true;
        }
        let Some(hand) = self.keys.of.iter().position(|k| *k == Some(key)) else { return false };
        // A key that is held comes again and again.
        if !self.keys.held.iter().any(|h| h.0 == hand) {
            self.keys.held.push((hand, key));
            self.set(doc, hand, 1.0);
        }
        true
    }

    fn key_up(&mut self, doc: &Document, is_it: impl Fn(Key) -> bool) {
        let held = std::mem::take(&mut self.keys.held);
        for (hand, key) in held {
            if is_it(key) {
                self.set(doc, hand, 0.0);
            } else {
                self.keys.held.push((hand, key));
            }
        }
    }

    /// Gives a button this key. The one that had it gets the old one of this button.
    fn choose_key(&mut self, doc: &Document, hand: usize, key: Key) {
        let old = self.keys.of(hand);
        let other = self.keys.of.iter().position(|k| *k == Some(key)).filter(|o| *o != hand);
        for (hand, key) in [(Some(hand), Some(key)), (other, old)] {
            let Some(own) = hand.and_then(|h| self.shown.hands.get(h)) else { continue };
            let name = name_of(doc, own);
            self.keys.chosen.retain(|c| c.0 != name);
            self.keys.chosen.extend(key.map(|k| (name, k)));
            self.keys.of[hand.unwrap_or(0)] = key;
        }
    }

    /// The key of a button, at the right end of an area. A click asks for another one. Gives the width.
    pub(super) fn show_key(&mut self, ui: &mut Ui, doc: &Document, area: Area, hand: usize) -> f32 {
        let asks = self.keys.asks == Some(hand);
        let words = match self.keys.of(hand) {
            _ if asks => "Press a key".to_owned(),
            Some(key) => cap(key),
            None => "Key".to_owned(),
        };
        let style = text(theme::SMALL, if asks { theme::INK } else { theme::TEXT }).medium();
        let w = (ui.width(&words, style) + 2.0 * ROOM).max(CAP);
        let place = Area { x: area.right() - w, w, ..area }.inset(0.0, 2.0);
        self.mark(ui, format!("key {}", name_of(doc, &self.shown.hands[hand])), place);
        let r = ui.sense(id(("live key", hand)), place);
        let fill = if asks { theme::TEXT } else { theme::FIELD };
        let edge = if r.hovered { theme::TEXT } else { theme::CONTROL };
        ui.frame(place, theme::SMALL_RADIUS, fill, edge);
        ui.text(place, Side::Center, &words, style);
        if r.clicked {
            self.keys.asks = (!asks).then_some(hand);
        }
        w
    }
}

impl App {
    /// A key that works a button of the running board. Tells whether it was one.
    pub(crate) fn live_key(&mut self, key: Key, mods: Mods) -> bool {
        if !self.shows_live() || mods != Mods::default() {
            return false;
        }
        self.doc.as_ref().is_some_and(|doc| self.live.key_down(doc, key))
    }

    pub(crate) fn live_key_up(&mut self, key: Key) {
        if let Some(doc) = &self.doc {
            self.live.key_up(doc, |k| k == key);
        }
    }

    /// The window no longer hears when keys are let go.
    pub(crate) fn let_go_of_keys(&mut self) {
        if let Some(doc) = &self.doc {
            self.live.key_up(doc, |_| true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(names: &[&str]) -> String {
        let words: Vec<_> = names.iter().map(|n| words_of(n)).collect();
        let given = give(&words, &vec![None; names.len()]);
        given.into_iter().map(|k| k.map_or("-".to_owned(), cap)).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn buttons_get_the_keys_of_their_names() {
        let doom = [
            "Up",
            "Down",
            "Left",
            "Right",
            "Use",
            "Fire",
            "Left side",
            "Right side",
            "Menu",
            "Map",
        ];
        assert_eq!(keys(&doom), "↑ ↓ ← → U F L R M A");
        // The one that is only "Left" gets the arrow, wherever it stands.
        assert_eq!(keys(&["Left side", "Left"]), "L ←");
        assert_eq!(keys(&["BTN_UP", "KEY_SELECT", "/RESET", "BOOT"]), "↑ S R B");
        assert_eq!(keys(&["SW1", "SW2", "Start"]), "A D S");
    }

    #[test]
    fn a_chosen_key_stays() {
        let words = vec![words_of("Fire"), words_of("Flash")];
        assert_eq!(
            give(&words, &[None, Some(Key::Letter('f'))]),
            [Some(Key::Letter('i')), Some(Key::Letter('f'))]
        );
        // More buttons than letters: the last ones have none.
        let many = give(&vec![Vec::new(); 30], &[None; 30]);
        assert_eq!(many.iter().flatten().count(), 26);
    }
}
