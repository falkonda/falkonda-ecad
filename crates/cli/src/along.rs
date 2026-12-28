use crate::fanout::pads_of;
use crate::track::{copper_layer, place, put};
use ecad_advice::{Advisor, Reason};
use ecad_board::{Board, Layer, NetId};
use ecad_geom::{Nm, Pt, Rect, parse_mm};
use ecad_roles::NetKind;
use ecad_route::{End, Mode, NoTie, Place, Router, Settings, Sketch, Stroke, Wish};
use ecad_rules::Rules;
use ecad_shape::Places;
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

/// Large buses need a while, and nobody looks on.
const PATIENCE: Duration = Duration::from_secs(60);
/// Up to this distance from the line it does not matter where a track is.
const NEAR: Nm = 1_000_000;

struct Options<'a> {
    out: Option<&'a str>,
    width: Option<Nm>,
    near: Nm,
    layer: Layer,
    around: bool,
    /// Tracks that have no way on the layers of the line are left open.
    stays: bool,
    only_try: bool,
}

/// `ecad along BOARD FROM POINT... TO [options]`
pub fn run(file: &str, words: &[&str]) -> crate::Outcome {
    let mut board = Board::open(Path::new(file)).map_err(|e| format!("{file}: {e}"))?;
    let (ends, strokes, options) = read(&board, words)?;
    let rules = Rules::load(&board, &Places::new(&board));
    let places = Places::with_rules(&board, &rules);
    let advisor = Advisor::new(&board, &rules);
    let mode = if options.around { Mode::WalkAround } else { Mode::Shove };
    let mut router = Router::new(rules.on(&board, &places), Settings { mode, ..Settings::default() });
    router.add_pairs(advisor.intent.pairs());
    let is_supply = |net: NetId| advisor.intent.net(net).kind != NetKind::Signal;
    let meant = router.meaning(&ends[0], &ends[1], &is_supply).map_err(|why| match why {
        NoTie::Nowhere => "the line has to start at a part or a pad",
        NoTie::NoEnd => "the line has to end at another part, or start at one pad",
        NoTie::SamePart => "the line has to end at another part",
        NoTie::NoNet => "this pad is connected to nothing in the schematic",
        NoTie::NotShared => "nothing connects these two in the schematic",
    })?;
    let mut sketch = Sketch { strokes, near: options.near, may_change_layer: !options.stays };
    if meant.is_reversed {
        sketch = sketch.reversed();
    }
    let wish = |net: NetId, layer: Layer| {
        let needed = advisor.sizes(net, layer);
        let needed = Some(needed.width).filter(|_| needed.reason != Reason::Class);
        Wish { width: options.width.or(needed), ..Wish::default() }
    };
    let out = router.follow_sketch(&meant.ties, &sketch, &wish, PATIENCE);
    let changes = router.changes();
    let list = |nets: &[NetId]| {
        let names: Vec<&str> = nets.iter().map(|n| &*board.nets[n.0 as usize]).collect();
        names.join(", ")
    };
    let all = out.laid.len() + out.left.len();
    println!("{} of {all} tracks laid along the line: {}", out.laid.len(), list(&out.laid));
    if out.changed_layer > 0 {
        println!("  {} with ways of their own through other layers", out.changed_layer);
    }
    if !out.left.is_empty() {
        println!("  no room was left for {}", list(&out.left));
    }
    if !meant.left_out.is_empty() {
        println!("  left out, as copper areas are better for them: {}", list(&meant.left_out));
    }
    let nothing = out.laid.is_empty();
    drop(router);
    drop(advisor);
    drop(places);
    drop(rules);
    if options.only_try || nothing {
        return Ok(if nothing { ExitCode::FAILURE } else { ExitCode::SUCCESS });
    }
    put(&mut board, "Lay several tracks", &changes, options.out.unwrap_or(file))
}

type Asked<'a> = ([End; 2], Vec<Stroke>, Options<'a>);

fn read<'a>(board: &Board, words: &[&'a str]) -> Result<Asked<'a>, String> {
    let mut options = Options {
        out: None,
        width: None,
        near: NEAR,
        layer: Layer::F_CU,
        around: false,
        stays: false,
        only_try: false,
    };
    // Each place, and whether the line changes its layer there.
    let mut stops: Vec<(End, Option<Option<Layer>>)> = Vec::new();
    let mut words = words.iter().copied().peekable();
    while let Some(word) = words.next() {
        let mut value = || words.next().ok_or(format!("expected something after {word}"));
        let length = |w: &str| parse_mm(w).filter(|&l| l > 0).ok_or(format!("{w} is no length in mm"));
        match word {
            "-o" => options.out = Some(value()?),
            "--width" => options.width = Some(length(value()?)?),
            "--near" => options.near = length(value()?)?,
            "--layer" => options.layer = copper_layer(board, value()?)?,
            "--around" => options.around = true,
            "--same-layer" => options.stays = true,
            "--try" => options.only_try = true,
            "via" => {
                let last = stops.last_mut().filter(|s| s.1.is_none());
                let last = last.ok_or("a via comes right after its point, as in \"120.5,80 via\"")?;
                let layer = words.peek().and_then(|w| copper_layer(board, w).ok());
                if layer.is_some() {
                    words.next();
                }
                last.1 = Some(layer);
            }
            _ if word.starts_with('-') && place(word).is_none() => {
                return Err(format!("what is {word}?"));
            }
            _ => stops.push((end(board, word)?, None)),
        }
    }
    if stops.len() < 2 {
        return Err("expected where the line starts and ends, such as U1 20,8 40,8 J1".into());
    }
    let mut strokes = vec![Stroke { layer: options.layer, points: Vec::new() }];
    for (end, via) in &stops {
        let last = strokes.len() - 1;
        strokes[last].points.push(end.at);
        if let Some(to) = via {
            let layer = strokes[last].layer;
            let other = if layer == Layer::F_CU { Layer::B_CU } else { Layer::F_CU };
            strokes.push(Stroke { layer: to.unwrap_or(other), points: vec![end.at] });
        }
    }
    let last = stops.pop().unwrap_or_default().0;
    Ok(([stops.swap_remove(0).0, last], strokes, options))
}

/// A part such as `U1`, pads such as `U1.3,U1.4`, or a point.
fn end(board: &Board, word: &str) -> Result<End, String> {
    if let Some(at) = place(word) {
        return Ok(End { at, ..End::default() });
    }
    let find = |name: &str| board.footprints.iter().position(|f| f.reference().eq_ignore_ascii_case(name));
    let part = find(word).map(|f| f as u32);
    let mut pads = Vec::new();
    for name in word.split(',').filter(|w| !w.is_empty()) {
        pads.extend(pads_of(board, name)?);
    }
    let owner = |p: &Place| if let Place::Pad(f, _) = p { Some(*f) } else { None };
    let at = middle(board, &pads);
    Ok(match part {
        Some(_) => End { at, things: Vec::new(), part },
        None => End { at, part: pads.first().and_then(owner), things: pads },
    })
}

fn middle(board: &Board, pads: &[Place]) -> Pt {
    let at = pads.iter().filter_map(|p| match *p {
        Place::Pad(f, i) => Some(board.footprints[f as usize].pads[i as usize].position),
        _ => None,
    });
    let area = Rect::of(at);
    Pt { x: area.min.x + (area.max.x - area.min.x) / 2, y: area.min.y + (area.max.y - area.min.y) / 2 }
}
