//! Boards that bend: `ecad flex`.

use crate::Outcome;
use crate::track::{copper_layer, save, spot};
use ecad_board::{Board, Layer};
use ecad_compute::{Choice, Compute};
use ecad_flex::{Bend, FILMS, Fault, Film, Flex, Material, Plan, STIFF, Severity, Way, across, check, repair};
use ecad_geom::{Nm, Pt, format_mm, parse_mm};
use ecad_sexpr::NodeId;
use ecad_space::{Finder, Folded, Shelf, Space};
use serde_json::{Value, json};
use std::path::Path;
use std::process::ExitCode;

/// What stands behind the first words, with the words that are left.
#[derive(Default)]
struct Options<'a> {
    out: Option<&'a str>,
    json: bool,
    angle: Option<f64>,
    is_down: Option<bool>,
    radius: Option<Nm>,
    moves: Option<bool>,
    layers: Vec<Layer>,
    side: Option<Layer>,
    material: Option<Material>,
    thickness: Option<Nm>,
}

fn read<'a>(board: &Board, words: &[&'a str]) -> Result<(Vec<&'a str>, Options<'a>), String> {
    let (mut rest, mut o) = (Vec::new(), Options::default());
    let mut words = words.iter().copied();
    while let Some(word) = words.next() {
        let mut value = || words.next().ok_or(format!("expected something after {word}"));
        let length = |w: &str| parse_mm(w).filter(|&l| l > 0).ok_or(format!("{w} is no length in mm"));
        match word {
            "-o" => o.out = Some(value()?),
            "--json" => o.json = true,
            "--down" => o.is_down = Some(true),
            "--up" => o.is_down = Some(false),
            "--moves" => o.moves = Some(true),
            "--once" => o.moves = Some(false),
            "--radius" => o.radius = Some(length(value()?)?),
            "--thickness" => o.thickness = Some(length(value()?)?),
            "--angle" => {
                let given = value()?;
                let angle = given.parse().ok().filter(|a: &f64| *a > 0.0 && *a <= ecad_flex::MOST_ANGLE);
                o.angle = Some(angle.ok_or(format!("{given} is no angle up to {} degrees", ecad_flex::MOST_ANGLE))?);
            }
            "--layers" => o.layers = value()?.split(',').map(|n| copper_layer(board, n)).collect::<Result<_, _>>()?,
            "--side" => {
                o.side = Some(match value()? {
                    "front" => Layer::F_CU,
                    "back" => Layer::B_CU,
                    other => return Err(format!("{other} is no side: say front or back")),
                });
            }
            "--of" => {
                let given = value()?;
                let names = || Material::ALL.map(|m| m.name().to_lowercase()).join(", ");
                o.material = Some(Material::from_name(given).ok_or_else(|| format!("{given} is no stiffener: say one of {}", names()))?);
            }
            other if other.starts_with("--") => return Err(format!("ecad flex does not know {other}")),
            other => rest.push(other),
        }
    }
    Ok((rest, o))
}

impl Options<'_> {
    /// How a bend is to be made, where nothing is said as it was.
    fn way(&self, old: Way) -> Way {
        let angle = self.angle.unwrap_or(old.angle.abs());
        let is_down = self.is_down.unwrap_or(old.angle < 0.0);
        let moves = self.moves.unwrap_or(old.moves);
        // The radius that was good for one use is not for the other.
        let old_radius = old.radius.filter(|_| moves == old.moves);
        Way { angle: if is_down { -angle } else { angle }, radius: self.radius.or(old_radius), moves }
    }
}

/// `ecad flex BOARD [what] ...`
pub fn run(file: &str, words: &[&str]) -> Outcome {
    let mut board = Board::open(Path::new(file)).map_err(|e| format!("{file}: {e}"))?;
    let (words, options) = read(&board, words)?;
    let spots = |words: &[&str]| words.iter().map(|w| spot(&board, w)).collect::<Result<Vec<Pt>, String>>();
    let flex = Flex::of(&board);
    let plan = match words[..] {
        [] => return show(&board, options.json),
        ["whole"] => {
            let layers = board.layers.iter().filter(|l| l.layer.is_copper()).count();
            let film = options.thickness.map_or(FILMS[1], |t| Film::nearest(layers, t));
            let thickness = film.thickness(layers);
            println!("The whole board becomes flexible: {} mm thick, {} µm of copper", format_mm(thickness), film.copper / 1_000);
            ecad_flex::make_whole(&board, film)
        }
        ["area", ref corners @ ..] => {
            let layers = if options.layers.is_empty() { ecad_flex::usual_layers(&board) } else { options.layers.clone() };
            ecad_flex::add_area(&board, &spots(corners)?, &layers)?
        }
        ["bend", ref line @ ..] => {
            let way = options.way(Way::default());
            let found = match spots(line)?[..] {
                [at] => across(&flex, at, None, &way),
                [a, b] => across(&flex, middle(a, b), Some(b.vec() - a.vec()), &way),
                _ => return Err("a bend needs a point on the flexible part, or two on its line".into()),
            };
            let line = found.ok_or("the board is not flexible there from one edge to the other")?;
            ecad_flex::add_bend(&board, line, way)?
        }
        ["stiffener", ref rest @ ..] => {
            let under = |name: &str| board.footprints.iter().position(|f| f.reference().eq_ignore_ascii_case(name));
            match rest {
                [name] if under(name).is_some() => ecad_flex::stiffen(&board, under(name).unwrap_or_default())?,
                corners => {
                    let (side, material) = (options.side.unwrap_or(Layer::B_CU), options.material.unwrap_or_default());
                    ecad_flex::add_stiffener(&board, &spots(corners)?, side, material, options.thickness.unwrap_or(STIFF))?
                }
            }
        }
        ["change", ref name @ ..] => change(&board, &flex, &name.join(" "), &options)?,
        ["remove", ref names @ ..] if !names.is_empty() => {
            let nodes = names_in(names).iter().map(|n| named(&flex, n).map(|i| i.node())).collect::<Result<Vec<_>, _>>()?;
            ecad_flex::remove(&nodes)
        }
        ["fix", ref numbers @ ..] => return fix(&mut board, numbers, options.out.unwrap_or(file)),
        _ => return Err(format!("ecad flex can't do: {}. See ecad help", words.join(" ")).into()),
    };
    board.edit(plan.label, |e| plan.apply(e))?;
    let _ = save(&mut board, options.out.unwrap_or(file))?;
    show(&board, false).map(|_| ExitCode::SUCCESS)
}

fn middle(a: Pt, b: Pt) -> Pt {
    (a.vec() + b.vec()).scaled(0.5).round()
}

/// Something that has a name.
enum Item<'a> {
    Area(&'a ecad_flex::Area, NodeId),
    Bend(&'a Bend),
    Stiffener(&'a ecad_flex::Stiffener),
}

impl Item<'_> {
    fn node(&self) -> NodeId {
        match self {
            Item::Area(_, node) => *node,
            Item::Bend(b) => b.node,
            Item::Stiffener(s) => s.node,
        }
    }
}

/// `Bend 1 "Bend 2"` are two names.
fn names_in(words: &[&str]) -> Vec<String> {
    let words = words.join(" ");
    let words: Vec<&str> = words.split_whitespace().collect();
    words.chunks(2).map(|w| w.join(" ")).collect()
}

fn named<'a>(flex: &'a Flex, name: &str) -> Result<Item<'a>, String> {
    let is_it = |n: String| n.eq_ignore_ascii_case(name.trim());
    let area = flex.areas.iter().find(|a| is_it(a.name())).and_then(|a| Some(Item::Area(a, a.node?)));
    let bend = || flex.bends.iter().find(|b| is_it(b.name())).map(Item::Bend);
    let plate = || flex.stiffeners.iter().find(|s| is_it(s.name())).map(Item::Stiffener);
    area.or_else(bend).or_else(plate).ok_or(format!("there is no {name} on this board"))
}

fn change(board: &Board, flex: &Flex, name: &str, o: &Options) -> Result<Plan, String> {
    match named(flex, name)? {
        Item::Area(..) if o.layers.is_empty() => Err(format!("say which layers go on through {name}, as in --layers In1.Cu,In2.Cu")),
        Item::Area(area, _) => ecad_flex::set_area(board, flex, area, &o.layers),
        Item::Bend(b) => Ok(ecad_flex::set_bend(flex, b, o.way(b.way))),
        Item::Stiffener(s) => {
            let (material, thickness) = (o.material.unwrap_or(s.material), o.thickness.unwrap_or(s.thickness));
            Ok(ecad_flex::set_stiffener(s, o.side.unwrap_or(s.side), material, thickness))
        }
    }
}

/// Puts right what can be put right without asking, or only what has these numbers in the list.
fn fix(board: &mut Board, numbers: &[&str], out: &str) -> Outcome {
    let found = check(board);
    let mut wanted = Vec::new();
    for n in numbers {
        let i = n.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).filter(|i| *i < found.len());
        wanted.push(i.ok_or(format!("there is no finding {n}"))?);
    }
    let all: Vec<&Fault> = found.iter().enumerate().filter(|(i, _)| wanted.is_empty() || wanted.contains(i)).map(|f| f.1).collect();
    let mut count = 0;
    for f in all {
        let Some(r) = &f.repair else {
            if !wanted.is_empty() {
                println!("only you can put this right: {}", f.text);
            }
            continue;
        };
        // One repair may have done the work of the next, or changed what that is about.
        if !check(board).iter().any(|g| g.repair.as_ref() == Some(r)) {
            continue;
        }
        let plan = repair(board, r)?;
        board.edit(plan.label, |e| plan.apply(e))?;
        println!("{}: {}", r.title(), f.text);
        count += 1;
    }
    if count == 0 {
        println!("nothing to put right");
        return Ok(ExitCode::SUCCESS);
    }
    let _ = save(board, out)?;
    show(board, false)
}

fn length(v: Nm) -> String {
    format_mm((v + 5_000) / 10_000 * 10_000)
}

/// What is in the way when the board is folded, with what helps. Reads the models of its parts.
pub fn touching(board: &Board) -> Vec<(Severity, String, Pt)> {
    let folder = board.path.parent().unwrap_or(Path::new("."));
    let mut finder = Finder::new(ecad_library::Places::of_user(folder));
    if Flex::of(board).bends.is_empty() {
        return Vec::new();
    }
    let space = Space::new(board, &mut finder);
    let Some(folded) = Folded::new(board, &space) else { return Vec::new() };
    let mut shelf = Shelf::new(None, Compute::new(Choice::default()), || {});
    shelf.fetch(board, &space);
    shelf.finish();
    let all = ecad_space::touching(board, &space.parts, &shelf, &folded);
    let says = |t: &ecad_space::Touch| {
        let severity = if t.is_guess { Severity::Warning } else { Severity::Error };
        (severity, format!("{}. {}", t.title(board, &folded), t.help(&folded)), t.at)
    };
    all.iter().map(says).collect()
}

/// For programs.
pub fn touch_json((severity, text, at): &(Severity, String, Pt)) -> Value {
    json!({
        "kind": "in_the_way_when_folded",
        "severity": severity.name(),
        "message": text,
        "at": { "x": f64::from(at.x) * 1e-6, "y": f64::from(at.y) * 1e-6 },
    })
}

/// Tells what is flexible and how it bends, and what is wrong with it.
fn show(board: &Board, as_json: bool) -> Outcome {
    let flex = Flex::of(board);
    let found = check(board);
    let touching = touching(board);
    let is_bad = found.iter().any(|f| f.severity == Severity::Error) || touching.iter().any(|t| t.0 == Severity::Error);
    let code = if is_bad { ExitCode::FAILURE } else { ExitCode::SUCCESS };
    if as_json {
        println!("{}", serde_json::to_string_pretty(&to_json(&flex, &found, &touching))?);
        return Ok(code);
    }
    if flex.is_none() {
        println!("This board is rigid. `ecad flex BOARD area` makes a part of it flexible, and `ecad flex BOARD whole` all of it");
        return Ok(code);
    }
    for a in &flex.areas {
        let layers: Vec<String> = a.kept.iter().map(|l| l.name()).collect();
        let thick = a.layup.as_ref().map_or(String::new(), |l| format!(", {} mm thick", format_mm(l.thickness / 1_000 * 1_000)));
        let good = a.limits(false).map_or(String::new(), |l| format!(", good for bends of {} mm and more", length(l.round())));
        println!("{}\t{} {}{thick}{good}", a.name(), layers.join(" "), if layers.len() == 1 { "goes on" } else { "go on" });
    }
    for b in &flex.bends {
        println!("{}\t{}, takes {} mm of the board", b.name(), full(b), length(b.width));
    }
    for s in &flex.stiffeners {
        let side = if s.side == Layer::B_CU { "back" } else { "front" };
        println!("{}\t{} {} mm on the {side}", s.name(), s.material.name(), format_mm(s.thickness));
    }
    tell(&found);
    touching.iter().for_each(|t| println!("  {}: {}", t.0.name(), t.1));
    Ok(code)
}

/// How a bend is made, also if the board does not say its radius.
fn full(b: &Bend) -> Way {
    Way { radius: Some(b.radius), ..b.way }
}

pub fn tell(found: &[Fault]) {
    for (i, f) in found.iter().enumerate() {
        let repair = if f.repair.is_some() { ". `fix` puts it right" } else { "" };
        println!("{} {}: {}{repair}", i + 1, f.severity.name(), f.text);
    }
}

pub fn fault_json(f: &Fault) -> Value {
    json!({
        "kind": f.kind.key(),
        "severity": f.severity.name(),
        "message": f.text,
        "at": { "x": f64::from(f.at.x) * 1e-6, "y": f64::from(f.at.y) * 1e-6 },
        "repair": f.repair.as_ref().map(|r| r.title()),
    })
}

fn to_json(flex: &Flex, found: &[Fault], touching: &[(Severity, String, Pt)]) -> Value {
    let mm = |v: Nm| f64::from(v) * 1e-6;
    let at = |p: Pt| json!({ "x": mm(p.x), "y": mm(p.y) });
    let side = |l: Layer| if l == Layer::B_CU { "back" } else { "front" };
    json!({
        "is_flexible_all_over": flex.is_whole,
        "areas": flex.areas.iter().map(|a| json!({
            "name": a.name(),
            "layers": a.kept.iter().map(|l| l.name()).collect::<Vec<_>>(),
            "thickness": a.layup.as_ref().map(|l| mm(l.thickness)),
            "good_radius": a.limits(false).map(|l| mm(l.round())),
        })).collect::<Vec<_>>(),
        "bends": flex.bends.iter().map(|b| json!({
            "name": b.name(),
            "angle": b.way.angle.abs(),
            "to": if b.way.angle < 0.0 { "back" } else { "front" },
            "radius": mm(b.radius),
            "moves": b.way.moves,
            "width": mm(b.width),
            "from": at(b.line[0]),
            "till": at(b.line[1]),
        })).collect::<Vec<_>>(),
        "stiffeners": flex.stiffeners.iter().map(|s| json!({
            "name": s.name(),
            "material": s.material.name(),
            "thickness": mm(s.thickness),
            "side": side(s.side),
        })).collect::<Vec<_>>(),
        "findings": found.iter().map(fault_json).collect::<Vec<_>>(),
        "when_folded": touching.iter().map(touch_json).collect::<Vec<_>>(),
    })
}
