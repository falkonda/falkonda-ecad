//! Selects all things that are like the selected ones, so that they can be changed at once.

use crate::app::App;
use crate::document::{Document, Target};
use crate::facts::Unit;
use crate::pages::What;
use crate::properties::Menu;
use crate::settings::Setting;
use crate::ui::Area;
use ecad_scene::Source;
use std::collections::HashSet;

/// What things have in common, and the settings that tell.
type Way = (&'static str, &'static [By]);

#[derive(Clone, Copy, PartialEq)]
enum By {
    Value,
    Footprint,
    /// Those before the number.
    Letters,
    Words,
    Width,
    Layer,
    Diameter,
    Hole,
    Size,
}

impl By {
    fn setting(self) -> Setting {
        match self {
            By::Value => Setting::Value,
            By::Footprint => Setting::Field("Footprint".to_owned()),
            By::Letters => Setting::Reference,
            By::Words => Setting::Words,
            By::Width => Setting::Width,
            By::Layer => Setting::Layer,
            By::Diameter => Setting::Diameter,
            By::Hole => Setting::Hole,
            By::Size => Setting::Size,
        }
    }
}

/// Only things of the same sort can be alike.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Sort {
    Part,
    Label,
    Track,
    Via,
    Shape,
    Text,
}

/// The letters before the number of a part.
fn letters(reference: &str) -> &str {
    reference.trim_end_matches(|c: char| c.is_ascii_digit() || c == '?')
}

impl Sort {
    fn ways(self, on_page: bool) -> &'static [Way] {
        use By::*;
        match self {
            Sort::Part => &[
                ("value and footprint", &[Value, Footprint]),
                ("value", &[Value]),
                ("footprint", &[Footprint]),
                ("letters", &[Letters]),
            ],
            Sort::Label => &[("name", &[Words])],
            Sort::Track => &[("width", &[Width]), ("width and layer", &[Width, Layer]), ("layer", &[Layer])],
            Sort::Via => &[("size", &[Diameter, Hole])],
            Sort::Shape => &[("layer and width", &[Layer, Width]), ("layer", &[Layer])],
            Sort::Text if on_page => &[("size", &[Size])],
            Sort::Text => &[("size", &[Size]), ("layer", &[Layer]), ("size and layer", &[Size, Layer])],
        }
    }
}

impl Document {
    fn sort(&self, t: Target) -> Option<Sort> {
        match (t, &self.pages) {
            (Target::Part(p), Some(pages)) => match pages.owner(p) {
                crate::pages::Owner::Symbol(_) => Some(Sort::Part),
                crate::pages::Owner::Label(_) => Some(Sort::Label),
                _ => None,
            },
            (Target::Part(_), None) => Some(Sort::Part),
            (Target::Item(i), Some(pages)) => match self.item(i).source {
                s @ Source::Node(n) if pages.is_text(s) && matches!(pages.what(n), Some(What::Drawing(_))) => Some(Sort::Text),
                _ => None,
            },
            (Target::Item(i), None) => match self.item(i).source {
                Source::Track(_) => Some(Sort::Track),
                Source::Via(_) => Some(Sort::Via),
                Source::Shape(_) => Some(Sort::Shape),
                Source::Text(_) => Some(Sort::Text),
                _ => None,
            },
            (Target::Net(_), _) => None,
        }
    }

    fn key(&self, t: Target, way: &[By]) -> Vec<String> {
        let say = |by: &By| {
            let words = self.setting(t, &by.setting(), Unit::Millimetre);
            if *by == By::Letters { letters(&words).to_owned() } else { words }
        };
        way.iter().map(say).collect()
    }

    /// Whether what is selected is of one sort that can be alike.
    pub(crate) fn has_alike(&self) -> bool {
        let mut sorts = self.selection.iter().filter_map(|t| self.sort(*t));
        sorts.next().is_some_and(|first| sorts.all(|s| s == first))
    }

    /// The ways to select more of what is selected: in words, and what is selected then.
    pub fn alike(&self) -> Vec<(String, Vec<Target>)> {
        let sorts: HashSet<Sort> = self.selection.iter().filter_map(|t| self.sort(*t)).collect();
        let mut sorts = sorts.into_iter();
        let (Some(sort), None) = (sorts.next(), sorts.next()) else { return Vec::new() };
        let chosen: Vec<Target> = self.selection.iter().copied().filter(|t| self.sort(*t).is_some()).collect();
        let is_free = |i: &u32| self.part_of(*i).is_none();
        let parts = (0..self.part_total() as u32).map(Target::Part);
        let items = (0..self.scene.items.len() as u32).filter(is_free).map(Target::Item);
        let all: Vec<Target> = parts.chain(items).filter(|t| self.sort(*t) == Some(sort)).collect();
        let mut out: Vec<(String, Vec<Target>)> = Vec::new();
        for (words, way) in sort.ways(self.is_schematic()) {
            let keys: HashSet<Vec<String>> = chosen.iter().map(|t| self.key(*t, way)).collect();
            // Nothing in common is nothing said.
            if keys.iter().all(|k| k.iter().all(String::is_empty)) {
                continue;
            }
            let found: Vec<Target> = all.iter().copied().filter(|t| keys.contains(&self.key(*t, way))).collect();
            if found.len() > chosen.len() && !out.iter().any(|o| o.1 == found) {
                let which = match (keys.len(), *words, keys.iter().next()) {
                    (1, "letters", Some(k)) => format!("All {}: {}", k[0], found.len()),
                    (_, "letters", _) => format!("Same kind of part: {}", found.len()),
                    _ => format!("Same {words}: {}", found.len()),
                };
                out.push((which, found));
            }
        }
        out
    }
}

impl App {
    /// Shows what there is to choose from, or selects it if there is only one way.
    pub(crate) fn offer_alike(&mut self, under: Option<Area>) {
        let Some(doc) = &self.doc else { return };
        if doc.selection.is_empty() {
            return self.tell("Select something first, then all that are like it".to_owned(), false);
        }
        let mut ways = doc.alike();
        if ways.is_empty() {
            let place = if doc.is_schematic() { "on this sheet" } else { "on the board" };
            return self.tell(format!("Nothing else {place} is like this"), false);
        }
        if ways.len() == 1 {
            return self.select(ways.remove(0).1);
        }
        let [w, h] = self.camera.size().map(|v| v as f32 / self.ui.scale);
        let middle = Area::new(w / 2.0 + 130.0, h * 0.3, 0.0, 0.0);
        self.menu = Some(Menu::of_alike(under.unwrap_or(middle), ways.into_iter().map(|w| w.0).collect()));
    }

    pub(crate) fn select_alike(&mut self, option: &str) {
        let Some(doc) = &self.doc else { return };
        if let Some((_, all)) = doc.alike().into_iter().find(|w| w.0 == option) {
            self.select(all);
        }
    }
}
