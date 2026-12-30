//! `ecad first`: the first switch-on of a real board, step by step, and what is probably broken.

use ecad_bench::{Act, First, Settings, Tips, three};
use ecad_board::{Board, Layer, NetId};
use ecad_schematic::Design;
use std::path::Path;
use std::process::ExitCode;

/// How many suspects are named.
const FEW: usize = 6;

pub fn run(file: &str, options: &[&str]) -> crate::Outcome {
    let (variant, options) = crate::variants::taken(options)?;
    let board = crate::variants::board(Path::new(file), variant)?;
    let net = |name: &str| {
        let is_it = |n: &String| !n.is_empty() && (n == name || n.rsplit('/').next() == Some(name));
        board.nets.iter().position(is_it).map(|i| NetId(i as u32)).ok_or_else(|| format!("there is no net {name}"))
    };
    let mut settings = Settings::default();
    let mut read = Vec::new();
    let mut options = &options[..];
    loop {
        options = match options {
            ["--supply", supply, rest @ ..] => {
                let (name, volts) = crate::bench::pair(supply)?;
                settings.volts.push((net(name)?, volts));
                rest
            }
            [reading, rest @ ..] if reading.contains('=') => {
                let (name, volts) = crate::bench::pair(reading)?;
                read.push((net(name)?, volts));
                rest
            }
            [] => break,
            [other, ..] => return Err(format!("`{other}`: write what you measured as NET=VOLTS, such as +3V3=2.9").into()),
        };
    }
    let schematic = Path::new(file).with_extension("kicad_sch");
    let design = schematic.exists().then(|| Design::load(&schematic).ok()).flatten();
    let first = First::of(board.clone(), design.as_ref(), &settings)?;
    match read.is_empty() {
        true => steps(&board, &first),
        false => judge(&board, &first, &read),
    }
    Ok(ExitCode::SUCCESS)
}

fn name(board: &Board, net: NetId) -> &str {
    &board.nets[net.0 as usize]
}

/// `red on C5 pin 1 (12.3, 40 on the back)`.
fn places(board: &Board, tips: &Tips) -> String {
    let place = |r: ecad_roles::PadRef| {
        let f = &board.footprints[r.part as usize];
        let pad = &f.pads[r.pad as usize];
        let side = if f.side == Layer::B_CU { ", back" } else { "" };
        let mm = |v: i32| format!("{:.1}", f64::from(v) * 1e-6);
        format!("{} pin {} (at {}, {}{side})", f.reference(), pad.number, mm(pad.position.x), mm(pad.position.y))
    };
    format!("Red tip on {}, black tip on {}.", place(tips.red), place(tips.black))
}

fn steps(board: &Board, first: &First) {
    println!("Before you begin");
    first.cautions.iter().for_each(|c| println!("  ! {c}"));
    for (i, step) in first.steps.iter().enumerate() {
        println!("\n{}. {}", i + 1, step.title);
        println!("   {}", step.text);
        if let Some((low, high)) = step.range {
            match high.is_finite() {
                true => println!("   Should be {} to {} V", three(low), three(high)),
                false => println!("   Should be more than {} Ω", three(low)),
            }
        }
        if let Some(tips) = step.tips.as_ref().filter(|_| step.act != Act::Feed) {
            println!("   {}", places(board, tips));
        }
        if !step.wrong.is_empty() {
            println!("   If not:");
            step.wrong.iter().for_each(|w| println!("   - {}.", w.trim_end_matches('.')));
        }
    }
    if first.is_stopped {
        println!("\nThis help ends here, as the rest is work on the mains.");
        return;
    }
    if first.cases.left_out > 0 {
        println!("\n{} faults of parts far from the supplies were not tried.", first.cases.left_out);
    }
    println!("\nSomething else than it should be? Tell all that you measured, right or wrong, and Falkonda says what is");
    println!("probably broken: ecad first BOARD +5V=5.02 +3V3=1.1");
}

fn judge(board: &Board, first: &First, read: &[(NetId, f64)]) {
    if first.is_stopped {
        println!("This board is made for the mains, so nothing is said about what is broken on it. Have it done by somebody who is trained.");
        return;
    }
    let verdict = first.judge(read);
    println!("Measured");
    let rows: Vec<Vec<String>> = read.iter().map(|&(net, volts)| {
        let (low, high) = first.cases.range(net);
        let is_right = !verdict.wrong.contains(&net);
        let says = if is_right { "as it should be" } else { "NOT as it should be" };
        vec![name(board, net).to_owned(), format!("{} V", three(volts)), format!("should be {} to {} V", three(low), three(high)), says.to_owned()]
    }).collect();
    crate::bench::table(&rows);
    if verdict.wrong.is_empty() {
        println!("\nAll of this is as it should be. That does not prove that the board is right: go on with the next step of `ecad first`.");
        return;
    }
    if verdict.suspects.is_empty() {
        println!("\n{}", first.otherwise(read));
        return;
    }
    println!("\nProbably, the likeliest first");
    for s in verdict.suspects.iter().take(FEW) {
        let case = &first.cases.all[s.case];
        let at: Vec<String> = verdict.wrong.iter().map(|n| format!("{} at {} V", name(board, *n), three(case.volts[n.0 as usize]))).collect();
        println!("  {}. That would give {}.", capital(&case.says), at.join(", "));
    }
    if verdict.suspects.len() > FEW {
        println!("  {} more would fit too.", verdict.suspects.len() - FEW);
    }
    if let Some(next) = verdict.next {
        println!("\nMeasure {} next, that tells them apart:", name(board, next));
        for s in verdict.suspects.iter().take(FEW) {
            let case = &first.cases.all[s.case];
            println!("  {} V if {}", three(case.volts[next.0 as usize]), case.says);
        }
    }
    if let Some(tips) = verdict.next.and_then(|n| first.tips.get(&n)) {
        println!("  {}", places(board, tips));
    }
    println!("\nSwitch off before you solder. These are causes worked out by a simulation, not a proof.");
}

fn capital(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().into_iter().flat_map(char::to_uppercase).chain(letters).collect()
}
