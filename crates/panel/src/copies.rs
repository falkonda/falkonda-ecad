//! Makes the sheet as a board. Each copy gets nets and part names of its own, such as `2-GND` and `2-R7`, so that
//! tests and lists can tell the copies apart. What is printed beside a part stays as it was.

use crate::piece::Piece;
use crate::plan::{HOLE, Plan};
use crate::{Cut, mm};
use ecad_board::{BLANK, Board, Layer};
use ecad_edit::values::quoted;
use ecad_edit::{EditError, id, is_group, new_id, renew_ids};
use ecad_geom::{MM, Nm, Pt, pt};
use ecad_sexpr::{Doc, Kind, NodeId, Style};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

/// The group that holds the grooves. Factories look for this word.
const SCORES: &str = "V-CUT";
/// Files from then on have groups in the form that is written here.
const GROUPS: u32 = 20_231_231;

fn is_silk(layer: Layer) -> bool {
    matches!(layer, Layer::F_SILK | Layer::B_SILK)
}

/// All lists in a file, wherever they are.
fn lists(doc: &Doc) -> Vec<NodeId> {
    let (mut out, mut stack) = (Vec::new(), vec![doc.root()]);
    while let Some(n) = stack.pop() {
        stack.extend(doc.args(n).filter(|&c| doc.kind(c) == Kind::List));
        out.push(n);
    }
    out
}

/// The word in `(net 3 "GND")`, `(net "GND")` or `(net_name "GND")`. Nothing for `(net 3)`.
fn net_name(doc: &Doc, n: NodeId) -> Option<NodeId> {
    let name = match doc.head(n)? {
        "net_name" => doc.arg(n, 0)?,
        "net" => doc.arg(n, 1).or_else(|| doc.arg(n, 0).filter(|&a| doc.kind(a) == Kind::Str || doc.raw(a).parse::<i64>().is_err()))?,
        _ => return None,
    };
    (doc.kind(name) != Kind::List && !doc.text(name).is_empty()).then_some(name)
}

/// The board as its copy number `n`, still in its old place and without its edge.
fn numbered(board: &Board, n: usize) -> Result<Board, EditError> {
    let mut doc = board.doc.clone();
    for list in lists(&doc) {
        if let Some(name) = net_name(&doc, list) {
            let new = format!("{n}-{}", doc.text(name));
            doc.set_str(name, &new);
        }
    }
    let mut hidden = Vec::new();
    for f in &board.footprints {
        let name = f.reference().to_owned();
        for t in &f.texts {
            if t.field.as_deref() == Some("Reference") {
                if t.visible && is_silk(t.layer) {
                    let printed = doc.new_from_text(&format!("(fp_text user {})", quoted(&name)))?;
                    let more: Vec<NodeId> = doc.args(t.node).filter(|&c| doc.kind(c) == Kind::List).collect();
                    for c in more {
                        let copy = doc.copy(c);
                        doc.append(printed, copy);
                    }
                    renew_ids(&mut doc, printed, &mut HashMap::new());
                    doc.append(f.node, printed);
                    hidden.push(t.node);
                }
                if let Some(word) = doc.arg(t.node, 1).filter(|_| !name.is_empty()) {
                    doc.set_str(word, &format!("{n}-{name}"));
                }
            } else if is_silk(t.layer) && t.text.contains("${REFERENCE}") {
                let words = doc.args(t.node).find(|&a| doc.kind(a) == Kind::Str && doc.text(a) == t.text);
                if let Some(word) = words {
                    doc.set_str(word, &t.text.replace("${REFERENCE}", &name));
                }
            }
        }
    }
    let shapes = board.shapes.iter().chain(board.footprints.iter().flat_map(|f| &f.shapes));
    let edge: Vec<NodeId> = shapes.filter(|s| s.layers.contains(Layer::EDGE)).map(|s| s.node).collect();
    let mut copy = board.clone();
    copy.doc = doc;
    copy.edit("Panel", |e| {
        for &node in &hidden {
            e.hide_text(node)?;
        }
        e.delete(&edge)
    })?;
    let text = copy.doc.write(Style::Normal);
    Ok(Board::parse(text).expect("a board that was just written can be read"))
}

/// The sheet with nothing on it, with the layers and settings of the board.
fn empty(board: &Board) -> Board {
    let mut doc = board.doc.clone();
    let root = doc.root();
    // Its nets are not on the sheet, only those of the copies.
    doc.remove_where(root, |doc, n| doc.head(n) == Some("net") && net_name(doc, n).is_some());
    let mut bare = board.clone();
    bare.doc = doc;
    let text = bare.excerpt(&[]);
    let mut sheet = Board::parse(text).expect("a board without its items can be read");
    sheet.path = board.path.clone();
    sheet.project = board.project.clone();
    sheet.beside = board.beside.clone();
    sheet
}

/// What belongs to the sheet itself: its edge, bridges, grooves, marks and holes.
fn frame(plan: &Plan) -> Board {
    let xy = |p: Pt| format!("{} {}", mm(p.x), mm(p.y));
    let mut text = String::new();
    for ring in plan.sheet.rings() {
        let points: Vec<String> = ring.iter().map(|p| format!("(xy {})", xy(*p))).collect();
        let _ = write!(
            text,
            r#"(gr_poly (pts {}) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts") (uuid "{}"))"#,
            points.join(" "),
            new_id()
        );
    }
    if plan.cut == Cut::Score && !plan.scores.is_empty() {
        let mut members = Vec::new();
        for [a, b] in &plan.scores {
            let line = new_id();
            let _ = write!(
                text,
                r#"(gr_line (start {}) (end {}) (stroke (width 0.1) (type solid)) (layer "Cmts.User") (uuid "{line}"))"#,
                xy(*a),
                xy(*b)
            );
            // The word stands outside, at the end of its line.
            let word = new_id();
            let (at, side) = if a.x == b.x { (*b + pt(0, MM), "right") } else { (*b + pt(MM, 0), "left") };
            let turn = if a.x == b.x { 90 } else { 0 };
            let _ = write!(
                text,
                r#"(gr_text "{SCORES}" (at {} {turn}) (layer "Cmts.User") (uuid "{word}")
                  (effects (font (size 1 1) (thickness 0.15)) (justify {side})))"#,
                xy(at)
            );
            members.extend([line, word]);
        }
        let members: Vec<String> = members.iter().map(|m| format!("\"{m}\"")).collect();
        let _ = write!(text, r#"(group "{SCORES}" (uuid "{}") (members {}))"#, new_id(), members.join(" "));
    }
    let mut part = |name: &str, at: Pt, pads: &str| {
        let property = |what: &str, value: &str, layer: &str| {
            format!(
                r#"(property "{what}" "{value}" (at 0 0 0) (layer "{layer}") (hide yes) (uuid "{}")
                  (effects (font (size 1 1) (thickness 0.15))))"#,
                new_id()
            )
        };
        let _ = write!(
            text,
            r#"(footprint "{name}" (layer "F.Cu") (uuid "{}") (at {}) {} {}
              (attr exclude_from_pos_files exclude_from_bom) {pads})"#,
            new_id(),
            xy(at),
            property("Reference", name, "F.SilkS"),
            property("Value", name, "F.Fab"),
        );
    };
    for (i, at) in plan.marks.iter().enumerate() {
        // On both sides, as nobody can know which side gets parts.
        let pads = ["F", "B"].map(|s| {
            format!(
                r#"(pad "" smd circle (at 0 0) (size 1 1) (property pad_prop_fiducial_glob) (layers "{s}.Cu" "{s}.Mask")
                  (solder_mask_margin 0.5) (clearance 0.5) (uuid "{}"))"#,
                new_id()
            )
        });
        part(&format!("FID{}", i + 1), *at, &pads.concat());
    }
    let hole = |at: Pt, size: Nm| {
        let size = mm(size);
        format!(
            r#"(pad "" np_thru_hole circle (at {}) (size {size} {size}) (drill {size}) (layers "*.Cu" "*.Mask") (uuid "{}"))"#,
            xy(at),
            new_id()
        )
    };
    for (i, at) in plan.pins.iter().enumerate() {
        part(&format!("H{}", i + 1), *at, &hole(Pt::default(), 2 * MM));
    }
    for (i, tab) in plan.tabs.iter().enumerate() {
        let holes: String = tab.holes.iter().map(|h| hole(*h - tab.from, HOLE)).collect();
        part(&format!("TAB{}", i + 1), tab.from, &holes);
    }
    let blank = BLANK.trim_end().strip_suffix(')').unwrap_or(BLANK);
    Board::parse(format!("{blank}{text})")).expect("the frame of a panel is a board")
}

pub(crate) fn lay(board: &Board, _: &Piece, plan: &Plan) -> Result<Board, EditError> {
    let mut sheet = empty(board);
    let frame = frame(plan);
    sheet.edit("Panel", |e| {
        for (i, by) in plan.shifts.iter().enumerate() {
            let copy = numbered(board, i + 1)?;
            let nodes = e.paste(&copy)?.nodes;
            e.translate(&nodes, *by)?;
            let doc = &e.board().doc;
            if e.board().version < GROUPS || nodes.is_empty() {
                continue;
            }
            // Things that are in a group already come along with it.
            let mut inside = HashSet::new();
            for group in nodes.iter().filter(|&&n| is_group(doc, n)) {
                let members = doc.find(*group, "members").into_iter().flat_map(|m| doc.args(m));
                inside.extend(members.map(|m| doc.text(m).into_owned()));
            }
            let free = nodes.iter().filter_map(|&n| id(doc, n)).filter(|i| !inside.contains(i));
            let members: Vec<String> = free.map(|i| format!("\"{i}\"")).collect();
            let group = format!(r#"(group "Board {}" (uuid "{}") (members {}))"#, i + 1, new_id(), members.join(" "));
            e.add(&group)?;
        }
        e.paste(&frame).map(|_| ())
    })?;
    Ok(sheet)
}

/// The board with its grooves on the layer of its edge, where factories look for them. Nothing if it has none.
pub fn for_the_mill(board: &Board) -> Option<Board> {
    let doc = &board.doc;
    let named = |n: &NodeId| is_group(doc, *n) && doc.arg(*n, 0).is_some_and(|a| doc.text(a) == SCORES);
    let groups: Vec<NodeId> = doc.args(doc.root()).filter(named).collect();
    if groups.is_empty() {
        return None;
    }
    let members: HashSet<String> = groups
        .iter()
        .filter_map(|&g| doc.find(g, "members"))
        .flat_map(|m| doc.args(m).map(|a| doc.text(a).into_owned()))
        .collect();
    let nodes: Vec<NodeId> = doc.args(doc.root()).filter(|&n| id(doc, n).is_some_and(|i| members.contains(&i))).collect();
    let mut milled = board.clone();
    milled.edit("Grooves", |e| nodes.iter().try_for_each(|&n| e.set_layer(n, Layer::EDGE))).ok()?;
    Some(milled)
}

/// The settings that belong beside a sheet, made from those of the board: what holds for a net holds for the same
/// net on each copy.
pub fn settings(of_board: &str, copies: usize) -> Option<String> {
    let mut all: Value = serde_json::from_str(of_board).ok()?;
    let each = |name: &str| -> Vec<String> {
        let one = |n: usize| match name.strip_prefix('^') {
            Some(rest) => format!("^{n}-{rest}"),
            None => format!("{n}-{name}"),
        };
        (1..=copies).map(one).collect()
    };
    let nets = all.get_mut("net_settings")?;
    if let Some(patterns) = nets.get("netclass_patterns").and_then(Value::as_array) {
        let more = patterns.iter().filter_map(|p| Some((p.get("netclass")?, p.get("pattern")?.as_str()?)));
        let more = more.flat_map(|(class, p)| each(p).into_iter().map(move |p| json!({ "netclass": class, "pattern": p })));
        nets["netclass_patterns"] = more.collect();
    }
    if let Some(given) = nets.get("netclass_assignments").and_then(Value::as_object) {
        let more = given.iter().flat_map(|(net, c)| each(net).into_iter().map(move |n| (n, c.clone())));
        nets["netclass_assignments"] = Value::Object(more.collect());
    }
    for class in nets.get_mut("classes").and_then(Value::as_array_mut).into_iter().flatten() {
        if let Some(own) = class.get("nets").and_then(Value::as_array) {
            class["nets"] = own.iter().filter_map(Value::as_str).flat_map(&each).map(Value::from).collect();
        }
    }
    serde_json::to_string_pretty(&all).ok()
}
