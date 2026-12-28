use crate::Outcome;
use crate::around::{save, texts};
use ecad_schematic::{Design, Nets};
use std::path::Path;
use std::process::ExitCode;

/// `ecad feed SCHEMATIC [--add]`
pub fn run(top: &str, add: bool) -> Outcome {
    let mut design = Design::load(Path::new(top)).map_err(|e| format!("{top}: {e}"))?;
    let nets = Nets::new(&design);
    let pins = ecad_guide::unfed_pins(&design, &nets);
    if pins.is_empty() {
        println!("something feeds every supply");
        return Ok(ExitCode::SUCCESS);
    }
    for (sheet, at) in &pins {
        let parts = &design.parts[design.sheets[*sheet].parts.clone()];
        let pin = parts.iter().find_map(|p| design.pins(p).find(|q| q.at == *at).map(|q| (p, q)));
        if let Some((part, pin)) = pin {
            println!("nothing feeds {} pin {} {}", part.reference, pin.pin.number, pin.name);
        }
    }
    if !add {
        return Ok(ExitCode::SUCCESS);
    }
    let old = texts(&design);
    let fed = ecad_helper::feed::feed(&mut design, &pins)?;
    if fed.is_grounded {
        println!("connected the open ground pins");
    }
    let runs = ecad_helper::rail::words(&fed.runs);
    for line in Some(&runs).filter(|w| !w.is_empty()).into_iter().chain(&fed.notes) {
        println!("{line}");
    }
    match (fed.part, fed.left) {
        (Some(name), _) => println!("added {name}"),
        (None, Some(why)) => println!("left to you: {why}"),
        (None, None) if !fed.is_grounded && runs.is_empty() && fed.notes.is_empty() => println!("left to you: the pin is not on a chip"),
        _ => {}
    }
    save(&design, &old)?;
    Ok(ExitCode::SUCCESS)
}
