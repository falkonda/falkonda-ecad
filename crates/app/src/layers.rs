//! How many copper layers a new board gets. The best number is worked out from its parts and taken
//! at once. Above the cut through the board stands why, and what another number would cost; a
//! click takes it, whatever we think of it.

use crate::app::{App, Command};
use crate::document::{Document, Target};
use crate::lay::Origin;
use crate::theme;
use crate::ui::{Area, Side, TextStyle, Ui, id, text};
use crate::whole::Again;
use ecad_board::{Board, EditError, Layer, ViaKind};
use ecad_roles::{Drawn, Roles};
use ecad_stackup::{Choice, MOST, Offer, offer, with_layers};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Weak};

const HEAD: f32 = theme::HEAD_ROW + 8.0;
const NUMBERS: f32 = 28.0;
const STEP: f32 = 16.0;
const SMALL: TextStyle = text(theme::SMALL, theme::QUIET);
/// The most lines of words.
const LINES: usize = 5;
/// Another sentence is only added if all fit in this.
const SHORT: usize = 3;

/// What counts for the choice. Where the parts are does not matter.
#[derive(Clone, Copy, PartialEq)]
struct About {
    parts: usize,
    nets: usize,
    thickness: i32,
}

impl About {
    fn of(board: &Board) -> About {
        About { parts: board.footprints.len(), nets: board.nets.len(), thickness: board.thickness }
    }
}

#[derive(Default)]
pub(crate) struct Layers {
    pub offer: Option<Arc<Offer>>,
    about: Option<About>,
    work: Option<Receiver<Offer>>,
    /// The new board that gets the best number as soon as it is known.
    new: Option<Weak<Board>>,
    /// More numbers were asked for than are worth a thought.
    most: usize,
    /// Lines that the longest words need. There is always room for them, so that nothing jumps
    /// while one points at numbers.
    lines: usize,
}

/// How the board got what is on it.
pub(crate) enum Made {
    /// There is no copper on it yet.
    Bare,
    /// We made all of it, from this.
    Whole(Again),
    /// We placed its parts, and nothing was changed since.
    Placed(Origin),
    /// Somebody worked on it.
    Own,
}

pub(crate) fn count(board: &Board) -> usize {
    board.layers.iter().filter(|l| l.layer.is_copper()).count()
}

fn has_stack(board: &Board) -> bool {
    ecad_board::has_chosen_stack(&board.doc)
}

/// The number of layers that somebody chose for a board: for a plain one of two layers it is still
/// open.
pub(crate) fn chosen(board: &Board) -> Option<usize> {
    let count = count(board);
    (count > 2 || has_stack(board)).then_some(count)
}

/// Takes everything off that is on copper layers which a board with so many has not. Says how much
/// that is, in words.
fn clear_layers(board: &mut Board, count: usize) -> Result<Option<String>, EditError> {
    let copper = board.layers.iter().filter(|l| l.layer.is_copper()).map(|l| l.layer);
    let inner = |l: &Layer| !l.is_outer_copper();
    let gone: Vec<Layer> = copper
        .filter(inner)
        .filter(|l| l.copper_depth().is_some_and(|d| d as usize > count - 2))
        .collect();
    if gone.is_empty() {
        return Ok(None);
    }
    let is_gone = |l: Layer| gone.contains(&l);
    let tracks: Vec<_> = board.tracks.iter().filter(|t| is_gone(t.layer)).map(|t| t.node).collect();
    let is_cut =
        |v: &&ecad_board::Via| v.kind != ViaKind::Through && (is_gone(v.top) || is_gone(v.bottom));
    let vias: Vec<_> = board.vias.iter().filter(is_cut).map(|v| v.node).collect();
    let (mut zones, mut parts) = (Vec::new(), Vec::new());
    for z in board.zones.iter().filter(|z| z.layers.iter().any(is_gone)) {
        let stays = z.layers.iter().any(|l| l.is_copper() && !is_gone(l));
        if stays { parts.push(z.node) } else { zones.push(z.node) }
    }
    let on = |all: ecad_board::LayerSet| !all.is_empty() && all.iter().all(is_gone);
    let shapes = board.shapes.iter().filter(|s| on(s.layers)).map(|s| s.node);
    let texts = board.texts.iter().filter(|t| is_gone(t.layer)).map(|t| t.node);
    let others: Vec<_> = shapes.chain(texts).collect();
    let all: Vec<_> = [&tracks[..], &vias, &zones, &others].concat();
    let names: Vec<String> = gone.iter().map(|l| l.name().to_string()).collect();
    board.edit("Clear layers", |e| {
        for node in parts {
            e.change(node, |doc| {
                let is_named =
                    |doc: &ecad_sexpr::Doc, n| names.iter().any(|name| doc.text(n) == *name);
                if let Some(list) = doc.find(node, "layers") {
                    doc.remove_where(list, is_named);
                }
                doc.remove_where(node, |doc, n| {
                    let layer = doc.find(n, "layer").and_then(|l| doc.arg(l, 0));
                    layer.is_some_and(|l| is_named(doc, l))
                });
            })?;
        }
        e.delete(&all)
    })?;
    let count = |n: usize, one: &str, many: &str| match n {
        0 => None,
        1 => Some(format!("1 {one}")),
        n => Some(format!("{n} {many}")),
    };
    let lost = [
        count(tracks.len(), "piece of track", "pieces of track"),
        count(vias.len(), "via", "vias"),
        count(zones.len(), "filled area", "filled areas"),
        count(others.len(), "drawing", "drawings"),
    ];
    let lost: Vec<String> = lost.into_iter().flatten().collect();
    Ok((!lost.is_empty()).then(|| lost.join(", ")))
}

fn is_bare(board: &Board) -> bool {
    let is_area =
        |z: &ecad_board::Zone| z.keepout.is_none() && z.layers.iter().any(Layer::is_copper);
    board.tracks.is_empty() && board.vias.is_empty() && !board.zones.iter().any(is_area)
}

/// Whether the number of layers of a board is open, as nothing was ever put on it.
pub(crate) fn is_open(board: &Board) -> bool {
    let has_edge = board.shapes.iter().any(|s| s.layers.contains(Layer::EDGE));
    board.footprints.is_empty() && is_bare(board) && !has_edge && chosen(board).is_none()
}

/// What there is to say about a number of layers, the most important first.
fn says(offer: &Offer, choice: &Choice) -> Vec<String> {
    let n = choice.layers();
    if n == offer.best().layers() {
        return vec![format!("{n} layers are best: {}.", choice.why)];
    }
    let mut loses = choice.loses.iter();
    let Some(first) = loses.next() else {
        return vec![match choice.why.strip_prefix("costs more") {
            Some(why) => format!("{n} layers cost more{why}."),
            None => format!("{n} layers: {}.", choice.why),
        }];
    };
    let but = if n < offer.best().layers() { "cost less" } else { "cost more" };
    let mut rest = first.chars();
    let start = rest.next().map(|c| c.to_ascii_lowercase()).into_iter();
    let first = format!("{n} layers {but}, but {}{}.", start.collect::<String>(), rest.as_str());
    std::iter::once(first).chain(loses.map(|l| format!("{l}."))).collect()
}

impl Document {
    /// Takes the same board with other layers. The parts are still there, in the same order, so
    /// they stay selected.
    fn take_layers(&mut self, board: Board, label: String) {
        let mut selection = std::mem::take(&mut self.selection);
        selection.retain(|t| matches!(t, Target::Part(_)));
        let old = Board::clone(&self.board);
        self.take_board(board.in_place_of(old, label));
        self.selection = selection;
    }
}

impl App {
    /// How the board that is shown got what is on it, or will have it once what works now is done.
    pub(crate) fn made(&self) -> Option<Made> {
        let doc = self.doc.as_ref().filter(|d| !d.is_schematic())?;
        if self.looks_only() {
            return None;
        }
        if let Some(again) = self.making() {
            return Some(Made::Whole(again.clone()));
        }
        if doc.board.footprints.is_empty() {
            return None;
        }
        Some(if let Some(origin) = self.layouts.origin().or(self.placed()) {
            Made::Placed(origin.clone())
        } else if let Some(again) = self.whole.again(doc.versions.now()) {
            Made::Whole(again.clone())
        } else if is_bare(&doc.board) {
            Made::Bare
        } else {
            Made::Own
        })
    }

    fn offers_layers(&self) -> bool {
        self.layers.offer.is_some() && self.made().is_some()
    }

    /// The number of layers of the board, or of the one that is on its way.
    pub fn layers_now(&self) -> Option<usize> {
        let placing = self.layouts.origin().map(|o| count(&o.base));
        placing.or(self.layers_making()).or(self.doc.as_ref().map(|d| count(&d.board)))
    }

    /// The number of layers that somebody took instead of the best one.
    pub(crate) fn own_layers(&self) -> Option<usize> {
        let now = count(&self.doc.as_ref()?.board);
        let best = self.layers.offer.as_ref()?.best().layers();
        (now != best).then_some(now)
    }

    /// The height of the numbers of layers above the cut through the board, if they are there.
    pub(crate) fn layers_height(&self) -> Option<f32> {
        let lines = if self.layers.lines == 0 { LINES } else { self.layers.lines };
        self.offers_layers().then_some(HEAD + NUMBERS + 22.0 + lines as f32 * STEP)
    }

    /// The board that is not shown now, or is, just got its first parts: it gets its layers too.
    pub(crate) fn choose_layers_for_new(&mut self) {
        let board = self.halves().find(|d| !d.is_schematic()).map(|d| Arc::downgrade(&d.board));
        self.layers = Layers { new: board, ..Layers::default() };
    }

    /// Works out in the background which numbers of layers there are for the board.
    pub(crate) fn look_at_layers(&mut self) {
        if let Some(work) = &self.layers.work {
            match work.try_recv() {
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => self.layers.work = None,
                Ok(offer) => {
                    self.layers.work = None;
                    self.layers.offer = Some(Arc::new(offer));
                    self.layers.lines = 0;
                    self.give_new_layers();
                }
            }
        }
        if self.made().is_none() {
            return;
        }
        let Some(doc) = &self.doc else { return };
        // The parts of a board that is being made are not in the document yet.
        let board = self.board_so_far().map_or(&doc.board, |s| &s.board).clone();
        let about = Some(About::of(&board));
        if self.layers.about == about {
            return;
        }
        self.layers.about = about;
        let design = self.halves().find_map(|d| d.pages.as_ref()).map(|p| p.design.clone());
        let wake = self.wake.clone();
        let (send, work) = channel();
        // Its own thread: it takes a moment, and in the pool it would wait for a board that is being made.
        std::thread::spawn(move || {
            let drawn = design.map_or_else(Drawn::default, |d| Drawn::of(&d));
            let offer = offer(&board, &Roles::with_hints(&board, &drawn));
            drop(board);
            if send.send(offer).is_ok() {
                wake();
            }
        });
        self.layers.work = Some(work);
    }

    /// Gives the best number of layers to a new board, as a part of the change that brought its
    /// parts.
    fn give_new_layers(&mut self) {
        let Some(new) = self.layers.new.take() else { return };
        let Some(offer) = self.layers.offer.clone().filter(|o| o.best().layers() > 2) else {
            return;
        };
        let Some(doc) = self.doc.as_mut().filter(|d| new.ptr_eq(&Arc::downgrade(&d.board))) else {
            return;
        };
        let with_layers = with_layers(&doc.board, offer.best());
        let selection = std::mem::take(&mut doc.selection);
        if let Some(label) = doc.undo() {
            doc.take_layers(with_layers, label);
        }
        doc.selection = selection;
        let notice = self.notice.take();
        self.after_change();
        self.notice = notice;
    }

    /// Takes another number of copper layers. A board that we made is made again with it, also while
    /// it is still being made. On any other all stays that can.
    pub fn take_layers(&mut self, n: usize) {
        if self.refuses() {
            return;
        }
        let Some(choice) = self.layers.offer.as_ref().map(|o| o.with(n)) else { return };
        match self.made() {
            None => {}
            Some(Made::Whole(again)) => self.make_again(again, &choice),
            Some(Made::Placed(origin)) => {
                self.place_on(with_layers(&origin.base, &choice), origin);
            }
            Some(Made::Bare | Made::Own) => self.lay_layers(&choice),
        }
    }

    /// Gives a board so many copper layers at once, for a tool that needs them.
    pub(crate) fn give_layers(&mut self, n: usize) {
        if self.refuses() {
            return;
        }
        let Some(board) = self.doc.as_ref().map(|d| d.board.clone()) else { return };
        let choice = match &self.layers.offer {
            Some(all) => all.with(n),
            None => offer(&board, &Roles::of(&board)).with(n),
        };
        self.lay_layers(&choice);
    }

    fn lay_layers(&mut self, choice: &Choice) {
        self.cancel_move();
        self.drop_tool();
        let Some(doc) = &mut self.doc else { return };
        let n = choice.layers();
        let (before, is_bare) = (count(&doc.board), is_bare(&doc.board));
        let mut board = Board::clone(&doc.board);
        let lost = match clear_layers(&mut board, n) {
            Ok(lost) => lost,
            Err(e) => return self.tell(format!("The board keeps its layers: {e}"), true),
        };
        doc.take_layers(with_layers(&board, choice), format!("Take {n} copper layers"));
        self.after_change();
        let place = self.keys_for(Command::Arrange);
        let route = self.keys_for(Command::Route);
        let back = self.keys_for(Command::Undo);
        let words = match lost {
            Some(lost) => format!(
                "{n} copper layers now. Gone with the others: {lost}. {back} brings them back"
            ),
            None if is_bare => format!("{n} copper layers now. {place} places the parts anew"),
            None if n > before => format!(
                "{n} copper layers now. The new ones are empty, and {route} makes use of them"
            ),
            None => format!("{n} copper layers now"),
        };
        self.tell(words, false);
    }

    /// The numbers of layers to choose from, and what there is to say about one of them.
    pub(crate) fn layer_numbers(&mut self, area: Area) {
        let (Some(offer), Some(made), Some(now)) =
            (&self.layers.offer, self.made(), self.layers_now())
        else {
            return;
        };
        let offer = offer.clone();
        // What is best was worked out for a rigid board.
        let zones = self.doc.as_ref().map_or(&[][..], |d| &d.board.zones);
        let has_film = zones.iter().any(|z| z.keepout.is_some() && ecad_flex::is_area(&z.name));
        let best = if has_film { 0 } else { offer.best().layers() };
        let last = offer.choices.last().map_or(2, Choice::layers);
        let most = last.max(self.layers.most).max(now);
        self.ui.head(Area { h: theme::HEAD_ROW, ..area }, "Copper layers", "");
        let mut rest = area.inset(theme::PADDING, 0.0);
        rest.cut_top(HEAD);
        let again = match made {
            Made::Whole(_) => "Makes the board again.",
            Made::Placed(ref o) if o.routed => "Places and routes again.",
            Made::Placed(_) => "Places the parts again.",
            Made::Bare | Made::Own => "",
        };
        let words = |n: usize| {
            let again = (n != now && !again.is_empty()).then(|| again.to_owned());
            let says = match has_film {
                true if n < 3 => vec!["Too few for a flexible part in a rigid board.".to_owned()],
                true => vec![format!("{n} layers. The flexible part has those of them that you choose on its page.")],
                false => says(&offer, &offer.with(n)),
            };
            again.into_iter().chain(says).collect::<Vec<_>>()
        };
        if self.layers.lines == 0 {
            let all = (2..=most).step_by(2);
            let lines = all.map(|n| lines(&mut self.ui, rest.w, &words(n)).len()).max();
            self.layers.lines = lines.unwrap_or(1);
        }
        let mut row = rest.cut_top(NUMBERS);
        let mut hovered = None;
        let mut taken = None;
        // One control with a field for each, as only one of them can be true.
        let label = |n: usize| if n == best { format!("{n}  best") } else { n.to_string() };
        let style = text(theme::BODY, theme::TEXT).semibold();
        let all = (2..=most).step_by(2).map(|n| (n, self.ui.width(&label(n), style) + 20.0));
        let mut shown: Vec<(usize, f32)> = all.collect();
        while shown.iter().map(|s| s.1).sum::<f32>() > row.w - 26.0 {
            // What the board has and what is best stay, and the rest goes from the far end.
            let others = shown.iter().map(|s| s.0).filter(|&n| n != now && n != best);
            // Who asked for more wants to see the largest.
            let wants_more = self.layers.most > last;
            let far = |n: &usize| if wants_more { most - n } else { n.abs_diff(now) };
            let Some(far) = others.max_by_key(far) else { break };
            shown.retain(|s| s.0 != far);
        }
        let mut fields = Vec::new();
        for (n, w) in shown {
            fields.push((n, label(n), row.cut_left(w)));
        }
        let end = fields.last().map_or(0.0, |f| f.2.right());
        if let Some((_, _, first)) = fields.first().cloned() {
            let whole = Area { w: end - first.x, ..first };
            self.ui.frame(whole, theme::SMALL_RADIUS, theme::FIELD, theme::CONTROL);
        }
        for (i, (n, label, place)) in fields.into_iter().enumerate() {
            let r = self.ui.sense(id(&*format!("layers {n}")), place);
            let is_now = n == now;
            let lit = self.ui.glide(id(("layers lit", n)), r.hovered as u8 as f32);
            let style = text(theme::BODY, theme::QUIET.mix(theme::TEXT, lit)).medium();
            let mut style = style;
            if is_now {
                self.ui.fill(place, theme::SMALL_RADIUS, theme::TEXT);
                style = text(theme::BODY, theme::INK).semibold();
            } else {
                self.ui.fill(place.inset(1.0, 1.0), 2.0, theme::PRESSED.fade(lit));
                if i > 0 {
                    self.ui.fill(Area { w: 1.0, ..place }.inset(0.0, 1.0), 0.0, theme::PANEL_EDGE);
                }
            }
            self.ui.text(place, Side::Center, &label, style);
            if r.clicked && !is_now {
                taken = Some(n);
            }
            if r.hovered {
                hovered = Some(n);
            }
        }
        row.cut_left(4.0);
        if most < MOST
            && row.w > 30.0
            && self.ui.button("more layers", row.cut_left(28.0), "+", false)
        {
            (self.layers.most, self.layers.lines) = (most + 2, 0);
        }
        rest.cut_top(4.0);
        for line in lines(&mut self.ui, rest.w, &words(hovered.unwrap_or(now))) {
            self.ui.text(rest.cut_top(STEP), Side::Left, &line, SMALL);
        }
        if let Some(n) = taken {
            self.take_layers(n);
        }
    }

    /// What is offered: the numbers of layers, and the best of them.
    pub fn layers_offered(&self) -> Option<(Vec<usize>, usize)> {
        let offer = self.layers.offer.as_ref().filter(|_| self.offers_layers())?;
        Some((offer.choices.iter().map(Choice::layers).collect(), offer.best().layers()))
    }

    /// Whether that is still being worked out.
    pub fn is_choosing_layers(&self) -> bool {
        self.layers.work.is_some()
    }
}

/// As many whole sentences as there is room for.
fn lines(ui: &mut Ui, w: f32, words: &[String]) -> Vec<String> {
    let mut lines = Vec::new();
    for n in 1..=words.len() {
        let longer = ui.wrapped(&words[..n].join(" "), w, LINES + 1, SMALL);
        if n > 1 && longer.len() > SHORT {
            break;
        }
        lines = longer;
    }
    lines.truncate(LINES);
    lines
}
