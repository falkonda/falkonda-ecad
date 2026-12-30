//! Writes sizes on a board, as lines with arrows: `ecad measure`.

use crate::track::{save, spot};
use ecad_board::{Board, Layer, Units};
use ecad_draft::{Look, Measure, board_sizes, circle_near};
use ecad_geom::{Nm, Pt, parse_mm, pt};
use std::path::Path;
use std::process::ExitCode;

/// A circle may be so far from the place that was named, in nanometres.
const REACH: f64 = 500_000.0;

enum Todo<'a> {
    Between(Pt, Pt, Option<&'a str>),
    Radius(Pt),
    Note(Pt, Pt, &'a str),
    Board,
}

/// `ecad measure BOARD [options]`
pub fn run(file: &str, words: &[&str]) -> crate::Outcome {
    let mut board = Board::open(Path::new(file)).map_err(|e| format!("{file}: {e}"))?;
    let (mut look, mut todo) = (Look::for_board(&board), Vec::new());
    let (mut out, mut only_try, mut holes) = (file, false, true);
    let (mut beside, mut way): (Option<Nm>, Option<&str>) = (None, None);
    let mut words = words.iter().copied();
    while let Some(word) = words.next() {
        let mut value = || words.next().ok_or(format!("expected something after {word}"));
        let mm = |w: &str| parse_mm(w).ok_or(format!("{w} is no length in mm"));
        match word {
            "-o" => out = value()?,
            "--try" => only_try = true,
            "--no-holes" => holes = false,
            "--between" => {
                let (a, b) = (spot(&board, value()?)?, spot(&board, value()?)?);
                todo.push(Todo::Between(a, b, None));
            }
            "--radius" => todo.push(Todo::Radius(spot(&board, value()?)?)),
            "--note" => {
                let (tip, at) = (spot(&board, value()?)?, spot(&board, value()?)?);
                todo.push(Todo::Note(tip, at, value()?));
            }
            "--board" => todo.push(Todo::Board),
            "--beside" => beside = Some(mm(value()?)?),
            "--way" => way = Some(value()?),
            "--height" => look.height = mm(value()?).ok().filter(|h| *h > 0).ok_or("letters need a height")?,
            "--digits" => {
                look.digits = value()?.parse().ok().filter(|d| *d <= 5).ok_or("say 0 to 5 digits after the point")?;
            }
            "--units" => {
                look.units = match value()? {
                    "mm" => Units::Mm,
                    "inch" | "in" => Units::Inch,
                    "mil" | "mils" => Units::Mils,
                    other => return Err(format!("sizes are in mm, inch or mil, not {other}").into()),
                }
            }
            "--layer" => {
                let name = value()?;
                look.layer = layer(&board, name)?;
            }
            _ => return Err(format!("ecad measure does not know {word}").into()),
        }
    }
    if todo.is_empty() {
        todo.push(Todo::Board);
    }
    if let Some(Todo::Between(.., w)) = todo.last_mut() {
        *w = way;
    }
    let mut new = Vec::new();
    for t in todo {
        match t {
            Todo::Between(a, b, way) => {
                let d = beside.unwrap_or(-3 * look.height);
                let m = match way {
                    Some("across") => Measure::Across { a, b, below: d },
                    Some("down") => Measure::Down { a, b, right: d },
                    Some(other) if other != "straight" => {
                        return Err(format!("--way is across, down or straight, not {other}").into());
                    }
                    None if a.y == b.y => Measure::Across { a, b, below: d },
                    None if a.x == b.x => Measure::Down { a, b, right: d },
                    _ => Measure::Straight { a, b, beside: d },
                };
                if m.length() == Some(0) {
                    return Err("these two places are not apart".into());
                }
                new.push(m);
            }
            Todo::Radius(at) => {
                let (middle, on) = circle_near(&board, at, REACH).ok_or("there is no circle, arc or round hole")?;
                let out = on - middle;
                let far = f64::from(out.x).hypot(f64::from(out.y)).max(1.0);
                let k = 4.0 * f64::from(look.height) / far;
                let more = pt((f64::from(out.x) * k) as Nm, (f64::from(out.y) * k) as Nm);
                new.push(Measure::Radius { middle, on, at: on + more });
            }
            Todo::Note(tip, at, words) => new.push(Measure::Note { tip, at, words: words.to_owned() }),
            Todo::Board => {
                let all = board_sizes(&board, holes, &look);
                if all.is_empty() && ecad_draft::board_edge(&board).is_empty() {
                    return Err("the board has no edge yet. ecad shape draws one".into());
                }
                new.extend(all);
            }
        }
    }
    for m in &new {
        println!("{}", m.says(&look));
    }
    if new.is_empty() {
        println!("The board says all of this already");
    }
    if only_try || new.is_empty() {
        return Ok(ExitCode::SUCCESS);
    }
    board.edit("Write sizes", |e| {
        new.iter().try_for_each(|m| {
            let node = e.add(&m.text(&look))?;
            e.set_layer(node, look.layer)
        })
    })?;
    save(&mut board, out)
}

/// A layer by the name of the file, KiCad's or ours.
pub fn layer(board: &Board, name: &str) -> Result<Layer, String> {
    let usual = match name {
        "notes" => "Dwgs.User",
        "print" => "F.SilkS",
        "comments" => "Cmts.User",
        "body" => "F.Fab",
        other => other,
    };
    let named = |l: &&ecad_board::LayerDef| l.layer.name() == usual || l.user_name.as_deref() == Some(usual);
    let found = board.layers.iter().find(named).map(|l| l.layer).or_else(|| Layer::from_name(usual));
    found.ok_or(format!("there is no layer {name}"))
}
