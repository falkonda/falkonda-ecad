//! The layers of a board, drawn as a cut through it: copper in its colours, and what is between.

use crate::app::{App, Command};
use crate::document::LayerRow;
use crate::icons::Icon;
use crate::theme;
use crate::ui::{Area, Side, TextStyle, Ui, id, text};
use ecad_scene::Surface;

/// The solder mask on both sides.
const MASK: f32 = 3.0;
const ROW: f32 = 23.0;
const TABS: f32 = 30.0;

/// Heights of a copper layer and of what is between two, for so many layers.
fn heights(copper: usize) -> (f32, f32) {
    match copper {
        0..=2 => (26.0, 26.0),
        3..=4 => (26.0, 18.0),
        5..=8 => (24.0, 8.0),
        _ => (22.0, 4.0),
    }
}

/// What a click on a layer does.
#[derive(Clone, Copy)]
enum Click {
    Work(Surface),
    Show(Surface),
}

fn height(rows: &[LayerRow]) -> f32 {
    let copper = rows.iter().filter(|r| r.is_copper()).count();
    let (own, between) = heights(copper);
    let cut = copper as f32 * own + copper.saturating_sub(1) as f32 * between + 2.0 * MASK;
    cut + (rows.len() - copper) as f32 * ROW + 8.0
}

impl App {
    pub(crate) fn stack_height(&self) -> f32 {
        let numbers = self.layers_height().unwrap_or(0.0);
        self.doc.as_ref().map_or(0.0, |d| height(&d.layers) + theme::HEAD_ROW + TABS + numbers)
    }

    pub(crate) fn stack(&mut self, area: Area) {
        let mut rest = area;
        // On top, so that they stay where they are when layers come and go.
        if let Some(h) = self.layers_height() {
            let numbers = rest.cut_top(h);
            self.layer_numbers(numbers);
        }
        self.ui.head(rest.cut_top(theme::HEAD_ROW), "Layers", "click to work on one");
        self.presets(rest.cut_top(TABS));
        let Some(doc) = &self.doc else { return };
        let rows = doc.layers.clone();
        let active = self.on_top();
        let between = between(&doc.board, self.unit);
        let alone = self.ui.input.mods.alt || self.ui.input.mods.command;
        let mut click = None;
        self.ui.scrolled("layers", rest, |ui, at| {
            let copper = rows.iter().filter(|r| r.is_copper()).count();
            let (own, gap) = heights(copper);
            let mut left = Area { h: 1e5, ..at };
            ui.fill(left.cut_top(MASK), 0.0, theme::MASK);
            for (i, row) in rows.iter().filter(|r| r.is_copper()).enumerate() {
                if i > 0 {
                    let words = between.get(i - 1).map_or("", String::as_str);
                    core(ui, left.cut_top(gap), words);
                }
                let place = left.cut_top(own);
                click = click.or(copper_row(ui, place, row, active == Some(row.surface)));
            }
            ui.fill(left.cut_top(MASK), 0.0, theme::MASK);
            left.cut_top(4.0);
            for row in rows.iter().filter(|r| !r.is_copper()) {
                let place = left.cut_top(ROW);
                if place.bottom() < rest.y || place.y > rest.bottom() {
                    continue;
                }
                click = click.or(plain_row(ui, place, row, active == Some(row.surface)));
            }
            height(&rows)
        });
        if let (Some(click), Some(doc)) = (click, &mut self.doc) {
            match click {
                Click::Work(s) | Click::Show(s) if alone => doc.solo(s),
                Click::Show(s) => doc.toggle(s),
                Click::Work(s) => doc.activate(s),
            }
            self.keep_sketch_layer(true);
        }
    }

    /// The layer one works on, or else the copper that is nearest.
    fn on_top(&self) -> Option<Surface> {
        let doc = self.doc.as_ref()?;
        let mut copper = doc.layers.iter().filter(|r| r.is_copper());
        let near = if self.camera.flipped() { copper.next_back() } else { copper.next() };
        doc.active.or(near.map(|r| r.surface))
    }

    /// Which layers to see at once.
    fn presets(&mut self, area: Area) {
        let mut row = area.inset(6.0, 2.0);
        let width = row.w / 4.0;
        let all = [
            (Command::Front, "Front"),
            (Command::Back, "Back"),
            (Command::Copper, "Copper"),
            (Command::Default, "Usual"),
        ];
        for (command, label) in all {
            let place = row.cut_left(width);
            if self.ui.button(label, place, label, false) {
                self.run(command);
            }
            if self.ui.hovers(place) {
                self.tip = Some((place, command));
            }
        }
    }
}

impl App {
    /// The copper layers in a row below the board: the one that is worked on is always in sight.
    pub(crate) fn layer_tabs(&mut self, area: Area) {
        if area.w <= 0.0 {
            return;
        }
        self.dock(area);
        let Some(doc) = &self.doc else { return };
        let rows: Vec<LayerRow> = doc.layers.iter().filter(|r| r.is_copper()).cloned().collect();
        let at = self.on_top();
        let is_chosen = doc.active.is_some();
        let mut rest = area;
        let mut work = None;
        // First the tabs move together, and only then the others go by their number.
        let bold = text(theme::BODY, theme::TEXT).semibold();
        let names: f32 = rows.iter().map(|r| self.ui.width(&r.title(), bold)).sum();
        let count = rows.len() as f32;
        let tight = names + count * 40.0 > area.w;
        let by_number = names + count * 32.0 > area.w;
        for (i, row) in rows.iter().enumerate() {
            let on = at == Some(row.surface);
            let style = text(theme::BODY, if on { theme::TEXT } else { theme::QUIET });
            let style = if on { style.semibold() } else { style };
            let title = row.title();
            let name = if by_number && !on { (i + 1).to_string() } else { title };
            let name = name.as_str();
            let w = self.ui.width(name, style) + if tight { 32.0 } else { 40.0 };
            if rest.w < w {
                break;
            }
            let own = rest.cut_left(w);
            let r = self.ui.sense(id(("layer tab", &row.name)), own);
            if on {
                self.ui.fill(own, 0.0, theme::BOARD);
            } else if r.hovered {
                self.ui.fill(own, 0.0, theme::HOVER);
            }
            let color = row.color();
            let color = if row.visible { color } else { color.fade(0.35) };
            let mut inner = own.inset(if tight { 8.0 } else { 12.0 }, 0.0);
            let chip = inner.cut_left(9.0);
            self.ui.fill(Area { y: chip.y + chip.h / 2.0 - 4.5, h: 9.0, ..chip }, 1.5, color);
            inner.cut_left(7.0);
            self.ui.text(inner, Side::Left, name, style);
            if r.clicked && !(on && is_chosen) {
                work = Some(row.surface);
            }
        }
        if let (Some(s), Some(doc)) = (work, &mut self.doc) {
            doc.activate(s);
            self.keep_sketch_layer(true);
        }
    }
}

/// What is between the copper layers, from the front to the back.
fn between(board: &ecad_board::Board, unit: crate::facts::Unit) -> Vec<String> {
    let all = ecad_fab::between_copper(board);
    all.iter()
        .map(|(material, thick)| format!("{material}  {}", unit.length(*thick as f64)))
        .collect()
}

/// The board itself, hatched as in a drawing.
fn core(ui: &mut Ui, area: Area, words: &str) {
    ui.fill(area, 0.0, theme::CORE);
    ui.clipped(area, |ui| {
        let mut x = area.x - area.h;
        while x < area.right() {
            ui.line([x, area.bottom()], [x + area.h, area.y], 1.0, theme::HATCH);
            x += 9.0;
        }
    });
    if area.h >= 16.0 && !words.is_empty() {
        let style = text(theme::SMALL, theme::TEXT);
        let w = ui.width(words, style) + 12.0;
        let place = Area::new(area.x + 12.0, area.y, w, area.h);
        ui.fill(place.inset(0.0, 1.0), 0.0, theme::CORE);
        ui.text(place, Side::Center, words, style);
    }
}

/// What a layer is, with its name in the file beside it.
fn name(ui: &mut Ui, mut place: Area, row: &LayerRow, style: TextStyle) {
    let title = row.title();
    let used = ui.text(place, Side::Left, &title, style);
    place.cut_left(used + 8.0);
    if title != row.name && place.w > 60.0 {
        ui.text(place, Side::Left, &row.name, text(theme::SMALL, theme::FAINT));
    }
}

fn copper_row(ui: &mut Ui, area: Area, row: &LayerRow, active: bool) -> Option<Click> {
    let (mut left, eye) = (area, id(("eye", &row.name)));
    let end = left.cut_right(38.0);
    let r = ui.sense(id(("layer", &row.name)), left);
    let e = ui.sense(eye, end);
    let near = ui.glide(eye, (r.hovered || e.hovered) as u8 as f32);
    let on = ui.glide(eye ^ 1, active as u8 as f32);
    let own = row.color();
    ui.fill(area, 0.0, theme::PANEL.mix(theme::PRESSED, (0.6 * near).max(on)));
    let edge = Area { w: 4.0 + 2.0 * on, ..area };
    ui.fill(edge, 0.0, if row.visible { own } else { own.fade(0.4) });
    let ink = if row.visible { theme::TEXT } else { theme::FAINT };
    left.cut_left(theme::PADDING + 2.0);
    let style = text(theme::BODY, ink);
    name(ui, left, row, if active { style.semibold() } else { style });
    ui.text(left, Side::Right, &row.role, text(theme::SMALL, theme::FAINT));
    let ink = theme::FAINT.mix(theme::TEXT, near);
    ui.icon(end, if row.visible { Icon::Eye } else { Icon::EyeOff }, 14.0, ink);
    clicked(row, r.clicked, e.clicked)
}

fn plain_row(ui: &mut Ui, area: Area, row: &LayerRow, active: bool) -> Option<Click> {
    let (mut left, eye) = (area, id(("eye", &row.name)));
    let end = left.cut_right(38.0);
    let r = ui.sense(id(("layer", &row.name)), left);
    let e = ui.sense(eye, end);
    let own = row.color();
    let near = r.hovered || e.hovered;
    if active || near {
        ui.fill(area, 0.0, if active { theme::PRESSED } else { theme::HOVER });
    }
    let ink = if row.visible { theme::TEXT } else { theme::FAINT };
    let sign = Area { w: 4.0, ..area }.inset(0.0, 3.0);
    ui.fill(sign, 0.0, own.fade(if row.visible { 1.0 } else { 0.4 }));
    left.cut_left(theme::PADDING + 2.0);
    let style = text(theme::BODY, ink);
    name(ui, left, row, if active { style.semibold() } else { style });
    let ink = if near { theme::TEXT } else { theme::FAINT };
    ui.icon(end, if row.visible { Icon::Eye } else { Icon::EyeOff }, 14.0, ink);
    clicked(row, r.clicked, e.clicked)
}

fn clicked(row: &LayerRow, own: bool, eye: bool) -> Option<Click> {
    match (own, eye) {
        (true, _) => Some(Click::Work(row.surface)),
        (_, true) => Some(Click::Show(row.surface)),
        _ => None,
    }
}
