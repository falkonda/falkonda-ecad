//! What a person wants of the tracks that are laid by themselves. Nothing of it has to be said. It is
//! asked for with buttons, about what is selected or the whole board, and kept in the project.

use crate::app::{App, Command, Request};
use crate::document::{Document, Target, layer_title};
use crate::drawing::Tool;
use crate::icons::Icon;
use crate::input::Key;
use crate::line::Line;
use crate::prefs::Prefs;
use crate::theme::{self, Color};
use crate::ui::{Area, Side, Ui, id, text};
use ecad_autoroute::task::VIA_PRICES;
use ecad_autoroute::wishes::{LAYS_SHORT_VIAS, ShortVias, THROUGH, VARIABLES, Way, Wishes, means};
use ecad_board::{Board, Layer, NetId};
use ecad_geom::{Pt, Rect};
use ecad_rules::Rules;
use ecad_scene::Surface;
use ecad_shape::Places;
use std::sync::{Arc, Weak};

const STEP: f32 = 18.0;
const GAP: f32 = 7.0;
/// The room for a length, and for the way of a layer.
const FIELD: f32 = 76.0;
const WAY: f32 = 58.0;
/// How many minutes routing may take.
const TIMES: [(&str, Option<u32>); 4] = [("no limit", None), ("1 min", Some(1)), ("5 min", Some(5)), ("15 min", Some(15))];
/// So many names are said, and then only how many more there are.
const NAMES: usize = 3;
/// Where the number of short vias begins once there is one, and where it ends.
const FEW: usize = 2;
const MANY: usize = 99;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Length {
    Via,
    Gaps,
    /// Of the tracks of the nets that are selected.
    Wide,
}

impl Length {
    fn name(self) -> &'static str {
        match self {
            Length::Via => "wished via price",
            Length::Gaps => "wished gaps",
            Length::Wide => "wished width",
        }
    }
}

#[derive(Default)]
pub(crate) struct Wanted {
    pub open: bool,
    wishes: Wishes,
    /// What is wrong with those that the project holds.
    wrong: Vec<String>,
    /// They are not in the project yet, as the board was never saved.
    is_new: bool,
    /// Something was asked for since the board was opened.
    pub is_changed: bool,
    is_read: bool,
    board: Weak<Board>,
    rules: Option<Rules>,
    typing: Option<(Length, Line)>,
    /// Ask where vias may end inside the board, also if the router can't do it yet.
    asks_short_vias: bool,
    /// The nets that a typed width is for.
    typed_for: Vec<String>,
}

/// What was pressed in the panel.
enum Pressed {
    Close,
    Set(Box<Wishes>),
    Route { again: bool },
    Only(Box<Wishes>),
    InView,
    Go(Vec<NetId>),
    /// Draw where vias may end inside the board.
    DrawArea,
    /// Look at such an area.
    Show(Rect),
    /// Take a build of the board that a laser gets through.
    ForLasers,
    Rules,
    /// How many minutes the router may take.
    Minutes(Option<u32>),
}

/// The name of a net as it is kept. What parts names in a list stands for any letter there.
fn kept(name: &str) -> String {
    name.replace([',', ';'], "?")
}

/// Names for a person to read.
pub(crate) fn said(names: &[String]) -> String {
    let short = |n: &String| n.rsplit('/').next().unwrap_or(n).to_owned();
    let mut out = names.iter().take(NAMES).map(short).collect::<Vec<_>>().join(", ");
    if names.len() > NAMES {
        out += &format!(" and {} more", names.len() - NAMES);
    }
    out
}

/// Where a wish can be kept: only beside a board that is on the disk as it is here.
fn has_project(board: &Board) -> bool {
    board.beside.settings.is_none() && board.path.exists()
}

fn save(board: &Board, wishes: &Wishes) -> std::io::Result<()> {
    ecad_project::change_file(&board.path, |json| {
        if !json["text_variables"].is_object() {
            json["text_variables"] = serde_json::json!({});
        }
        let Some(all) = json["text_variables"].as_object_mut() else { return };
        for (name, text) in VARIABLES.into_iter().zip(wishes.texts()) {
            match text.is_empty() {
                true => _ = all.remove(name),
                false => _ = all.insert(name.to_owned(), text.into()),
            }
        }
    })
}

impl App {
    pub(crate) fn wanted_or_not(&mut self) {
        let was_whole = self.sees_all();
        self.wanted.open = !self.wanted.open;
        self.wanted.typing = None;
        if self.wanted.open {
            self.close_beside(Command::Wanted);
            // KiCad may have changed the project since.
            self.wanted.is_read &= self.wanted.is_new;
        }
        if was_whole && !self.sees_all() {
            self.run(Command::Fit);
        }
    }

    pub(crate) fn shows_wanted(&self) -> bool {
        self.wanted.open && !self.is_at_start() && self.doc.is_some() && !self.on_schematic()
    }

    /// Lets go of another board.
    pub(crate) fn forget_wanted(&mut self) {
        self.wanted = Wanted { open: self.wanted.open, ..Wanted::default() };
    }

    /// What is asked for of the tracks of the board that is open.
    pub fn wishes(&mut self) -> &Wishes {
        if let Some(doc) = &self.doc {
            self.wanted.read(&doc.board);
        }
        &self.wanted.wishes
    }

    /// Asks for something else, and keeps that in the project.
    pub fn wish(&mut self, wishes: Wishes) {
        let Some(doc) = &self.doc else { return };
        let of = &mut self.wanted;
        (of.is_read, of.is_changed, of.wishes) = (true, true, wishes);
        of.wrong.clear();
        of.is_new = !has_project(&doc.board);
        if !of.is_new
            && let Err(e) = save(&doc.board, &of.wishes)
        {
            of.is_new = true;
            self.tell(format!("This could not be kept in the project: {e}"), true);
        }
    }

    /// Keeps what was asked for before the board had a file.
    pub(crate) fn save_wishes(&mut self) {
        if self.wanted.is_new && !self.on_schematic() {
            let wishes = self.wanted.wishes.clone();
            self.wish(wishes);
        }
    }

    /// Asks where vias may end inside the board before the router can do it.
    pub fn ask_for_short_vias(&mut self) {
        self.wanted.asks_short_vias = true;
    }

    /// Vias may end inside the board in this area, and wherever that was said before.
    pub(crate) fn allow_short_vias_in(&mut self, area: Rect) {
        let mut wishes = self.wishes().clone();
        let (w, h) = area.size();
        if w > 0 && h > 0 && !wishes.short_vias.areas.contains(&area) {
            wishes.short_vias.never = false;
            wishes.short_vias.areas.push(area);
            self.wish(wishes);
        }
    }

    /// Changes what the board is made of, so that a laser gets through its outer sheets.
    fn build_for_lasers(&mut self) {
        let Some(doc) = &self.doc else { return };
        let Some(choice) = ecad_stackup::for_lasers(&doc.board) else { return };
        let (stack, thickness) = ecad_stackup::stackup(&doc.board.doc, &choice);
        let words = format!("The board is now built as {} by {}. Widths for fast signals may change", choice.build.name, choice.build.maker);
        self.change("Layer stack", |e| {
            e.set_stackup(&stack, thickness)?;
            Ok(None)
        });
        self.tell(words, false);
    }

    /// Outlines the areas in which vias may end inside the board, while one can change them.
    pub(crate) fn mark_via_areas(&mut self) {
        if !self.shows_wanted() || self.wanted.wishes.short_vias.never {
            return;
        }
        let k = f64::from(self.ui.scale);
        for area in self.wanted.wishes.short_vias.areas.clone() {
            let (a, b) = (area.min, area.max);
            let corners = [a, Pt { x: b.x, y: a.y }, b, Pt { x: a.x, y: b.y }];
            let on = |p: Pt| self.camera.to_screen([f64::from(p.x), f64::from(p.y)]).map(|v| (v / k) as f32);
            let corners = corners.map(on);
            let light = self.ui.light;
            for i in 0..4 {
                self.ui.line(corners[i], corners[(i + 1) % 4], 1.5, light.fade(0.8));
            }
        }
    }

    /// The part of the board that is on the screen.
    fn in_view(&self) -> Rect {
        let [w, h] = self.camera.size();
        let [left, top, right, bottom] = self.insets();
        let corners = [[left, top], [w - right, h - bottom]].map(|p| self.camera.to_board(p));
        let far = f64::from(i32::MAX / 2);
        let at =
            |[x, y]: [f64; 2]| Pt { x: x.clamp(-far, far) as i32, y: y.clamp(-far, far) as i32 };
        Rect::of(corners.map(at))
    }

    pub(crate) fn show_wanted(&mut self, area: Area) {
        if area.w <= 0.0 || !self.shows_wanted() {
            return;
        }
        self.dock(area);
        let busy = self.auto.is_busy();
        let Some(doc) = &self.doc else { return };
        let pressed = self.wanted.show(&mut self.ui, area, doc, busy, self.prefs.route_minutes);
        match pressed {
            None => {}
            Some(Pressed::Close) => self.wanted_or_not(),
            Some(Pressed::Set(wishes)) => self.wish(*wishes),
            Some(Pressed::Route { again: true }) => self.begin_routing(true, None),
            Some(Pressed::Route { again: false }) => self.route_all(),
            Some(Pressed::Only(wishes)) => self.begin_routing(false, Some(*wishes)),
            Some(Pressed::Minutes(route_minutes)) => {
                self.set_prefs(Prefs { route_minutes, ..self.prefs.clone() });
                self.requests.push(Request::Prefs);
            }
            Some(Pressed::Rules) => self.ruled_or_not(),
            Some(Pressed::InView) => {
                let area = Some(self.in_view());
                let wishes = Wishes { area, ..self.wishes().clone() };
                self.begin_routing(false, Some(wishes));
            }
            Some(Pressed::DrawArea) => self.take_tool(Tool::ViaArea),
            Some(Pressed::Show(area)) => self.zoom_to(area),
            Some(Pressed::ForLasers) => self.build_for_lasers(),
            Some(Pressed::Go(nets)) => {
                self.select(nets.into_iter().map(Target::Net).collect());
                self.zoom_to_selection();
            }
        }
    }
}

/// What is selected, as far as tracks are concerned.
pub(crate) struct Picked {
    pub nets: Vec<NetId>,
    parts: Vec<String>,
}

impl Picked {
    pub fn of(doc: &Document) -> Picked {
        let mut out = Picked { nets: Vec::new(), parts: Vec::new() };
        for &t in &doc.selection {
            match t {
                Target::Part(p) => {
                    out.parts.push(doc.board.footprints[p as usize].reference().to_owned())
                }
                _ => out.nets.push(doc.net_of(t)),
            }
        }
        out.nets.retain(|n| *n != NetId::NONE);
        out.nets.sort_unstable();
        out.nets.dedup();
        out
    }
}

impl Wanted {
    pub(crate) fn is_typing(&self) -> bool {
        self.open && self.typing.is_some()
    }

    fn read(&mut self, board: &Board) {
        if !self.is_read {
            (self.wishes, self.wrong) = Wishes::of(board);
            self.is_read = true;
        }
    }

    /// What was typed, as a wish. Nothing means the usual.
    fn settle(&mut self) -> Option<Wishes> {
        let (length, line) = self.typing.take()?;
        let words = line.text().trim().replace(',', ".");
        if length == Length::Wide {
            let nets = std::mem::take(&mut self.typed_for);
            let bare = words.trim_end_matches("mm").trim();
            let width = bare.parse::<f64>().ok().filter(|w| *w > 0.0 && *w <= 1000.0);
            // Nothing means the usual, and what is no width changes nothing.
            if width.is_none() && !bare.is_empty() {
                return None;
            }
            let mut wishes = self.wishes.clone();
            wishes.widths.retain(|w| !nets.contains(&w.0));
            wishes
                .widths
                .extend(width.into_iter().flat_map(|w| nets.iter().map(move |n| (n.clone(), w))));
            return (wishes != self.wishes).then_some(wishes);
        }
        let mut texts = [""; VARIABLES.len()];
        texts[if length == Length::Via { 5 } else { 7 }] = &words;
        let (new, wrong) = Wishes::read(&texts);
        if !wrong.is_empty() {
            return None;
        }
        let mut wishes = self.wishes.clone();
        match length {
            Length::Via => wishes.via_price = new.via_price,
            Length::Gaps => wishes.gaps_through = new.gaps_through,
            Length::Wide => {}
        }
        (wishes != self.wishes).then_some(wishes)
    }

    fn hear(&mut self, ui: &mut Ui) -> Option<Wishes> {
        if self.typing.is_none() || ui.blocked {
            return None;
        }
        let typed = std::mem::take(&mut ui.input.text);
        if let Some((_, line)) = self.typing.as_mut().filter(|_| !typed.is_empty()) {
            line.insert(&typed);
        }
        let mut out = None;
        for key in std::mem::take(&mut ui.input.keys) {
            match (key, &mut self.typing) {
                (Key::Escape, _) => self.typing = None,
                (Key::Enter | Key::Tab, _) => out = self.settle().or(out),
                (key, Some((_, line))) => {
                    line.key(key, ui.input.mods);
                }
                _ => {}
            }
        }
        out
    }

    /// A length that can be typed over. The usual one is quiet.
    fn field(
        &mut self,
        ui: &mut Ui,
        mut row: Area,
        words: &str,
        length: Length,
        value: Option<f64>,
        usual: Option<f64>,
    ) -> Option<Wishes> {
        let field = row.cut_right(FIELD);
        let body = text(theme::BODY, theme::TEXT);
        ui.text(row, Side::Left, words, body);
        let r = ui.sense(id(length.name()), field);
        let is_now = self.typing.as_ref().is_some_and(|t| t.0 == length);
        let edge = if is_now { ui.light } else { theme::CONTROL };
        ui.frame(field, theme::SMALL_RADIUS, theme::FIELD, edge);
        let inner = field.inset(8.0, 0.0);
        if let Some((_, line)) = self.typing.as_mut().filter(|_| is_now) {
            ui.typed(id("wished length typed"), inner, line, 20.0, body);
            // A click elsewhere is an answer, too.
            if ui.input.pressed.is_some() && !r.hovered {
                return self.settle();
            }
            return None;
        }
        let shown = match value {
            Some(v) if v.is_infinite() => "no".to_owned(),
            v => v.or(usual).map_or("usual".to_owned(), |v| format!("{v} mm")),
        };
        let color = if value.is_some() { theme::TEXT } else { theme::QUIET };
        ui.text(inner, Side::Right, &shown, text(theme::BODY, color));
        if r.clicked {
            let out = self.settle();
            let bare = shown.trim_end_matches(" mm").trim_end_matches("usual").to_owned();
            self.typing = Some((length, Line::new(bare)));
            return out;
        }
        None
    }

    /// Whether and where vias may end inside the board. Gives where it ends.
    fn short_vias(
        &self,
        ui: &mut Ui,
        mut y: f32,
        inner: &dyn Fn(f32) -> Area,
        board: &Board,
        picked: &Picked,
        pressed: &mut Option<Pressed>,
    ) -> f32 {
        let (body, small) = (text(theme::BODY, theme::TEXT), text(theme::SMALL, theme::QUIET));
        let now = &self.wishes.short_vias;
        let mut set = |short_vias: ShortVias| {
            *pressed = Some(Pressed::Set(Box::new(Wishes { short_vias, ..self.wishes.clone() })));
        };
        y += GAP;
        ui.text(Area { h: 22.0, ..inner(y) }, Side::Left, "Vias that end inside the board", body.semibold());
        y += 26.0;
        let mut row = Area { h: theme::BUTTON, ..inner(y).inset(-2.0, 0.0) };
        y += theme::BUTTON + 4.0;
        let w = row.w / 2.0;
        for (never, label) in [(false, "Where they help"), (true, "Never")] {
            let place = row.cut_left(w).inset(2.0, 0.0);
            if ui.button(&format!("short vias {label}"), place, label, now.never == never) && now.never != never {
                set(ShortVias { never, ..now.clone() });
            }
        }
        let words = match now.never {
            true => "All vias go through the whole board. That is the cheapest way to build it.",
            false => "Blind, buried and laser vias leave room on the other layers. They make the board dearer, so they are only used for a clear gain, and you are told.",
        };
        y += ui.paragraph(inner(y), words, STEP, small) + GAP;
        if now.never {
            return y;
        }
        if ecad_stackup::short_vias(board).is_empty()
            && let Some(thin) = ecad_stackup::for_lasers(board)
        {
            let words = "The sheets outside are too thick for a laser, so there are none on this board yet.";
            y += ui.paragraph(inner(y), words, STEP, text(theme::SMALL, theme::WARNING)) + 4.0;
            let row = Area { h: theme::BUTTON, ..inner(y) };
            y += theme::BUTTON + GAP;
            if ui.side_button("thin sheets", row, &format!("Build it as {}", thin.build.name)) {
                *pressed = Some(Pressed::ForLasers);
                return y;
            }
        }
        // How many.
        let mut row = Area { h: theme::BUTTON, ..inner(y) };
        y += theme::BUTTON + 2.0;
        let more = row.cut_right(24.0);
        let value = row.cut_right(52.0);
        let less = row.cut_right(24.0);
        ui.text(row, Side::Left, "At most", body);
        ui.text(value, Side::Center, &now.most.map_or("any".to_owned(), |n| n.to_string()), body);
        if ui.button("fewer short vias", less, "−", false) {
            let most = now.most.map_or(Some(FEW), |n| Some(n.saturating_sub(1).max(1)));
            set(ShortVias { most, ..now.clone() });
        }
        if ui.button("more short vias", more, "+", false) {
            set(ShortVias { most: now.most.map(|n| n + 1).filter(|n| *n <= MANY), ..now.clone() });
        }
        // Where.
        let is_anywhere = now.parts.is_empty() && now.areas.is_empty();
        ui.text(Area { h: 22.0, ..inner(y) }, Side::Left, if is_anywhere { "Anywhere on the board" } else { "Only here" }, body);
        y += 24.0;
        let mut kept: Vec<(String, Pressed, ShortVias)> = Vec::new();
        for part in &now.parts {
            let its = board.footprints.iter().find(|f| f.reference() == part);
            let at = Rect::of(its.iter().flat_map(|f| f.pads.iter().map(|p| p.position)));
            let without = now.parts.iter().filter(|p| *p != part).cloned().collect();
            kept.push((format!("At {part}"), Pressed::Show(at), ShortVias { parts: without, ..now.clone() }));
        }
        for (i, area) in now.areas.iter().enumerate() {
            let (w, h) = area.size();
            let mm = |l: i64| (l as f64 / 1e5).round() / 10.0;
            let mut areas = now.areas.clone();
            areas.remove(i);
            let words = format!("Area of {} × {} mm", mm(w), mm(h));
            kept.push((words, Pressed::Show(*area), ShortVias { areas, ..now.clone() }));
        }
        for (i, (words, show, without)) in kept.into_iter().enumerate() {
            let mut row = Area { h: theme::ROW, ..inner(y) };
            y += theme::ROW;
            let cross = row.cut_right(26.0);
            if ui.icon_button(&format!("no short vias here {i}"), cross, Icon::Close, false) {
                set(without);
                continue;
            }
            let r = ui.sense(id(("short vias at", i)), row);
            if r.hovered {
                ui.fill(row, 0.0, theme::HOVER);
            }
            ui.text(row, Side::Left, &words, body);
            if r.clicked {
                *pressed = Some(show);
                return y;
            }
        }
        let new: Vec<String> = picked.parts.iter().filter(|p| !now.parts.contains(p)).cloned().collect();
        let mut row = Area { h: theme::BUTTON, ..inner(y) };
        y += theme::BUTTON + GAP;
        let half = Area { w: (row.w - GAP) / 2.0, ..row };
        row.cut_left(half.w + GAP);
        if ui.side_button("area for short vias", half, "Draw an area") {
            *pressed = Some(Pressed::DrawArea);
            return y;
        }
        if new.is_empty() {
            ui.text(row, Side::Left, "or select chips", small);
        } else if ui.side_button("short vias at parts", row, &format!("Only at {}", said(&new))) {
            set(ShortVias { parts: now.parts.iter().cloned().chain(new).collect(), ..now.clone() });
        }
        y
    }

    fn show(&mut self, ui: &mut Ui, area: Area, doc: &Document, busy: bool, minutes: Option<u32>) -> Option<Pressed> {
        let board = &doc.board;
        self.read(board);
        if !std::ptr::eq(self.board.as_ptr(), Arc::as_ptr(board)) {
            self.board = Arc::downgrade(board);
            self.rules = None;
        }
        let rules = self.rules.take().unwrap_or_else(|| Rules::load(board, &Places::new(board)));
        let set = |w: Wishes| Some(Pressed::Set(Box::new(w)));
        let mut pressed = self.hear(ui).and_then(set);
        let mut rest = area;
        let top = rest.cut_top(theme::HEAD_ROW);
        if ui.closable(top, "What I want of the tracks", "", "close wishes") {
            pressed = Some(Pressed::Close);
        }
        rest.cut_top(8.0);
        let (body, small) = (text(theme::BODY, theme::TEXT), text(theme::SMALL, theme::QUIET));
        let mut foot = rest.cut_bottom(2.0 * theme::BUTTON + 3.0 * GAP).inset(14.0, GAP);
        let main = foot.cut_top(theme::BUTTON);
        if busy {
            ui.text(main, Side::Left, "Laying the tracks", small);
        } else {
            if ui.main_button("Route all", main) {
                pressed = Some(Pressed::Route { again: false });
            }
            foot.cut_top(GAP);
            let half = Area { w: (foot.w - GAP) / 2.0, h: theme::BUTTON, ..foot };
            if ui.side_button("wishes in view", half, "Only in view") {
                pressed = Some(Pressed::InView);
            }
            let other = Area { x: half.right() + GAP, ..half };
            if ui.side_button("wishes again", other, "Start over") {
                pressed = Some(Pressed::Route { again: true });
            }
        }

        let mut copper: Vec<Layer> =
            board.layers.iter().map(|l| l.layer).filter(|l| l.is_copper()).collect();
        copper.sort_by_key(|l| l.copper_depth());
        let picked = Picked::of(doc);
        let is_on = |name: &str| picked.nets.iter().any(|n| means(name, board, &rules, *n));
        let covers = |names: &[String]| {
            let one = |n: &NetId| names.iter().any(|name| means(name, board, &rules, *n));
            !picked.nets.is_empty() && picked.nets.iter().all(one)
        };
        let names: Vec<String> =
            picked.nets.iter().map(|n| kept(&board.nets[n.0 as usize])).collect();
        // A width that was typed is for the nets that were selected then.
        let is_wide = self.typing.as_ref().is_some_and(|t| t.0 == Length::Wide);
        if is_wide && self.typed_for != names {
            pressed = self.settle().and_then(set).or(pressed);
        }
        ui.scrolled("wishes", rest, |ui, at| {
            let mut y = at.y;
            let inner = |y: f32| Area::new(at.x + 14.0, y, at.w - 28.0, 1e4);
            let says = |ui: &mut Ui, y: &mut f32, words: &str| {
                *y += ui.paragraph(inner(*y), words, STEP, small) + GAP;
            };
            let head = |ui: &mut Ui, y: &mut f32, words: &str| {
                *y += GAP;
                ui.text(Area { h: 22.0, ..inner(*y) }, Side::Left, words, body.semibold());
                *y += 26.0;
            };
            says(ui, &mut y, "Nothing has to be set. What you ask for is kept with the project, and you are told what it costs.");
            let row = Area { h: theme::BUTTON, ..inner(y) };
            y += theme::BUTTON + GAP;
            if ui.side_button("wishes to rules", row, "Widths, gaps, vias, net classes") {
                pressed = Some(Pressed::Rules);
            }
            for w in &self.wrong {
                let style = text(theme::SMALL, theme::WARNING);
                y += ui.paragraph(inner(y), w, STEP, style) + GAP;
            }

            // About what is selected.
            let short: Vec<String> = names.iter().chain(&picked.parts).cloned().collect();
            if short.is_empty() {
                head(ui, &mut y, "Some nets");
                says(ui, &mut y, "Click a track, a pad or a part, several with Shift. Then say here what you want of it.");
            } else {
                head(ui, &mut y, &said(&short));
            }
            if !names.is_empty() {
                let toggled = |list: &[String]| {
                    let mut out: Vec<String> =
                        list.iter().filter(|n| !is_on(n)).cloned().collect();
                    if !covers(list) {
                        out.extend(names.iter().cloned());
                    }
                    out
                };
                let now = &self.wishes;
                let choices = [
                    ("Lay them before all others", &now.first, 0),
                    ("Never change the layer", &now.no_vias, 1),
                    ("Leave them to me", &now.skip, 2),
                ];
                for (label, list, i) in choices {
                    let row = Area { h: theme::BUTTON, ..inner(y) };
                    y += theme::BUTTON;
                    if ui.check(label, row, label, covers(list)) {
                        let new = toggled(list);
                        let mut wishes = now.clone();
                        *[&mut wishes.first, &mut wishes.no_vias, &mut wishes.skip][i] = new;
                        pressed = set(wishes);
                    }
                }
                // Both lines of each pair, as one of them is not a wish of its own.
                let pairs: Vec<NetId> =
                    picked.nets.iter().filter_map(|n| rules.pair(*n)).flatten().collect();
                if !pairs.is_empty() {
                    let is_apart = |n: &NetId| {
                        self.wishes.apart.iter().any(|name| means(name, board, &rules, *n))
                    };
                    let row = Area { h: theme::BUTTON, ..inner(y) };
                    y += theme::BUTTON;
                    let all_apart = pairs.iter().all(is_apart);
                    if ui.check("apart", row, "Need not lie side by side", all_apart) {
                        let mut wishes = self.wishes.clone();
                        let is_theirs =
                            |name: &String| pairs.iter().any(|n| means(name, board, &rules, *n));
                        wishes.apart.retain(|name| !is_theirs(name));
                        if !all_apart {
                            wishes.apart.extend(pairs.iter().map(|n| kept(&board.nets[n.0 as usize])));
                            wishes.apart.sort();
                            wishes.apart.dedup();
                        }
                        pressed = set(wishes);
                    }
                }
                let all = names.iter().map(|n| self.wishes.widths.iter().rev().find(|w| w.0 == *n || is_on(&w.0)).map(|w| w.1));
                let all: Vec<Option<f64>> = all.collect();
                let width = all[0].filter(|_| all.iter().all(|w| *w == all[0]));
                let row = Area { h: theme::BUTTON, ..inner(y) };
                y += theme::BUTTON;
                let was = self.typing.as_ref().map(|t| t.0);
                if let Some(w) = self.field(ui, row, "Width of their tracks", Length::Wide, width, None) {
                    pressed = set(w);
                }
                if was != Some(Length::Wide) {
                    self.typed_for.clone_from(&names);
                }
                let now = &self.wishes;
                y += GAP;
                ui.text(Area { h: STEP, ..inner(y) }, Side::Left, "Rather on these layers than others", small);
                y += STEP + 2.0;
                let own = now.layers.iter().find(|l| is_on(&l.0)).map_or(&[][..], |l| &l.1);
                let whole = inner(y).inset(-6.0, 0.0);
                let mut row = Area { h: theme::BUTTON, ..whole };
                for l in &copper {
                    let own_name = l.name();
                    let given = rules.layer_name(*l);
                    let label = &*layer_title(*l, Some(given));
                    let w = ui.width(label, body.medium()) + 16.0;
                    if w > row.w {
                        row = Area { y: row.bottom(), h: theme::BUTTON, ..whole };
                    }
                    let place = row.cut_left(w);
                    let is_lit = own.iter().any(|o| {
                        [&*own_name, own_name.trim_end_matches(".Cu"), given]
                            .iter()
                            .any(|n| n.eq_ignore_ascii_case(o))
                    });
                    let clicked = ui.button(&format!("wished layer {own_name}"), place, label, is_lit);
                    if is_lit {
                        let line = Area { y: place.bottom() - 3.0, h: 3.0, ..place };
                        ui.fill(line, 0.0, of_layer(*l));
                    }
                    if clicked {
                        let mut all: Vec<String> = own.to_vec();
                        match is_lit {
                            true => all.retain(|o| {
                                !o.eq_ignore_ascii_case(&own_name)
                                    && !o.eq_ignore_ascii_case(given)
                                    && !o.eq_ignore_ascii_case(own_name.trim_end_matches(".Cu"))
                            }),
                            false => all.push(own_name.to_string()),
                        }
                        let mut wishes = now.clone();
                        wishes.layers.retain(|l| !is_on(&l.0));
                        if !all.is_empty() {
                            let new = names.iter().map(|n| (n.clone(), all.clone()));
                            wishes.layers.extend(new);
                        }
                        pressed = set(wishes);
                    }
                }
                y = row.bottom() + GAP;
            }
            if !short.is_empty() && !busy {
                let row = Area { h: theme::BUTTON, ..inner(y) };
                y += theme::BUTTON + GAP;
                if ui.side_button("wishes only", row, "Lay only these now") {
                    let mut wishes = self.wishes.clone();
                    (wishes.only, wishes.parts) = (names.clone(), picked.parts.clone());
                    pressed = Some(Pressed::Only(Box::new(wishes)));
                }
            }

            // What was asked for so far.
            let now = &self.wishes;
            let mut rows: Vec<(String, Vec<String>, Wishes)> = Vec::new();
            let kinds = [
                ("First: ", &now.first, Wishes { first: Vec::new(), ..now.clone() }),
                ("Never change the layer: ", &now.no_vias, Wishes { no_vias: Vec::new(), ..now.clone() }),
                ("Left to me: ", &now.skip, Wishes { skip: Vec::new(), ..now.clone() }),
                ("Not side by side: ", &now.apart, Wishes { apart: Vec::new(), ..now.clone() }),
            ];
            for (label, list, without) in kinds.into_iter().filter(|k| !k.1.is_empty()) {
                rows.push((format!("{label}{}", said(list)), list.clone(), without));
            }
            let mut sets: Vec<&Vec<String>> = Vec::new();
            for (_, on) in &now.layers {
                if !sets.contains(&on) {
                    sets.push(on);
                }
            }
            for on in sets {
                let (own, others): (Vec<_>, Vec<_>) = now.layers.iter().cloned().partition(|l| l.1 == *on);
                let list: Vec<String> = own.into_iter().map(|l| l.0).collect();
                let without = Wishes { layers: others, ..now.clone() };
                rows.push((format!("On {}: {}", on.join(", "), said(&list)), list, without));
            }
            let mut widths: Vec<f64> = now.widths.iter().map(|w| w.1).collect();
            widths.sort_by(f64::total_cmp);
            widths.dedup();
            for width in widths {
                let (own, others): (Vec<_>, Vec<_>) = now.widths.iter().cloned().partition(|w| w.1 == width);
                let list: Vec<String> = own.into_iter().map(|w| w.0).collect();
                let without = Wishes { widths: others, ..now.clone() };
                rows.push((format!("{width} mm wide: {}", said(&list)), list, without));
            }
            if !rows.is_empty() {
                head(ui, &mut y, "Asked for");
            }
            for (i, (words, list, without)) in rows.into_iter().enumerate() {
                let mut row = Area::new(at.x, y, at.w, theme::ROW);
                y += theme::ROW;
                let cross = row.cut_right(36.0).inset(5.0, 0.0);
                if ui.icon_button(&format!("wish away {i}"), cross, Icon::Close, false) {
                    pressed = set(without);
                }
                let r = ui.sense(id(("wish", i)), row);
                if r.hovered {
                    ui.fill(row, 0.0, theme::HOVER);
                }
                if r.clicked {
                    let all = (1..board.nets.len() as u32).map(NetId);
                    let its = |n: &NetId| list.iter().any(|l| means(l, board, &rules, *n));
                    pressed = Some(Pressed::Go(all.filter(its).collect()));
                }
                row.cut_left(14.0);
                ui.text(row, Side::Left, &words, body);
            }

            // About the whole board.
            head(ui, &mut y, "The whole board");
            says(ui, &mut y, "Most tracks of a layer run");
            for l in &copper {
                let name = l.name();
                let mut row = Area { h: theme::BUTTON + 2.0, ..inner(y) };
                y += theme::BUTTON + 4.0;
                let is_it = |w: &(String, Way)| {
                    [&*name, name.trim_end_matches(".Cu"), rules.layer_name(*l)]
                        .iter()
                        .any(|n| n.eq_ignore_ascii_case(&w.0))
                };
                let way = self.wishes.ways.iter().find(|w| is_it(w)).map(|w| w.1);
                let choices = [("down", Some(Way::Down)), ("across", Some(Way::Across)), ("freely", None)];
                // The name of the layer comes first where there is little room.
                let wide = ((row.w - 80.0) / 3.0).clamp(44.0, WAY);
                let frame = row.cut_right(3.0 * wide + 4.0).inset(0.0, 1.0);
                ui.frame(frame, theme::SMALL_RADIUS, theme::FIELD, theme::PANEL_EDGE);
                let mut fields = frame.inset(2.0, 2.0);
                for (label, choice) in choices {
                    let place = fields.cut_right(wide);
                    let clicked = ui.button(&format!("way {name} {label}"), place, label, way == choice);
                    if clicked && way != choice {
                        let mut wishes = self.wishes.clone();
                        wishes.ways.retain(|w| !is_it(w));
                        wishes.ways.extend(choice.map(|c| (name.to_string(), c)));
                        pressed = set(wishes);
                    }
                }
                let dot = row.cut_left(16.0);
                ui.fill(Area::new(dot.x, dot.y + dot.h / 2.0 - 4.0, 8.0, 8.0), 4.0, of_layer(*l));
                ui.text(row, Side::Left, &layer_title(*l, Some(rules.layer_name(*l))), body);
            }
            y += GAP;
            let (via, gaps) = (self.wishes.via_price, self.wishes.gaps_through);
            let row = Area { h: theme::BUTTON, ..inner(y) };
            y += theme::BUTTON + 2.0;
            let typed = self.field(ui, row, "A via is worth", Length::Via, via, Some(VIA_PRICES[0]));
            says(ui, &mut y, "So much longer a track gets to save one. More means fewer vias.");
            let row = Area { h: theme::BUTTON, ..inner(y) };
            y += theme::BUTTON + 2.0;
            let other = self.field(ui, row, "Gaps through the board", Length::Gaps, gaps, Some(THROUGH));
            says(ui, &mut y, "Rules that ask for this gap or more are there for safety, such as at mains. They hold between layers, too.");
            if let Some(w) = typed.or(other) {
                pressed = set(w);
            }
            let row = Area { h: theme::BUTTON, ..inner(y) };
            y += theme::BUTTON + 2.0;
            if ui.check("vias in pads", row, "Vias in pads", self.wishes.vias_in_pads) {
                let vias_in_pads = !self.wishes.vias_in_pads;
                pressed = set(Wishes { vias_in_pads, ..self.wishes.clone() });
            }
            says(ui, &mut y, "Saves room on tight boards. The factory has to fill them, which costs more.");
            if copper.len() > 2 && (LAYS_SHORT_VIAS || self.asks_short_vias) {
                y = self.short_vias(ui, y, &inner, board, &picked, &mut pressed);
            }
            let row = Area { h: theme::BUTTON, ..inner(y) };
            y += theme::BUTTON + 2.0;
            let label = "Vias between ground areas";
            if ui.check("ground vias", row, label, !self.wishes.no_ground_vias) {
                let no_ground_vias = !self.wishes.no_ground_vias;
                pressed = set(Wishes { no_ground_vias, ..self.wishes.clone() });
            }
            says(ui, &mut y, "They join the ground of all layers, which makes the board quieter and cooler.");
            let row = Area { h: theme::BUTTON, ..inner(y) };
            y += theme::BUTTON + 2.0;
            if ui.check("supply areas", row, "Areas of copper for supplies", !self.wishes.no_supply_areas) {
                let no_supply_areas = !self.wishes.no_supply_areas;
                pressed = set(Wishes { no_supply_areas, ..self.wishes.clone() });
            }
            says(ui, &mut y, "On the outer layers, around their pads and tracks. They carry more current and stay cooler.");
            let row = Area { h: theme::BUTTON, ..inner(y) };
            y += theme::BUTTON + 2.0;
            if ui.check("lengths", row, "Equal lengths of fast signals", !self.wishes.no_lengths) {
                let no_lengths = !self.wishes.no_lengths;
                pressed = set(Wishes { no_lengths, ..self.wishes.clone() });
            }
            says(ui, &mut y, "Small waves make the lines of a pair or a memory equally long, so that all arrives together.");
            ui.text(Area { h: STEP, ..inner(y) }, Side::Left, "Stop after", body);
            y += STEP + 4.0;
            let row = Area { h: theme::BUTTON, ..inner(y) };
            y += theme::BUTTON + 4.0;
            ui.frame(row, theme::SMALL_RADIUS, theme::FIELD, theme::PANEL_EDGE);
            let mut fields = row.inset(2.0, 2.0);
            let wide = fields.w / TIMES.len() as f32;
            for (label, time) in TIMES {
                if ui.button(&format!("stop {label}"), fields.cut_left(wide), label, minutes == time) && minutes != time {
                    pressed = Some(Pressed::Minutes(time));
                }
            }
            says(ui, &mut y, "It ends with the best it has by then. Preferences say how many processor cores it uses.");
            if self.wishes != Wishes::default() {
                let row = Area { h: theme::BUTTON, ..inner(y) };
                y += theme::BUTTON + GAP;
                if ui.side_button("no wishes", row, "Forget all of it") {
                    pressed = set(Wishes::default());
                }
            }
            y - at.y
        });
        self.rules = Some(rules);
        pressed
    }
}

fn of_layer(l: Layer) -> Color {
    theme::surface(Surface::Layer(l))
}
