//! What the drawings say in words.

use crate::table::Table;
use ecad_board::{Board, Layer};
use ecad_shape::Stack;
use ecad_stackup::Pressing;

/// For the title block.
pub struct About {
    pub name: String,
    pub company: String,
    pub revision: String,
    pub date: String,
    /// How many layers, and how thick.
    pub made_of: String,
}

impl About {
    pub fn new(board: &Board, name: &str, date: &str) -> About {
        let field = |what: &str| {
            let found = board.title_block.iter().find(|(k, v)| k.eq_ignore_ascii_case(what) && !v.trim().is_empty());
            found.map(|(_, v)| ecad_scene::shown(v, board, None, "").trim().to_owned())
        };
        About {
            name: field("title").unwrap_or_else(|| name.to_owned()),
            company: field("company").unwrap_or_default(),
            revision: field("revision").or_else(|| field("rev")).unwrap_or_default(),
            date: field("issue_date").or_else(|| field("date")).unwrap_or_else(|| date.to_owned()),
            made_of: {
                let copper = board.layers.iter().filter(|l| l.layer.is_copper()).count();
                format!("{copper} layers, {} mm", mm(of(board.thickness)))
            },
        }
    }
}

/// Without zeros at the end.
pub fn mm(v: f64) -> String {
    let text = format!("{v:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0".to_owned() } else { text.to_owned() }
}

pub fn of(v: i32) -> f64 {
    f64::from(v) / 1e6
}

/// What the board is made of, from the front to the back, and whether somebody chose it.
pub fn layers(board: &Board) -> (Table, bool) {
    let doc = &board.doc;
    let title = "Layers, from the front".to_owned();
    let name = |l: Layer| {
        let def = board.layers.iter().find(|d| d.layer == l);
        def.and_then(|d| d.user_name.clone()).unwrap_or_else(|| l.name())
    };
    let stackup = doc.find(doc.root(), "setup").and_then(|n| doc.find(n, "stackup"));
    let is_chosen = ecad_board::has_chosen_stack(doc);
    let Some(stackup) = stackup.filter(|_| is_chosen) else {
        let copper: Vec<Layer> = Stack::new(board).copper().collect();
        let rows = copper.iter().enumerate();
        let rows = rows.map(|(i, l)| vec![(i + 1).to_string(), name(*l), "copper".to_owned()]).collect();
        return (Table { title, head: vec!["", "Layer", "Made of"], rows }, false);
    };
    let mut rows = Vec::new();
    let mut number = 0;
    for n in doc.find_all(stackup, "layer") {
        let word = |what: &str| {
            let found = doc.find(n, what).and_then(|w| doc.arg(w, 0));
            found.map(|a| doc.text(a).into_owned()).filter(|t| !t.is_empty())
        };
        let layer = doc.arg(n, 0).and_then(|a| Layer::from_name(&doc.text(a)));
        if matches!(layer, Some(Layer::F_PASTE | Layer::B_PASTE)) {
            // The factory of the board puts no paste on it.
            continue;
        }
        let is_copper = layer.is_some_and(Layer::is_copper);
        number += usize::from(is_copper);
        // One entry can stand for several sheets, each with its own thickness.
        let thick = doc.find_all(n, "thickness").filter_map(|t| doc.raw(doc.arg(t, 0)?).trim_matches('"').parse::<f64>().ok());
        let thick: f64 = thick.sum();
        let kind = word("type").unwrap_or_default();
        let made = match (word("material"), word("color")) {
            (Some(m), Some(c)) => format!("{m}, {c}"),
            (Some(m), None) if is_copper || m.eq_ignore_ascii_case(&kind) => m,
            (Some(m), None) => format!("{m} {kind}"),
            (None, Some(c)) => c,
            (None, None) => kind.clone(),
        };
        rows.push(vec![
            if is_copper { number.to_string() } else { String::new() },
            layer.map_or(String::new(), name),
            made,
            if thick > 0.0 { mm(thick) } else { String::new() },
            word("epsilon_r").unwrap_or_default(),
        ]);
    }
    (Table { title, head: vec!["", "Layer", "Made of", "Thick", "Er"], rows }, true)
}

/// All holes by their run and size.
pub fn holes(board: &Board) -> Vec<Table> {
    let runs = ecad_fab::drill_runs(board).into_iter().filter(|r| !r.tools.is_empty());
    runs.map(|run| {
        let row = |t: &ecad_fab::DrillTool| {
            let slots = t.holes.iter().filter(|(a, b)| a != b).count();
            let count = match (t.holes.len() - slots, slots) {
                (n, 0) => n.to_string(),
                (0, 1) => "1 slot".to_owned(),
                (0, s) => format!("{s} slots"),
                (n, 1) => format!("{n} + 1 slot"),
                (n, s) => format!("{n} + {s} slots"),
            };
            let inside = if t.plated { "yes" } else { "no" };
            vec![mm(of(t.diameter)), count, inside.to_owned(), t.usage.to_owned()]
        };
        Table {
            title: run.title.clone(),
            head: vec!["Diameter", "Count", "Copper inside", "Used for"],
            rows: run.tools.iter().map(row).collect(),
        }
    })
    .collect()
}

/// What the factory has to know and the pictures don't show.
pub fn notes(board: &Board, size: Option<[f64; 2]>, is_chosen: bool) -> Vec<String> {
    let doc = &board.doc;
    let setup = doc.find(doc.root(), "setup").and_then(|n| doc.find(n, "stackup"));
    let word = |what: &str| {
        let found = setup.and_then(|n| doc.find(n, what)).and_then(|w| doc.arg(w, 0));
        found.map(|a| doc.text(a).into_owned()).filter(|t| !t.is_empty() && t != "None" && t != "none")
    };
    let mut out = Vec::new();
    let copper = board.layers.iter().filter(|l| l.layer.is_copper()).count();
    let thick = mm(of(board.thickness));
    out.push(match size {
        Some([w, h]) => format!("{} × {} mm, {thick} mm thick, {copper} copper layers.", mm(w), mm(h)),
        None => format!("{thick} mm thick, {copper} copper layers. The outline is not closed yet."),
    });
    if !is_chosen {
        out.push("The layers are free to be chosen by the factory.".to_owned());
    }
    if word("dielectric_constraints").as_deref() == Some("yes") {
        out.push("The thickness and material of the insulation have to be kept, as fast signals need them.".to_owned());
    }
    if let Some(finish) = word("copper_finish") {
        out.push(format!("Surface of the pads: {finish}."));
    }
    let widest = |v: Option<i32>| v.map(|v| mm(of(v)));
    let track = widest(board.tracks.iter().map(|t| t.width).filter(|w| *w > 0).min());
    let pads = board.footprints.iter().flat_map(|f| &f.pads).filter_map(|p| p.drill);
    let drills = pads.map(|d| if d.slot { d.size.x.min(d.size.y) } else { d.size.x });
    let drill = widest(drills.chain(board.vias.iter().map(|v| v.drill)).filter(|d| *d > 0).min());
    match (track, drill) {
        (Some(t), Some(d)) => out.push(format!("Narrowest track {t} mm, smallest hole {d} mm.")),
        (Some(t), None) => out.push(format!("Narrowest track {t} mm.")),
        (None, Some(d)) => out.push(format!("Smallest hole {d} mm.")),
        (None, None) => {}
    }
    out.extend(Pressing::of(board).says().map(|s| if s.ends_with('.') { s } else { format!("{s}.") }));
    if word("edge_plating").as_deref() == Some("yes") {
        out.push("The edge of the board gets copper.".to_owned());
    }
    match word("edge_connector").as_deref() {
        Some("bevelled") => out.push("The edge with the contacts is bevelled.".to_owned()),
        Some("yes") => out.push("There are contacts at the edge.".to_owned()),
        _ => {}
    }
    out.push("Sizes are of the finished board. Where this drawing and the Gerber files differ, the Gerber files count.".to_owned());
    out
}
