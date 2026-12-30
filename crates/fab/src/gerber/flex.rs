//! Files that only a board with flexible parts has: where it can be bent, where it is bent, and its stiffeners.

use super::attribute::Meta;
use super::writer::{Path, Writer};
use super::{GerberOptions, header, plain};
use crate::{File, Job};
use ecad_board::Layer;
use ecad_flex::{Flex, Stiffener};
use ecad_geom::{Nm, format_mm};
use ecad_poly::PolySet;

/// How wide lines are drawn.
const LINE: Nm = 100_000;

/// A file with what it is for, as the job file has it.
pub(super) struct Extra {
    pub file: File,
    pub function: String,
}

/// Areas with their holes, as one outline each.
fn fill(w: &mut Writer, area: &PolySet) {
    let mut area = area.clone();
    area.fracture();
    for p in &area.polygons {
        w.area(Path::closed(&p.outline), &Meta::default());
    }
}

/// `Back FR4 0.4 mm`: what is glued on in one go.
fn kind(s: &Stiffener) -> String {
    let side = if s.side == Layer::B_CU { "Back" } else { "Front" };
    format!("{side} {} {} mm", s.material.name(), format_mm(s.thickness))
}

pub(super) fn files(job: &Job, options: &GerberOptions) -> Vec<Extra> {
    let flex = Flex::of(job.board);
    if flex.is_none() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut add = |name: &str, function: &str, draw: &dyn Fn(&mut Writer)| {
        let mut w = Writer::new(options.origin);
        draw(&mut w);
        let function = format!("Other,{}", plain(function));
        let text = w.finish(header(job, &function, ""));
        let name = format!("{}-{}.gbr", job.name, name.replace([' ', '/'], "_"));
        out.push(Extra { file: File { name, text }, function });
    };
    let parts: Vec<_> = flex.areas.iter().filter(|a| a.node.is_some()).collect();
    if !parts.is_empty() {
        add("Flexible", "Flexible parts", &|w| parts.iter().for_each(|a| fill(w, &a.area)));
    }
    if !flex.bends.is_empty() {
        // The line that it is bent along, and the strip that is curved then.
        add("Bends", "Bend lines", &|w| {
            for b in &flex.bends {
                w.outline(Path::open(&b.line), LINE, &Meta::default());
                w.outline(Path::closed(&b.drawn), LINE / 2, &Meta::default());
            }
        });
    }
    let mut kinds: Vec<String> = Vec::new();
    for s in &flex.stiffeners {
        let kind = kind(s);
        if !kinds.contains(&kind) {
            kinds.push(kind);
        }
    }
    for k in kinds {
        let own: Vec<_> = flex.stiffeners.iter().filter(|s| kind(s) == k).collect();
        let name = format!("Stiffener {k}").replace(" mm", "mm");
        add(&name, &format!("Stiffener {k}"), &|w| own.iter().for_each(|s| fill(w, &s.area)));
    }
    out
}
