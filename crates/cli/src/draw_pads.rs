//! Draws the footprint of a part by hand, or changes it: `ecad parts pads`.

use crate::Outcome;
use ecad_board::PadKind;
use ecad_draft::{FootprintDraft, Join, Mounting, NewDrawing, Order, PadChange, ROOM, usual_pen};
use ecad_geom::{Nm, Pt, format_mm, parse_mm, pt};
use ecad_library::Libraries;
use ecad_parts::{Found, Same, Store};
use ecad_sexpr::{NodeId, Style};
use std::error::Error;
use std::path::Path;
use std::process::ExitCode;

enum Todo {
    Pad(String, PadChange),
    Add(PadChange),
    Remove(String),
    Copies(u32, Pt, i64),
    Count(String, Order),
    Swap(String, String),
    Draw(NewDrawing, String, Option<Nm>),
    Room(Nm),
    Middle,
    Mounting(Mounting),
    Rename(String),
    About(&'static str, String),
    Model(String),
}

fn mm(text: &str) -> Result<Nm, Box<dyn Error>> {
    Ok(parse_mm(text).ok_or(format!("{text} is no length in millimetres"))?)
}

fn kind(word: &str) -> Result<PadKind, Box<dyn Error>> {
    Ok(match word {
        "smd" => PadKind::Smd,
        "through" => PadKind::ThroughHole,
        "hole" => PadKind::Mechanical,
        "edge" => PadKind::Connector,
        _ => return Err(format!("a pad is smd, through, hole or edge, not {word}").into()),
    })
}

fn kind_name(kind: PadKind) -> &'static str {
    match kind {
        PadKind::Smd => "smd",
        PadKind::ThroughHole => "through",
        PadKind::Mechanical => "hole",
        PadKind::Connector => "edge",
        PadKind::NonComponent => "copper",
    }
}

/// People call layers by other names than files.
fn layer(word: &str) -> String {
    match word {
        "print" => "F.SilkS",
        "body" => "F.Fab",
        "room" => "F.CrtYd",
        "copper" => "F.Cu",
        "mask" => "F.Mask",
        "paste" => "F.Paste",
        "edge" => "Edge.Cuts",
        other => other,
    }
    .to_owned()
}

fn is_yes(word: &str) -> bool {
    word == "yes"
}

pub fn pads(words: &[&str]) -> Outcome {
    let (mut name, mut project, mut folder, mut tries, mut is_new) = (None, ".", None, false, false);
    let mut todo: Vec<Todo> = Vec::new();
    let mut pen = None;
    let mut words = words.iter().copied().peekable();
    while let Some(word) = words.next() {
        let mut next = || words.next().ok_or(format!("{word} needs a value"));
        match word {
            "--new" => is_new = true,
            "--pad" => todo.push(Todo::Pad(next()?.to_owned(), PadChange::default())),
            "--add-pad" => todo.push(Todo::Add(PadChange::default())),
            "--remove-pad" => todo.push(Todo::Remove(next()?.to_owned())),
            "--copies" => {
                let count = next()?.parse().map_err(|_| "say how many copies, and how far apart: --copies 7 0 1.27")?;
                todo.push(Todo::Copies(count, pt(mm(next()?)?, mm(next()?)?), 1));
            }
            "--step" => {
                let Some(Todo::Copies(_, _, step)) = todo.last_mut() else {
                    return Err("say which copies first: --copies 7 0 1.27 --step 2".into());
                };
                *step = next()?.parse().map_err(|_| "a step is a number, such as 2 or -1")?;
            }
            "--count-around" => todo.push(Todo::Count(next()?.to_owned(), Order::Around)),
            "--count-rows" => todo.push(Todo::Count(next()?.to_owned(), Order::Rows)),
            "--swap" => todo.push(Todo::Swap(next()?.to_owned(), next()?.to_owned())),
            "--pen" => pen = Some(mm(next()?)?),
            "--line" | "--box" | "--circle" | "--arc" | "--area" | "--text" => {
                let on = layer(next()?);
                let mut spot = || -> Result<Pt, Box<dyn Error>> {
                    let mut one = || words.next().ok_or(format!("{word} needs places: X Y"));
                    Ok(pt(mm(one()?)?, mm(one()?)?))
                };
                let new = match word {
                    "--line" => NewDrawing::Line(spot()?, spot()?),
                    "--box" => NewDrawing::Rect(spot()?, spot()?),
                    "--circle" => {
                        let middle = spot()?;
                        let radius = mm(words.next().ok_or("--circle needs its radius: --circle print X Y R")?)?;
                        NewDrawing::Circle(middle, middle + pt(radius, 0))
                    }
                    "--arc" => NewDrawing::Arc(spot()?, spot()?, spot()?),
                    "--text" => {
                        let at = spot()?;
                        NewDrawing::Text(at, words.next().ok_or("--text needs its words")?.to_owned())
                    }
                    _ => {
                        let mut all = Vec::new();
                        while words.peek().is_some_and(|w| parse_mm(w).is_some()) {
                            let (x, y) = (words.next().unwrap_or("0"), words.next().ok_or("a corner needs X and Y")?);
                            all.push(pt(mm(x)?, mm(y)?));
                        }
                        NewDrawing::Poly(all)
                    }
                };
                todo.push(Todo::Draw(new, on, pen.take()));
            }
            "--room" => {
                let by = words.peek().and_then(|w| parse_mm(w));
                if by.is_some() {
                    words.next();
                }
                todo.push(Todo::Room(by.unwrap_or(ROOM)));
            }
            "--middle" => todo.push(Todo::Middle),
            "--mount" => todo.push(Todo::Mounting(match next()? {
                "surface" => Mounting::Surface,
                "through" => Mounting::Through,
                "other" => Mounting::Other,
                w => return Err(format!("a part is put on by surface, through or other, not {w}").into()),
            })),
            "--rename" => todo.push(Todo::Rename(next()?.to_owned())),
            "--description" => todo.push(Todo::About("descr", next()?.to_owned())),
            "--keywords" => todo.push(Todo::About("tags", next()?.to_owned())),
            "--model" => todo.push(Todo::Model(next()?.to_owned())),
            "--project" => project = next()?,
            "--from" => folder = Some(next()?),
            "--try" => tries = true,
            "--number" | "--kind" | "--shape" | "--at" | "--angle" | "--size" | "--hole" | "--slot" | "--round"
            | "--back" | "--paste" | "--open" | "--mask" | "--paste-margin" | "--clearance" | "--join" => {
                let Some(Todo::Pad(_, change) | Todo::Add(change)) = todo.last_mut() else {
                    return Err(format!("say which pad first: --pad 3 {word} …").into());
                };
                let number = |text: &str| text.parse::<f64>().map_err(|_| format!("{text} is no number"));
                let margin = |text: &str| if text == "none" { Ok(None) } else { mm(text).map(Some) };
                match word {
                    "--number" => change.number = Some(next()?.to_owned()),
                    "--kind" => change.kind = Some(kind(next()?)?),
                    "--shape" => change.shape = Some(next()?.to_owned()),
                    "--at" => change.at = Some(pt(mm(next()?)?, mm(next()?)?)),
                    "--angle" => change.angle = Some(number(next()?)?),
                    "--size" => change.size = Some(pt(mm(next()?)?, mm(next()?)?)),
                    "--hole" => {
                        let d = mm(next()?)?;
                        change.hole = Some(pt(d, d));
                    }
                    "--slot" => change.hole = Some(pt(mm(next()?)?, mm(next()?)?)),
                    "--round" => change.round = Some(number(next()?.trim_end_matches('%'))? / 100.0),
                    "--back" => change.is_back = Some(is_yes(next()?)),
                    "--paste" => change.has_paste = Some(is_yes(next()?)),
                    "--open" => change.is_open = Some(is_yes(next()?)),
                    "--mask" => change.mask_margin = Some(margin(next()?)?),
                    "--paste-margin" => change.paste_margin = Some(margin(next()?)?),
                    "--clearance" => change.clearance = Some(margin(next()?)?),
                    _ => {
                        change.join = Some(match next()? {
                            "usual" => Join::Usual,
                            "apart" => Join::Apart,
                            "spokes" => Join::Spokes,
                            "solid" => Join::Solid,
                            w => return Err(format!("a pad joins an area usual, apart, spokes or solid, not {w}").into()),
                        });
                    }
                }
            }
            w if w.starts_with("--") => return Err(format!("unknown option {w}").into()),
            w if name.is_none() => name = Some(w),
            w => return Err(format!("one footprint at a time, not also {w}").into()),
        }
    }
    let store = match folder {
        Some(f) => Store::at(std::path::absolute(f)?),
        None => Store::of_user().ok_or("no folder for own parts is known: use --from FOLDER")?,
    };
    let name = name.ok_or("say: ecad parts pads NAME, or LIBRARY:NAME, or NAME --new")?;
    let own = name.strip_prefix(&format!("{}:", store.name())).unwrap_or(name);
    // An own footprint is changed in its place. One of another library is copied first.
    let is_own = !is_new && store.footprint_file(own).is_file();
    let mut draft = if is_new {
        FootprintDraft::new(own)
    } else if is_own {
        FootprintDraft::read(&std::fs::read_to_string(store.footprint_file(own))?)?
    } else {
        FootprintDraft::read(&Libraries::for_project(Path::new(project)).footprint(name)?.doc.write(Style::Normal))?
    };
    let is_renamed = todo.iter().any(|t| matches!(t, Todo::Rename(_)));
    // What was made or changed last, for copies of it.
    let mut last: Vec<NodeId> = Vec::new();
    for one in &todo {
        let of = |n: &str| -> Result<Vec<NodeId>, Box<dyn Error>> {
            let all: Vec<NodeId> = match n {
                "all" => draft.pads().iter().map(|p| p.node).collect(),
                n => draft.numbered(n).iter().map(|p| p.node).collect(),
            };
            if all.is_empty() { Err(format!("there is no pad {n}").into()) } else { Ok(all) }
        };
        match one {
            Todo::Pad(n, change) => {
                last = of(n)?;
                draft.change(&last, change)?;
            }
            Todo::Add(change) => last = vec![draft.add_pad(change)?],
            Todo::Remove(n) => draft.remove(&of(n)?)?,
            Todo::Copies(count, by, step) => {
                // All of a row together can be copied to the other side.
                let new = draft.repeat(&last, *count, *by, *step * last.len() as i64)?;
                last.extend(new);
            }
            Todo::Count(first, order) => draft.count(&of("all")?, first, *order)?,
            Todo::Swap(a, b) => draft.swap(of(a)?[0], of(b)?[0])?,
            Todo::Draw(new, on, pen) => {
                let usual = if matches!(new, NewDrawing::Poly(_)) { 0 } else { usual_pen(on) };
                last = vec![draft.add(new, on, pen.unwrap_or(usual))?];
            }
            Todo::Room(by) => draft.draw_room(*by)?,
            Todo::Middle => draft.centre()?,
            Todo::Mounting(to) => draft.set_mounting(*to)?,
            Todo::Rename(name) => draft.rename(name)?,
            Todo::About(head, text) => draft.set_about(head, text)?,
            Todo::Model(path) => draft.set_model(path)?,
        }
    }
    println!("{}  {}", draft.name(), draft.about("descr"));
    for p in draft.pads() {
        let two = |p: Pt| format!("{} {}", format_mm(p.x), format_mm(p.y));
        let hole = match p.hole {
            Some(h) if h.x == h.y => format!("\thole {}", format_mm(h.x)),
            Some(h) => format!("\tslot {}", two(h)),
            None => String::new(),
        };
        let turn = if p.angle == 0.0 { String::new() } else { format!("\tturned {}", p.angle) };
        let side = if p.is_back() { "\tback" } else { "" };
        println!("{}\t{}\t{}\tat {}\tsize {}{hole}{turn}{side}", p.number, kind_name(p.kind), p.shape, two(p.at), two(p.size));
    }
    let mistakes = draft.mistakes();
    for m in &mistakes {
        println!("{}: {}", if m.is_bad { "wrong" } else { "look at" }, m.text);
    }
    if (!todo.is_empty() || is_new) && !tries {
        let mut found = Found::default();
        found.add(&format!("{}.kicad_mod", draft.name()), draft.write().as_bytes());
        // Nothing of the same name is written over, except for the footprint that was meant.
        let same = if is_own && !is_renamed { Same::Replace } else { Same::KeepBoth };
        for added in store.add(&found, same)? {
            println!("saved as {}", added.name);
        }
    }
    Ok(if mistakes.iter().any(|m| m.is_bad) { ExitCode::FAILURE } else { ExitCode::SUCCESS })
}
