//! The parts to buy: what they cost, who has them, what is at home already, and lists to order by.
//! No shop is asked by itself, only when a person presses the button for it.

use crate::parts::FAULT;
use crate::app::{App, Request};
use crate::document::Document;
use crate::input::Key;
use crate::line::Line;
use crate::stand_in::{Go, Stands, Wanted};
use crate::theme::{self, Color};
use crate::ui::{Area, Side, TextStyle, Ui, id, text};
use crate::unread::unwritten;
use ecad_edit::values::set_value;
use ecad_instead::StandIn;
use ecad_schematic::{EditError, Edit};
use ecad_shops::need::{self, Place};
use ecad_shops::accounts::{self, Farnell, Tme};
use ecad_shops::offer::money;
use ecad_shops::{
    Accounts, Choice, Drawer, Memory, Need, Offer, Picks, Plan, Shop, Way, memory, order, plan, table, tme,
};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

const WIDE: f32 = 1040.0;
const LINE: f32 = 18.0;
const GAP: f32 = 8.0;
/// The part that is chosen, with its offers.
const DETAIL: f32 = 178.0;
/// The columns: how many, at home, price, sum, stock and shop.
const COLUMNS: [(&str, f32); 6] =
    [("Needed", 62.0), ("At home", 72.0), ("In stock", 88.0), ("Each", 100.0), ("Together", 100.0), ("Shop", 92.0)];

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Field {
    Boards,
    /// The order number of the chosen part.
    Number,
    /// How many of a line are at home.
    Home(usize),
    Country,
    Key,
    Token,
    Secret,
}

impl Field {
    fn name(self) -> String {
        match self {
            Field::Boards => "how many boards".to_owned(),
            Field::Number => "order number".to_owned(),
            Field::Home(i) => format!("at home {i}"),
            Field::Country => "shop country".to_owned(),
            Field::Key => "farnell key".to_owned(),
            Field::Token => "tme token".to_owned(),
            Field::Secret => "tme secret".to_owned(),
        }
    }
}

enum News {
    /// What a shop says about a number.
    Told(Shop, String, Vec<Offer>),
    Done(Vec<String>),
    /// Whether an account works.
    Tried(Shop, Result<(), String>),
}

/// A part to buy for tests: what it is, how many, and at which shop for how much.
pub type ToBuy = (String, u64, Option<(String, f64)>);

/// The page while it is open.
pub(crate) struct Buying {
    needs: Vec<Need>,
    plan: Plan,
    memory: Memory,
    drawer: Result<Drawer, String>,
    accounts: Accounts,
    boards: u64,
    way: Way,
    picks: Picks,
    chosen: usize,
    /// The accounts are shown, not the parts.
    at_shops: bool,
    /// What is typed into the fields of the accounts, until they work.
    country: String,
    key: String,
    token: String,
    secret: String,
    typing: Option<(Field, Line)>,
    news: Option<Receiver<News>>,
    /// Questions to shops, those that are answered and all.
    asked: (usize, usize),
    trouble: Vec<String>,
    /// How high the page of the shops was.
    tall: f32,
    stands: Stands,
}

enum Pressed {
    Field(Field),
    Ask,
    Open,
    Save,
    Shops(bool),
    Page(String),
    Pick(Shop, String),
    /// Look for parts that can stand in, or look at the shops again.
    Instead(bool),
    /// Take one of them.
    Exchange(StandIn),
    /// Take the number that Falkonda knows, for the chosen part or for all.
    Take,
    Fill,
    /// The chosen part is not to be bought.
    LeaveOut,
    Way(Way),
    Connect(Shop),
    Forget(Shop),
    Lists(Shop),
    Close,
}

fn quiet() -> TextStyle {
    text(theme::SMALL, theme::QUIET)
}

fn some(references: &[String]) -> String {
    match references {
        [a, b, c, rest @ ..] if rest.len() > 1 => format!("{a} {b} {c} +{}", rest.len()),
        all => all.join(" "),
    }
}

fn pieces(n: u64) -> String {
    match n {
        n if n >= 10_000_000 => format!("{} M", n / 1_000_000),
        n if n >= 100_000 => format!("{} k", n / 1000),
        n => n.to_string(),
    }
}

/// What is to know about an offer before one buys it.
fn cares(offer: &Offer, line: &Choice) -> Option<String> {
    let buy = offer.buy(line.missing().max(1));
    let has = buy.and_then(|b| offer.has(b.count));
    let short = (has == Some(false)).then(|| match offer.stock {
        Some(0) => "none in stock".to_owned(),
        n => format!("only {} in stock", n.unwrap_or(0)),
    });
    let rough = buy.is_some_and(|b| b.is_rough);
    let all = [
        short,
        offer.state.says().map(str::to_owned),
        rough.then(|| "price is for another number of pieces".to_owned()),
        memory::age(offer, memory::now()),
    ];
    let all: Vec<String> = all.into_iter().flatten().collect();
    (!all.is_empty()).then(|| all.join(", "))
}

impl Buying {
    pub(crate) fn is_typing(&self) -> bool {
        self.typing.is_some()
    }

    pub(crate) fn line(&mut self) -> Option<&mut Line> {
        self.typing.as_mut().map(|t| &mut t.1)
    }

    fn reckon(&mut self) {
        let none = Drawer::default();
        let drawer = self.drawer.as_ref().unwrap_or(&none);
        self.plan = plan(&self.needs, self.boards, &self.memory, drawer, &self.way, &self.picks);
        self.chosen = self.chosen.min(self.needs.len().saturating_sub(1));
    }

    /// What stands in a field before one types.
    fn kept(&self, field: Field) -> String {
        match field {
            Field::Boards => self.boards.to_string(),
            Field::Number => {
                let need = self.needs.get(self.chosen);
                need.and_then(|n| n.number.clone()).unwrap_or_default()
            }
            Field::Home(i) => {
                let has = self.needs.get(i).zip(self.drawer.as_ref().ok()).map_or(0, |(n, d)| d.has(n));
                if has > 0 { has.to_string() } else { String::new() }
            }
            Field::Country => self.country.clone(),
            Field::Key => self.key.clone(),
            Field::Token => self.token.clone(),
            Field::Secret => self.secret.clone(),
        }
    }

    fn begin(&mut self, field: Field) {
        let now = self.kept(field);
        self.typing = Some((field, Line::new(now)));
    }

    /// Takes over what was typed. Gives an order number for the design.
    fn settle(&mut self) -> Option<String> {
        let (field, line) = self.typing.take()?;
        let typed = line.text().trim().to_owned();
        if typed == self.kept(field) {
            return None;
        }
        match field {
            Field::Boards => match typed.parse() {
                Ok(n) if (1..=1_000_000).contains(&n) => self.boards = n,
                _ => return None,
            },
            Field::Number => return Some(typed),
            Field::Home(i) => {
                let count = if typed.is_empty() { Ok(0) } else { typed.parse() };
                let (Ok(count), Some(need), Ok(drawer)) = (count, self.needs.get(i), &mut self.drawer) else {
                    return None;
                };
                drawer.set(&need.key(), count);
                if let Err(e) = drawer.save() {
                    self.trouble = vec![format!("What is at home could not be kept: {}", unwritten(&e))];
                }
            }
            Field::Country => self.country = typed,
            Field::Key => self.key = typed,
            Field::Token => self.token = typed,
            Field::Secret => self.secret = typed,
        }
        self.reckon();
        None
    }

    /// A field to type in. Gives whether one wants to.
    fn field(&mut self, ui: &mut Ui, area: Area, field: Field, hint: &str, side: Side) -> bool {
        let name = field.name();
        let r = ui.sense(id(&*name), area);
        let is_now = self.typing.as_ref().is_some_and(|t| t.0 == field);
        let edge = if is_now { ui.light } else { theme::CONTROL };
        ui.frame(area, theme::SMALL_RADIUS, theme::FIELD, edge);
        let inner = area.inset(8.0, 0.0);
        let style = text(theme::BODY, theme::TEXT);
        if let Some((_, line)) = self.typing.as_mut().filter(|_| is_now) {
            ui.typed(id(("buy typed", &*name)), inner, line, 20.0, style);
            return false;
        }
        let is_secret = matches!(field, Field::Key | Field::Token | Field::Secret);
        match self.kept(field) {
            t if t.is_empty() => ui.text(inner, side, hint, text(theme::BODY, theme::QUIET)),
            t if is_secret => ui.text(inner, side, &"•".repeat(t.chars().count().min(24)), style),
            t => ui.text(inner, side, &t, style),
        };
        r.clicked
    }

    /// For how many boards, and by what shops are chosen.
    fn wishes(&mut self, ui: &mut Ui, mut row: Area, can_change: bool, pressed: &mut Option<Pressed>) {
        let known = self.needs.iter().filter(|n| n.suggestion().is_some()).count();
        if known > 0 && can_change {
            let label = if known == 1 { "Fill in 1 order number".to_owned() } else { format!("Fill in {known} order numbers") };
            let w = ui.width(&label, text(theme::BODY, theme::TEXT).medium()) + 28.0;
            if ui.side_button("fill numbers", row.cut_right(w), &label) {
                *pressed = Some(Pressed::Fill);
            }
            row.cut_right(GAP);
        }
        let body = text(theme::BODY, theme::TEXT);
        ui.text(row.cut_left(28.0), Side::Left, "For", body);
        if self.field(ui, row.cut_left(64.0), Field::Boards, "1", Side::Left) {
            *pressed = Some(Pressed::Field(Field::Boards));
        }
        row.cut_left(GAP);
        let words = if self.boards == 1 { "board" } else { "boards" };
        ui.text(row.cut_left(60.0), Side::Left, words, body);
        let shops = ecad_shops::plan::shops(&self.needs, &self.memory);
        if shops.len() < 2 {
            return;
        }
        let ways = std::iter::once(Way::Cheapest).chain(shops.into_iter().map(Way::Only));
        for way in ways {
            let label = match &way {
                Way::Cheapest => "Cheapest for each part".to_owned(),
                Way::Only(shop) => format!("All from {shop}"),
            };
            let w = ui.width(&label, body.medium()) + 20.0;
            if w > row.w {
                break;
            }
            if ui.button(&label, row.cut_left(w), &label, self.way == way) {
                *pressed = Some(Pressed::Way(way));
            }
            row.cut_left(4.0);
        }
    }

    /// All parts, one line for each kind.
    fn list(&mut self, ui: &mut Ui, at: Area, pressed: &mut Option<Pressed>) -> f32 {
        let mut rest = Area { h: 1e6, ..at };
        for i in 0..self.needs.len() {
            let row = rest.cut_top(theme::ROW + 4.0);
            let r = ui.sense(id(("part to buy", i)), row);
            let is_chosen = i == self.chosen;
            if is_chosen || r.hovered {
                ui.fill(row, 0.0, if is_chosen { theme::PRESSED } else { theme::HOVER });
            }
            if r.clicked {
                self.chosen = i;
            }
            let mut inner = row.inset(theme::PADDING, 0.0);
            let mut cells: Vec<Area> = COLUMNS.iter().rev().map(|c| inner.cut_right(c.1)).collect();
            cells.reverse();
            let home = cells[1].inset(6.0, 3.0);
            if self.drawer.is_ok() && self.field(ui, home, Field::Home(i), "–", Side::Right) {
                self.chosen = i;
                *pressed = Some(Pressed::Field(Field::Home(i)));
            }
            let (need, line) = (&self.needs[i], &self.plan.lines[i]);
            let body = text(theme::BODY, theme::TEXT);
            let soft = text(theme::BODY, theme::QUIET);
            ui.text(inner.cut_left(118.0), Side::Left, &some(&need.references), soft);
            let used = ui.text(inner, Side::Left, need.title(), body.medium());
            inner.cut_left(used + 10.0);
            let more = match &need.number {
                Some(n) if *n != need.value => need.value.as_str(),
                Some(_) => "",
                None => need.package.as_str(),
            };
            if inner.w > 30.0 {
                ui.text(inner, Side::Left, more, quiet());
            }
            ui.text(cells[0], Side::Right, &line.count.to_string(), body);
            let last = cells[5].inset(12.0, 0.0);
            if line.missing() == 0 {
                ui.text(last, Side::Left, "At home", soft);
                continue;
            }
            let Some((offer, buy)) = line.best() else {
                let has_number = need.number.is_some() || !need.orders.is_empty();
                let area = Area { x: cells[2].x, w: row.right() - cells[2].x - theme::PADDING, ..cells[2] };
                let words = if has_number { "No price yet" } else { "Needs an order number" };
                let color = if has_number { theme::QUIET } else { theme::WARNING };
                ui.text(area, Side::Right, words, text(theme::SMALL, color));
                continue;
            };
            let (stock, color) = match (offer.stock, line.is_there) {
                (None, _) => ("?".to_owned(), theme::QUIET),
                (Some(n), Some(false)) => (format!("only {}", pieces(n)), theme::WARNING),
                (Some(n), _) => (pieces(n), theme::TEXT),
            };
            ui.text(cells[2], Side::Right, &stock, text(theme::BODY, color));
            ui.text(cells[3], Side::Right, &money(buy.each, ""), body);
            ui.text(cells[4], Side::Right, &money(buy.sum, &offer.currency), body);
            ui.text(last, Side::Left, offer.shop.name(), body);
        }
        rest.y - at.y
    }

    /// The chosen part: its order number, who has it, and where to look for it.
    fn detail(&mut self, ui: &mut Ui, area: Area, can_change: bool, pressed: &mut Option<Pressed>) {
        let Some(need) = self.needs.get(self.chosen).cloned() else { return };
        ui.fill(Area { h: 1.0, ..area }, 0.0, theme::PANEL_EDGE);
        let body = text(theme::BODY, theme::TEXT);
        let mut rest = area.inset(theme::PADDING, 10.0);
        let mut left = rest.cut_left((rest.w * 0.45).min(430.0));
        rest.cut_left(24.0);

        let title = format!("{}  {}", some(&need.references), need.value);
        let mut head = left.cut_top(22.0);
        if can_change && ui.button("leave out", head.cut_right(92.0), "Don’t buy it", false) {
            *pressed = Some(Pressed::LeaveOut);
        }
        head.cut_right(GAP);
        ui.text(head, Side::Left, &title, body.semibold());
        left.cut_top(4.0);
        let mut row = left.cut_top(theme::BUTTON);
        ui.text(row.cut_left(96.0), Side::Left, "Order number", body);
        if can_change {
            if self.field(ui, row, Field::Number, "Of the maker, such as RC0603FR-0710KL", Side::Left) {
                *pressed = Some(Pressed::Field(Field::Number));
            }
        } else {
            ui.text(row, Side::Left, need.number.as_deref().unwrap_or("None"), body);
        }
        left.cut_top(6.0);
        let known = need.suggestion().filter(|_| can_change);
        if let Some((order, like)) = &known {
            let mut row = left.cut_top(theme::BUTTON);
            if ui.side_button("take number", row.cut_right(64.0), "Use it") {
                *pressed = Some(Pressed::Take);
            }
            row.cut_right(GAP);
            let like = like.as_ref().map_or(String::new(), |l| format!(", {l}"));
            let words = format!("{} {}{like}", order.maker, order.number);
            ui.text(row, Side::Left, &words, body);
            left.cut_top(6.0);
        }
        let words = match (&need.number, need.is_guess, can_change) {
            _ if known.is_some() => "Fits value and size. Shops may still not have it.",
            (Some(_), true, _) => "Taken from the value. Put the whole number here, with its ending.",
            (Some(_), false, _) => "",
            (None, _, true) => "Look for the part at a shop, and copy the number of its maker here. It goes into the schematic.",
            (None, _, false) => "Open the schematic of this board to give it one.",
        };
        if !words.is_empty() {
            let h = ui.paragraph(left, words, LINE, quiet());
            left.cut_top(h + 6.0);
        }
        let mut row = left.cut_top(theme::BUTTON);
        ui.text(row.cut_left(48.0), Side::Left, "Look at", quiet());
        let words = need.number.clone().unwrap_or_else(|| {
            let size = need.package.split('_').nth(1).filter(|s| s.bytes().all(|b| b.is_ascii_digit()));
            let kind = match need.references[0].trim_end_matches(|c: char| c.is_ascii_digit()) {
                "R" => "resistor",
                "C" => "capacitor",
                "L" => "inductor",
                _ => "",
            };
            format!("{} {} {kind}", need.value, size.unwrap_or_default()).trim().to_owned()
        });
        for shop in Shop::KNOWN {
            let own = need.orders.iter().find(|o| o.0 == shop).map_or(&words, |o| &o.1);
            let Some(page) = shop.page(own) else { continue };
            let w = ui.width(shop.name(), body.medium()) + 14.0;
            if w > row.w {
                break;
            }
            if ui.button(&format!("look at {shop}"), row.cut_left(w), shop.name(), false) {
                *pressed = Some(Pressed::Page(page));
            }
        }

        let line = &self.plan.lines[self.chosen];
        let mut tabs = rest.cut_top(24.0);
        for (is_instead, name, label) in [(false, "who has it", "Who has it"), (true, "what else fits", "What else fits")] {
            let w = ui.width(label, body.medium()) + 20.0;
            let is_on = self.stands.is_open == is_instead;
            if ui.button(name, tabs.cut_left(w), label, is_on) && !is_on {
                *pressed = Some(Pressed::Instead(is_instead));
            }
            tabs.cut_left(4.0);
        }
        rest.cut_top(4.0);
        if self.stands.is_open {
            let go = self.stands.show(ui, rest.inset(4.0, 0.0), &wanted(&need), can_change);
            *pressed = match go {
                Some(Go::Take(new)) => Some(Pressed::Exchange(new)),
                Some(Go::Sheet(page)) => Some(Pressed::Page(page)),
                None => return,
            };
            return;
        }
        if line.offers.is_empty() {
            ui.text(rest.inset(4.0, 0.0).cut_top(LINE), Side::Left, "No shop has told a price yet.", quiet());
            return;
        }
        ui.scrolled("offers", rest, |ui, at| {
            let mut rest = Area { h: 1e6, w: at.w - 8.0, ..at };
            for (i, (offer, _)) in line.offers.iter().enumerate() {
                let care = cares(offer, line);
                let row = rest.cut_top(if care.is_some() { theme::ROW + 16.0 } else { theme::ROW });
                let name = format!("offer {i}");
                let r = ui.sense(id(&*name), row);
                let is_taken = i == 0 && line.best().is_some();
                if r.hovered {
                    ui.fill(row, 0.0, theme::HOVER);
                }
                let mut row = row.inset(6.0, 0.0);
                if let Some(care) = &care {
                    let low = row.cut_bottom(18.0);
                    ui.text(low.inset(16.0, 0.0), Side::Left, care, text(theme::SMALL, theme::WARNING));
                }
                let mark = row.cut_left(16.0);
                if is_taken {
                    ui.icon(mark, crate::icons::Icon::Check, 12.0, theme::TEXT);
                }
                let style = if is_taken { body.semibold() } else { body };
                ui.text(row.cut_left(64.0), Side::Left, offer.shop.name(), style);
                let buy = offer.buy(line.missing().max(1));
                let sum = buy.map_or("no price".to_owned(), |b| money(b.sum, &offer.currency));
                ui.text(row.cut_right(100.0), Side::Right, &sum, style);
                let each = buy.map_or(String::new(), |b| format!("{} x {}", b.count, money(b.each, "")));
                ui.text(row.cut_right(118.0), Side::Right, &each, quiet());
                let stock = offer.stock.map_or("stock ?".to_owned(), |n| format!("{} there", pieces(n)));
                ui.text(row.cut_right(84.0), Side::Right, &stock, quiet());
                let number = if offer.order.is_empty() { &offer.number } else { &offer.order };
                ui.text(row, Side::Left, number, quiet());
                if r.clicked {
                    *pressed = Some(Pressed::Pick(offer.shop.clone(), offer.order.clone()));
                }
            }
            rest.y - at.y
        });
    }

    /// The first time, before any price is known.
    fn begin_here(&self, ui: &mut Ui, area: Area) {
        let rest = area.inset(theme::PADDING, 8.0);
        let words = "No prices are known yet. Save the list, upload it at a shop, and open here what the shop makes of it. Or connect a shop with its free key, then the prices come by themselves.";
        ui.fill(area, 0.0, theme::HEAD);
        ui.paragraph(rest, words, LINE, text(theme::BODY, theme::TEXT));
    }

    /// The accounts, and the lists that were read.
    fn shops(&mut self, ui: &mut Ui, at: Area, pressed: &mut Option<Pressed>) -> f32 {
        let body = text(theme::BODY, theme::TEXT);
        let mut rest = Area { h: 1e6, w: at.w - 8.0, ..at };
        let words = "Two shops let a program ask for prices with a free key of your own. The key stays on this computer. Only order numbers are sent, and only when you press “Ask the shops”.";
        let h = ui.paragraph(rest, words, LINE, quiet());
        rest.cut_top(h + 14.0);
        let mut row = rest.cut_top(theme::BUTTON);
        ui.text(row.cut_left(130.0), Side::Left, "Your country", body);
        if self.field(ui, row.cut_left(260.0), Field::Country, "Such as India or Germany", Side::Left) {
            *pressed = Some(Pressed::Field(Field::Country));
        }
        let is_known = accounts::store(&self.country).is_some();
        if !self.country.is_empty() && !is_known {
            row.cut_left(12.0);
            let words = "No store of its own. Take “Any other country”";
            ui.text(row, Side::Left, words, text(theme::SMALL, theme::WARNING));
        }
        for shop in [Shop::Farnell, Shop::Tme] {
            rest.cut_top(18.0);
            let is_on = self.accounts.shops().contains(&shop);
            let title = if shop == Shop::Farnell { "Farnell, Newark and element14" } else { "TME" };
            let mut head = rest.cut_top(theme::BUTTON);
            if is_on {
                if ui.side_button(&format!("forget {shop}"), head.cut_right(100.0), "Disconnect") {
                    *pressed = Some(Pressed::Forget(shop.clone()));
                }
                head.cut_right(12.0);
                ui.text(head.cut_right(120.0), Side::Right, "Connected", body);
            } else if ui.side_button(&format!("get key {shop}"), head.cut_right(130.0), "Get a free key") {
                *pressed = accounts::sign_up(&shop).map(|p| Pressed::Page(p.to_owned()));
            }
            ui.text(head, Side::Left, title, body.semibold());
            if is_on {
                continue;
            }
            let fields: &[(Field, &str)] = match shop {
                Shop::Farnell => &[(Field::Key, "Key")],
                _ => &[(Field::Token, "Token"), (Field::Secret, "Secret")],
            };
            for (i, (field, name)) in fields.iter().enumerate() {
                rest.cut_top(6.0);
                let mut row = rest.cut_top(theme::BUTTON);
                ui.text(row.cut_left(130.0), Side::Left, name, body);
                if self.field(ui, row.cut_left(420.0), *field, "Paste it here", Side::Left) {
                    *pressed = Some(Pressed::Field(*field));
                }
                row.cut_left(12.0);
                let is_ready = is_known && fields.iter().all(|f| !self.kept(f.0).is_empty() || self.types_in(f.0));
                if i + 1 == fields.len() && is_ready && self.news.is_none() {
                    let button = row.cut_left(110.0);
                    if ui.side_button(&format!("connect {shop}"), button, "Connect") {
                        *pressed = Some(Pressed::Connect(shop.clone()));
                    }
                }
            }
        }
        rest.cut_top(22.0);
        ui.text(rest.cut_top(24.0), Side::Left, "DigiKey, Mouser, LCSC and all others", body.semibold());
        let words = "They don’t let a program like this one ask. They all take a list, though: press “Save the list” beside your parts, upload it on the page of the shop, and drop the file that you get there on this window. Tables of Excel and CSV files work, also ones you wrote yourself.";
        let h = ui.paragraph(rest, words, LINE, quiet());
        rest.cut_top(h + 8.0);
        let mut row = rest.cut_top(theme::BUTTON);
        for shop in Shop::KNOWN {
            let label = format!("{shop}, page for lists");
            let w = ui.width(&label, body.medium()) + 18.0;
            let Some(page) = shop.list_page().filter(|_| w <= row.w && shop != Shop::Tme && shop != Shop::Farnell) else {
                continue;
            };
            if ui.side_button(&format!("lists {shop}"), row.cut_left(w), &label) {
                *pressed = Some(Pressed::Page(page.to_owned()));
            }
            row.cut_left(GAP);
        }
        for (shop, count, seen) in self.memory.lists() {
            rest.cut_top(6.0);
            let mut row = rest.cut_top(theme::BUTTON);
            if ui.side_button(&format!("forget list {shop}"), row.cut_right(100.0), "Forget it") {
                *pressed = Some(Pressed::Lists(shop.clone()));
            }
            let days = memory::now().saturating_sub(seen) / (24 * 3600);
            let when = match days {
                0 => "from today".to_owned(),
                1 => "from yesterday".to_owned(),
                n => format!("{n} days old"),
            };
            let parts = if count == 1 { "1 part".to_owned() } else { format!("{count} parts") };
            ui.text(row, Side::Left, &format!("List of {shop}: {parts}, {when}"), body);
        }
        rest.y - at.y
    }

    fn types_in(&self, field: Field) -> bool {
        self.typing.as_ref().is_some_and(|t| t.0 == field && !t.1.text().trim().is_empty())
    }

    /// Takes the keys that no button wants.
    fn hear(&mut self, ui: &mut Ui) -> (Option<Pressed>, bool) {
        let typed = std::mem::take(&mut ui.input.text);
        if let Some((_, line)) = self.typing.as_mut().filter(|_| !typed.is_empty()) {
            line.insert(&typed);
        }
        let (mut pressed, mut settles) = (None, false);
        for key in std::mem::take(&mut ui.input.keys) {
            match (key, self.typing.is_some()) {
                (Key::Escape, true) => self.typing = None,
                (Key::Enter | Key::Tab, true) => settles = true,
                (key, true) => {
                    let mods = ui.input.mods;
                    if let Some(line) = self.line() {
                        line.key(key, mods);
                    }
                }
                (Key::Escape, false) if self.at_shops => pressed = Some(Pressed::Shops(false)),
                (Key::Escape, false) => pressed = Some(Pressed::Close),
                (Key::Down, false) => self.go(1),
                (Key::Up, false) => self.go(-1),
                (Key::Enter, false) if !self.at_shops => pressed = Some(Pressed::Field(Field::Number)),
                _ => {}
            }
        }
        // A click elsewhere is an answer, too.
        if let Some((field, _)) = &self.typing
            && ui.input.pressed.is_some()
            && !ui.place(id(&*field.name())).is_some_and(|a| ui.hovers(a))
        {
            settles = true;
        }
        (pressed, settles)
    }

    fn go(&mut self, by: isize) {
        let last = self.needs.len().saturating_sub(1);
        self.chosen = self.chosen.saturating_add_signed(by).min(last);
    }
}

/// What to look for so that something can stand in for this.
fn wanted(need: &Need) -> Wanted {
    let (value, package) = (need.value.clone(), need.package.clone());
    Wanted { reference: need.references[0].clone(), value, package }
}

fn needs_of(doc: &Document) -> Vec<Need> {
    match &doc.pages {
        Some(p) => ecad_shops::needs_of_design(&p.design),
        None => ecad_shops::needs_of_board(&doc.board),
    }
}

impl App {
    /// The half that says what to buy: the schematic, if there is one.
    pub(crate) fn says_what_to_buy(&self) -> Option<&Document> {
        self.halves().find(|d| d.is_schematic()).or(self.doc.as_ref())
    }

    /// Opens the page with the parts to buy.
    pub(crate) fn open_buying(&mut self) {
        self.settle();
        self.cancel_move();
        let Some(needs) = self.says_what_to_buy().map(needs_of) else { return };
        self.palette = None;
        self.chooser = None;
        self.prefs_open = false;
        let folder = self.own_parts().map(|s| s.folder().join("shops"));
        let (accounts, mut trouble) = match Accounts::open(folder.clone()) {
            Ok(all) => (all, Vec::new()),
            Err(why) => (Accounts::default(), vec![why]),
        };
        let drawer = Drawer::open(folder.clone());
        trouble.extend(drawer.as_ref().err().cloned());
        let store = accounts.farnell.as_ref().and_then(|a| accounts::store(&a.store)).map(|s| s.1);
        let mut buying = Buying {
            needs,
            plan: Plan::default(),
            memory: Memory::open(folder),
            drawer,
            accounts,
            boards: self.boards_to_buy.max(1),
            way: Way::Cheapest,
            picks: self.picked_offers.clone(),
            chosen: 0,
            at_shops: false,
            country: store.or_else(accounts::here).unwrap_or_default().to_owned(),
            key: String::new(),
            token: String::new(),
            secret: String::new(),
            typing: None,
            news: None,
            asked: (0, 0),
            trouble,
            tall: 420.0,
            stands: Stands::default(),
        };
        buying.reckon();
        self.buying = Some(buying);
        self.hover(None);
    }

    /// The parts to buy as the page shows them: what it is, how many, and where it costs how much.
    pub fn shown_parts_to_buy(&self) -> Option<Vec<ToBuy>> {
        let b = self.buying.as_ref()?;
        let one = |(need, line): (&Need, &Choice)| {
            let best = line.best().map(|(o, b)| (o.shop.name().to_owned(), b.sum));
            (need.title().to_owned(), line.missing(), best)
        };
        Some(b.needs.iter().zip(&b.plan.lines).map(one).collect())
    }

    /// Opens the page with what can stand in for a part of the schematic.
    pub(crate) fn open_stand_ins(&mut self, reference: &str) {
        self.open_buying();
        let Some(b) = &mut self.buying else { return };
        match b.needs.iter().position(|n| n.references.iter().any(|r| r == reference)) {
            Some(at) => {
                b.chosen = at;
                b.stands.is_open = true;
            }
            None => {
                self.buying = None;
                self.tell(format!("{reference} is not a part to buy"), false);
            }
        }
    }

    /// What can stand in for the chosen part, and whether nothing is worse. For tests.
    pub fn shown_stand_ins(&self) -> Option<Vec<(String, bool)>> {
        let b = self.buying.as_ref().filter(|b| b.stands.is_open && !b.stands.is_looking())?;
        Some(b.stands.names())
    }

    /// Looks for what can stand in for the chosen part, while that is open.
    fn look_for_stand_ins(&mut self) {
        let Some(mut b) = self.buying.take() else { return };
        b.stands.hear();
        if let Some(need) = b.needs.get(b.chosen).filter(|_| b.stands.is_open) {
            let design = self.says_what_to_buy().and_then(|d| d.pages.as_ref()).map(|p| &p.design);
            let folder = self.says_what_to_buy().and_then(|d| d.path.parent()).unwrap_or(Path::new("")).to_owned();
            let (own, wake) = (self.own_parts.clone(), self.wake.clone());
            let libraries = move || crate::shelf::libraries(&folder, own.as_deref());
            b.stands.want(wanted(need), design, libraries, |work| self.compute.pool.spawn(work), move || wake());
        }
        self.buying = Some(b);
    }

    /// Whether a shop is being asked.
    pub fn is_asking_shops(&self) -> bool {
        self.buying.as_ref().is_some_and(|b| b.news.is_some())
    }

    fn hear_shops(&mut self) {
        let Some(b) = &mut self.buying else { return };
        let Some(news) = &b.news else { return };
        let mut all = Vec::new();
        let is_over = loop {
            match news.try_recv() {
                Ok(new) => all.push(new),
                Err(e) => break e == TryRecvError::Disconnected,
            }
        };
        let mut said = None;
        for news in all {
            match news {
                News::Told(shop, number, offers) => {
                    b.memory.learn(&shop, &number, offers, memory::now());
                    b.asked.0 += 1;
                }
                News::Done(wrong) => {
                    (b.news, b.trouble) = (None, wrong);
                    if let Err(e) = b.memory.save() {
                        b.trouble.push(format!("The prices could not be kept: {}", unwritten(&e)));
                    }
                }
                News::Tried(shop, result) => {
                    b.news = None;
                    match result.and_then(|()| b.accounts.save().map_err(|e| unwritten(&e))) {
                        Ok(()) => {
                            (b.key, b.token, b.secret) = Default::default();
                            b.trouble.clear();
                            said = Some(format!("{shop} is connected"));
                        }
                        Err(why) => {
                            b.accounts.remove(&shop);
                            b.trouble = vec![why];
                        }
                    }
                }
            }
        }
        if is_over && b.news.take().is_some() {
            b.trouble = vec![format!("The shops could not be asked: {FAULT}")];
        }
        b.reckon();
        if let Some(words) = said {
            self.tell(words, false);
        }
    }

    /// Work on a thread of its own: it mostly waits, and must not keep others from working.
    fn ask_apart(&mut self, work: impl FnOnce(&dyn Fn(News) -> bool) + Send + 'static) {
        let Some(b) = &mut self.buying else { return };
        let (send, news) = channel();
        let wake = self.wake.clone();
        b.news = Some(news);
        std::thread::spawn(move || {
            work(&|n| {
                let is_heard = send.send(n).is_ok();
                wake();
                is_heard
            });
        });
    }

    /// Reads a list of a shop that was dropped or chosen. `false` if this page is not open.
    pub(crate) fn take_shop_list(&mut self, file: &Path) -> bool {
        let Some(b) = self.buying.as_mut().filter(|_| table::is_table(file)) else { return false };
        let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let read = std::fs::read(file).map_err(|e| format!("{name} can't be read: {}", crate::unread::on_disk(&e)));
        match read.and_then(|bytes| table::read(&name, &bytes, memory::now())) {
            Ok(read) => {
                let shop = read.offers[0].shop.clone();
                let priced = read.offers.iter().filter(|o| !o.steps.is_empty() || o.stock.is_some()).count();
                b.memory.take(read.offers);
                b.trouble.clear();
                if let Err(e) = b.memory.save() {
                    b.trouble.push(format!("The prices could not be kept: {}", unwritten(&e)));
                }
                b.at_shops = false;
                b.reckon();
                let used = b.needs.iter().filter(|n| b.memory.offers(n).any(|o| o.shop == shop)).count();
                let words = match (priced, used) {
                    (0, _) => format!("{name} has no prices in it. It is a list to ask for them"),
                    (_, 0) => format!("{name} was read, but none of its parts are in this design"),
                    (_, 1) => format!("{shop}: 1 of your parts is in this list"),
                    (_, n) => format!("{shop}: {n} of your parts are in this list"),
                };
                self.tell(words, priced == 0 || used == 0);
            }
            Err(why) => b.trouble = vec![why],
        }
        true
    }

    /// Changes the symbols of parts in the schematic, and looks at what is to buy again.
    fn change_parts(
        &mut self,
        what: &'static str,
        all: &[(Vec<String>, String, String)],
        change: impl Fn(&mut Edit, &Place, &str, &str) -> Result<(), EditError>,
    ) -> bool {
        if self.refuses() {
            return false;
        }
        let shown = self.doc.as_mut().filter(|d| d.is_schematic());
        let Some(doc) = shown.or(self.other.as_mut().map(|o| &mut o.doc).filter(|d| d.is_schematic())) else {
            return false;
        };
        let changed = doc.change_design(what, |pages, _| {
            for (references, number, maker) in all {
                for place in need::places(pages.design(), references) {
                    change(&mut pages.page(place.page), &place, number, maker)?;
                }
            }
            Ok(None)
        });
        let is_done = changed.is_ok();
        match changed {
            Ok(()) => {
                self.behind = true;
                self.after_change();
            }
            Err(e) => self.tell(format!("The schematic could not be changed: {e}"), true),
        }
        let needs = self.says_what_to_buy().map(needs_of).unwrap_or_default();
        if let Some(b) = &mut self.buying {
            let was = b.needs.get(b.chosen).map(|n| n.references[0].clone());
            b.needs = needs;
            // It can stand elsewhere now, together with others that are the same.
            let at = was.and_then(|r| b.needs.iter().position(|n| n.references.contains(&r)));
            b.chosen = at.unwrap_or(b.chosen);
            b.reckon();
        }
        is_done
    }

    /// Writes order numbers into the symbols, and their maker where one is known.
    fn write_numbers(&mut self, all: &[(Vec<String>, String, String)]) -> bool {
        self.change_parts("Give an order number", all, |page, place, number, maker| {
            page.set_field(place.symbol, &place.number, number)?;
            if !maker.is_empty() {
                page.set_field(place.symbol, &place.maker, maker)?;
            }
            Ok(())
        })
    }

    /// Writes the list to order by into the file that was chosen.
    pub(crate) fn save_order(&mut self, mut file: PathBuf) {
        let Some(b) = &self.buying else { return };
        if !file.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv")) {
            file.as_mut_os_string().push(".csv");
        }
        let shop = if let Way::Only(shop) = &b.way { Some(shop) } else { None };
        let (words, left_out) = order::list(&b.needs, &b.plan, shop);
        let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        match std::fs::write(&file, words) {
            Ok(()) if left_out.is_empty() => {
                self.tell(format!("{name} is ready. Upload it on the page of a shop"), false);
            }
            Ok(()) => {
                let words = format!("{name} is ready, without {}: no order number", some(&left_out));
                self.tell(words, false);
            }
            Err(e) => self.tell(format!("{name} could not be written: {}", unwritten(&e)), true),
        }
    }

    pub(crate) fn show_buying(&mut self, window: Area) {
        self.hear_shops();
        self.look_for_stand_ins();
        let Some(mut b) = self.buying.take() else { return };
        let can_change = self.halves().any(Document::is_schematic) && !self.looks_only();
        let ui = &mut self.ui;
        ui.covered = true;
        ui.fill(window, 0.0, Color::hex(0).fade(0.45));
        let (mut pressed, settles) = b.hear(ui);
        let mut number = if settles { b.settle() } else { None };

        let w = WIDE.min(window.w - 24.0);
        let most = window.h - 24.0;
        let has_prices = !b.plan.sums.is_empty() || b.plan.lines.iter().any(|l| !l.offers.is_empty());
        let intro = if has_prices || b.needs.is_empty() { 0.0 } else if w >= WIDE { 34.0 } else { 52.0 };
        let trouble = b.trouble.join(". ");
        let warn = if trouble.is_empty() { 0.0 } else { 28.0 };
        let list = b.needs.len().max(1) as f32 * (theme::ROW + 4.0);
        // The head, the wishes and the names of the columns, and the foot with the sums.
        let (head, foot) = (28.0 + 8.0, 44.0);
        let fixed = 36.0 + head + warn + foot;
        let inside = if b.at_shops { b.tall } else { 34.0 + intro + 24.0 + list + DETAIL };
        let h = (fixed + inside).min(most);
        let area = Area::new((window.w - w) / 2.0, ((window.h - h) * 0.4).max(8.0), w, h);
        ui.panel(area);
        let mut rest = area.inset(24.0, 18.0);
        let body = text(theme::BODY, theme::TEXT);
        let title = if b.at_shops { "Shops" } else { "Parts to buy" };
        let mut row = rest.cut_top(28.0);
        if b.asked.1 > 0 && b.news.is_some() {
            let words = format!("{} of {} answers", b.asked.0, b.asked.1);
            ui.text(row.cut_right(200.0), Side::Right, &words, quiet());
        }
        ui.text(row, Side::Left, title, text(theme::TITLE, theme::TEXT).semibold());
        rest.cut_top(8.0);
        if !trouble.is_empty() {
            ui.text(rest.cut_top(warn), Side::Left, &trouble, text(theme::BODY, theme::WARNING));
        }
        let mut foot = rest.cut_bottom(foot);
        foot.cut_top(14.0);

        if b.at_shops {
            let mut now = 0.0;
            ui.scrolled("shops", rest, |ui, at| {
                now = b.shops(ui, at, &mut pressed);
                now
            });
            if (now - b.tall).abs() > 0.5 {
                b.tall = now;
                ui.moving = true;
            }
            if ui.side_button("back to parts", foot.cut_left(140.0), "Back to the parts") {
                pressed = Some(Pressed::Shops(false));
            }
        } else if b.needs.is_empty() {
            ui.text(rest, Side::Left, "This design has no parts to buy yet. Place some first.", text(theme::BODY, theme::QUIET));
        } else {
            let mut row = rest.cut_top(34.0);
            row.cut_bottom(8.0);
            b.wishes(ui, row, can_change, &mut pressed);
            if intro > 0.0 {
                b.begin_here(ui, rest.cut_top(intro));
            }
            let names = rest.cut_top(24.0);
            ui.fill(names, 0.0, theme::HEAD);
            let mut names = names.inset(theme::PADDING, 0.0);
            for (i, (name, w)) in COLUMNS.iter().enumerate().rev() {
                let cell = names.cut_right(*w);
                let (cell, side) = if i == 5 { (cell.inset(12.0, 0.0), Side::Left) } else { (cell, Side::Right) };
                ui.text(cell, side, name, quiet());
            }
            ui.text(names.cut_left(118.0), Side::Left, "Parts", quiet());
            ui.text(names, Side::Left, "Order number or value", quiet());
            let detail = rest.cut_bottom(DETAIL.min(rest.h * 0.6));
            let before = b.chosen;
            ui.scrolled("parts to buy", rest, |ui, at| b.list(ui, at, &mut pressed));
            b.detail(ui, detail, can_change, &mut pressed);
            if b.chosen != before {
                ui.moving = true;
            }
        }

        let asks = b.news.is_some();
        if ui.main_button("Done", foot.cut_right(80.0)) {
            pressed = Some(Pressed::Close);
        }
        if !b.at_shops && !b.needs.is_empty() {
            foot.cut_right(GAP);
            if ui.side_button("save order", foot.cut_right(110.0), "Save the list…") {
                pressed = Some(Pressed::Save);
            }
            foot.cut_right(GAP);
            if ui.side_button("open shop list", foot.cut_right(150.0), "Open a shop’s list…") {
                pressed = Some(Pressed::Open);
            }
            foot.cut_right(GAP);
            let has_account = !b.accounts.shops().is_empty();
            if asks {
                ui.text(foot.cut_right(120.0), Side::Right, "Asking…", text(theme::BODY, theme::QUIET));
            } else if has_account {
                if ui.side_button("ask shops", foot.cut_right(110.0), "Ask the shops") {
                    pressed = Some(Pressed::Ask);
                }
                foot.cut_right(GAP);
            }
            if !asks {
                let label = if has_account { "Shops…" } else { "Connect a shop…" };
                let w = if has_account { 70.0 } else { 130.0 };
                if ui.side_button("shops", foot.cut_right(w), label) {
                    pressed = Some(Pressed::Shops(true));
                }
            }
            foot.cut_right(16.0);
            let sums: Vec<String> = b.plan.total().iter().map(|(c, s)| money(*s, c)).collect();
            let none = b.plan.without_price();
            let mut top = foot;
            if !sums.is_empty() {
                let words = format!("Together {}", sums.join(" and "));
                ui.text(top.cut_top(15.0), Side::Left, &words, body.semibold());
                let more = match none {
                    0 if b.plan.sums.len() > 1 => format!("from {} shops, without shipping", b.plan.sums.len()),
                    0 => "without shipping and tax".to_owned(),
                    n => format!("{n} of {} kinds have no price yet", b.needs.len()),
                };
                ui.text(top, Side::Left, &more, quiet());
            }
        }
        // TME wants these words beside its prices.
        if b.plan.lines.iter().flat_map(|l| &l.offers).any(|o| o.0.shop == Shop::Tme) && !b.at_shops {
            let low = Area { y: area.bottom() - 17.0, h: 14.0, ..area.inset(24.0, 0.0) };
            ui.text(low, Side::Left, tme::CREDIT, text(theme::SMALL, theme::FAINT));
        }

        let (boards, picks) = (b.boards, b.picks.clone());
        // What is typed counts before what is pressed.
        if pressed.is_some() && b.typing.is_some() {
            number = number.or(b.settle());
        }
        self.buying = Some(b);
        (self.boards_to_buy, self.picked_offers) = (boards, picks);
        if let Some(number) = number {
            let need = self.buying.as_ref().and_then(|b| b.needs.get(b.chosen));
            if let Some(references) = need.map(|n| n.references.clone()) {
                self.write_numbers(&[(references, number, String::new())]);
            }
        }
        if let Some(pressed) = pressed {
            self.press_in_buying(pressed, can_change);
        }
    }

    fn press_in_buying(&mut self, pressed: Pressed, can_change: bool) {
        let Some(b) = &mut self.buying else { return };
        match pressed {
            Pressed::Field(Field::Number) if !can_change => {}
            Pressed::Field(field) => b.begin(field),
            Pressed::Way(way) => {
                b.way = way;
                b.picks.clear();
                b.reckon();
            }
            Pressed::Pick(shop, number) => {
                if let Some(need) = b.needs.get(b.chosen) {
                    b.picks.insert(need.key(), (shop, number));
                }
                b.reckon();
            }
            Pressed::Take | Pressed::Fill => {
                let is_all = matches!(pressed, Pressed::Fill);
                let of = b.needs.iter().enumerate().filter(|(i, _)| is_all || *i == b.chosen);
                let found = of.filter_map(|(_, n)| Some((n.references.clone(), n.suggestion()?.0)));
                let all: Vec<_> = found.map(|(r, o)| (r, o.number, o.maker.to_owned())).collect();
                if self.write_numbers(&all) && is_all {
                    let kinds = if all.len() == 1 { "1 kind of part has".to_owned() } else { format!("{} kinds of parts have", all.len()) };
                    self.tell(format!("{kinds} an order number now. Undo takes them back"), false);
                }
            }
            Pressed::Instead(on) => {
                b.stands.is_open = on;
                self.ui.moving = true;
            }
            Pressed::Exchange(new) => {
                let Some(need) = b.needs.get(b.chosen) else { return };
                let references = need.references.clone();
                let source = match b.stands.symbol(&new) {
                    Ok(symbol) => symbol,
                    Err(why) => return self.tell(format!("{} could not be read: {why}", new.name), true),
                };
                let is = if references.len() == 1 { "is" } else { "are" };
                let words = format!("{} {is} {} now. Undo brings the old part back", some(&references), new.name);
                let all = [(references, String::new(), String::new())];
                if self.change_parts("Take another part", &all, |page, place, _, _| {
                    ecad_instead::put(page, place.symbol, &new, &source.doc, &place.of_buying)
                }) {
                    self.tell(words, false);
                }
            }
            Pressed::LeaveOut => {
                let Some(need) = b.needs.get(b.chosen) else { return };
                let references = need.references.clone();
                let words = format!("{} left out of the parts list. Undo brings it back", some(&references));
                let all = [(references, String::new(), String::new())];
                if self.change_parts("Leave out of the parts list", &all, |page, place, _, _| {
                    page.change(place.symbol, |doc| set_value(doc, place.symbol, "in_bom", "no"))?
                }) {
                    self.tell(words, false);
                }
            }
            Pressed::Page(page) => self.requests.push(Request::Show(page.into())),
            Pressed::Open => self.requests.push(Request::ChooseShopList),
            Pressed::Save => {
                let name = self.says_what_to_buy().and_then(|d| d.path.file_stem());
                let name = name.unwrap_or_default().to_string_lossy().into_owned();
                self.requests.push(Request::NameOrder(name));
            }
            Pressed::Shops(on) => {
                b.at_shops = on;
                b.trouble.clear();
            }
            Pressed::Lists(shop) => {
                b.memory.drop_files(&shop);
                if let Err(e) = b.memory.save() {
                    b.trouble = vec![unwritten(&e)];
                }
                b.reckon();
            }
            Pressed::Forget(shop) => {
                b.accounts.remove(&shop);
                if let Err(e) = b.accounts.save() {
                    b.trouble = vec![unwritten(&e)];
                }
            }
            Pressed::Connect(shop) => {
                let Some(store) = accounts::store(&b.country).map(|s| s.0) else { return };
                match shop {
                    Shop::Tme => b.accounts.tme = Some(Tme::new(b.token.clone(), b.secret.clone(), store)),
                    _ => b.accounts.farnell = Some(Farnell { key: b.key.clone(), store: store.to_owned() }),
                }
                (b.asked, b.trouble) = ((0, 0), Vec::new());
                let all = b.accounts.clone();
                self.ask_apart(move |send| {
                    let result = ecad_shops::ask::try_out(&all, &shop);
                    send(News::Tried(shop, result));
                });
            }
            Pressed::Ask => {
                let count = |s: &Shop| {
                    let (a, own) = ecad_shops::ask::questions(&b.needs, s, &b.memory);
                    a.len() + own.len()
                };
                let all: usize = b.accounts.shops().iter().map(count).sum();
                if all == 0 {
                    return self.tell("The shops were asked today already, or no part has an order number".to_owned(), false);
                }
                (b.asked, b.trouble) = ((0, all), Vec::new());
                let (needs, accounts, memory) = (b.needs.clone(), b.accounts.clone(), b.memory.clone());
                self.ask_apart(move |send| {
                    let wrong = ecad_shops::ask::ask(&needs, &accounts, &memory, &mut |shop, number, offers| {
                        send(News::Told(shop.clone(), number.to_owned(), offers))
                    });
                    send(News::Done(wrong));
                });
            }
            Pressed::Close => self.buying = None,
        }
    }
}

