use crate::bench::{hertz, known, pair, table, volts};
use ecad_bench::{ABOVE, Bench, Cause, Hum, Noise, Quiet, Work, amps, three};
use ecad_board::{Board, NetId};
use ecad_sim::Complex;
use ecad_wave::Touchstone;
use ecad_wave::dense::Square;
use std::path::Path;
use std::process::ExitCode;

const ABOUT: &str = "\
How much current chips change at once is only a guess, unless --step tells it. Above 30 MHz a chip lives from what is
inside of it, so nothing is asked of the board there.";

#[derive(Default)]
struct Wanted<'a> {
    names: Vec<&'a str>,
    allowed: Option<f64>,
    steps: Vec<(&'a str, f64)>,
    picture: Option<&'a str>,
    table: Option<&'a str>,
    to: Option<&'a str>,
    spare: bool,
    all: bool,
}

pub fn ohms(ohms: f64) -> String {
    amps(ohms).replace('A', "Ω")
}

/// `ecad impedance BOARD [NET|PART...] ...`
pub fn run(file: &str, options: &[&str]) -> crate::Outcome {
    let (variant, options) = crate::variants::taken(options)?;
    let mut wanted = Wanted::default();
    let mut others: Vec<&str> = Vec::new();
    let mut options = options.iter().copied();
    while let Some(o) = options.next() {
        let mut next = |what: &str| options.next().ok_or(format!("{o} needs {what}"));
        match o {
            "--allow" => {
                let text = next("a number of percent")?;
                let share = text.trim_end_matches('%').parse::<f64>().ok().filter(|v| *v > 0.0 && *v < 100.0);
                wanted.allowed = Some(share.ok_or("--allow needs a number of percent, such as 3")? / 100.0);
            }
            "--step" => wanted.steps.push(pair(next("PART=AMPS")?)?),
            "--picture" => wanted.picture = Some(next("a file")?),
            "--table" => wanted.table = Some(next("a file")?),
            "--to" => wanted.to = Some(next("a file")?),
            "--spare" => wanted.spare = true,
            "--all" => wanted.all = true,
            "--supply" | "--load" => others.extend([o, next("NAME=NUMBER")?]),
            _ if o.starts_with("--") => return Err(format!("unknown option {o}").into()),
            _ => wanted.names.push(o),
        }
    }
    let board = ecad_bench::filled(crate::variants::board(Path::new(file), variant)?)?;
    let (roles, intent) = known(file, &board);
    let mut settings = crate::bench::Options::read(&others)?.settings(&board, &roles)?;
    settings.allowed = wanted.allowed.unwrap_or(settings.allowed);
    let part_named = |name: &str| roles.parts.iter().position(|p| p.reference.eq_ignore_ascii_case(name));
    for &(name, step) in &wanted.steps {
        let part = part_named(name).ok_or(format!("there is no part {name}"))?;
        settings.steps.push((part as u32, step.abs()));
    }
    let net_named = |name: &str| {
        let is_it = |n: &String| n == name || n.rsplit('/').next() == Some(name);
        board.nets.iter().position(is_it).map(|i| NetId(i as u32))
    };
    let (mut parts, mut nets) = (Vec::new(), Vec::new());
    for name in &wanted.names {
        match (net_named(name), part_named(name)) {
            (Some(net), _) => nets.push(net),
            (_, Some(part)) => parts.push(part as u32),
            _ => return Err(format!("there is no net or part {name}").into()),
        }
    }
    let bench = Bench::new(&board, &roles, &intent, &settings);
    let most = bench.run(Work::Most)?;
    let (mut noise, spare) = match wanted.spare {
        true => bench.spare(&most),
        false => (bench.noise(&most), Vec::new()),
    };
    if !wanted.names.is_empty() {
        for s in &mut noise.supplies {
            let is_net = nets.contains(&s.net);
            s.chips.retain(|c| is_net || parts.contains(&c.part) || nets.contains(&c.net));
        }
        noise.supplies.retain(|s| !s.chips.is_empty() || nets.contains(&s.net));
        if noise.supplies.is_empty() {
            return Err(format!("{} is no supply, and no chip that takes current from one", wanted.names.join(", ")).into());
        }
    }
    let net = |n: NetId| board.nets[n.0 as usize].as_str();
    let name = |p: u32| roles.parts[p as usize].reference.clone();

    if noise.supplies.iter().all(|s| s.chips.is_empty()) {
        println!("No chip on this board takes its current from a supply that is known");
        return Ok(ExitCode::SUCCESS);
    }
    println!(
        "Impedance of the supplies at each chip, so that steps of its current shake them by {} % at most",
        three(100.0 * settings.allowed)
    );
    if !noise.has_plane {
        println!("There is no plane of ground, so all of this is only rough");
    }
    let is_fine = |s: &&Hum| !s.chips.iter().any(Quiet::is_over);
    let (fine, bad): (Vec<&Hum>, Vec<&Hum>) = noise.supplies.iter().partition(is_fine);
    let is_shown = wanted.all || !wanted.names.is_empty();
    for s in bad.iter().chain(fine.iter().filter(|_| is_shown)).filter(|s| !s.chips.is_empty()) {
        supply(s, &noise, &board, &name, is_shown);
        if let Some((_, own)) = spare.iter().find(|o| o.0 == s.net) {
            let names: Vec<String> = own.iter().map(|&p| name(p)).collect();
            println!("  No chip would miss {}. Data sheets may ask for them all the same.", names.join(", "));
        }
    }
    let quiet: Vec<&str> = fine.iter().filter(|s| !is_shown && !s.chips.is_empty()).map(|s| net(s.net)).collect();
    if !quiet.is_empty() {
        println!("\nAll is well on {}", quiet.join(", "));
    }
    for (own, parts) in spare.iter().filter(|o| !is_shown && fine.iter().any(|s| s.net == o.0)) {
        let names: Vec<String> = parts.iter().map(|&p| name(p)).collect();
        println!("  {}: no chip would miss {}. Data sheets may ask for them all the same.", net(*own), names.join(", "));
    }
    println!("\n{ABOUT}");

    let chips: Vec<(&Hum, &Quiet)> =
        noise.supplies.iter().flat_map(|s| s.chips.iter().map(move |c| (s, c))).collect();
    let title = |c: &Quiet| format!("{} at {}", net(c.net), name(c.part));
    if let Some(file) = wanted.table {
        let quoted = |t: String| format!(",\"{}\"", t.replace('"', "\"\""));
        let mut text = "hertz".to_owned();
        chips.iter().for_each(|(_, c)| {
            text += &quoted(format!("{} ohms", title(c)));
            text += &quoted(format!("{} degrees", title(c)));
        });
        for (i, f) in noise.hertz.iter().enumerate() {
            text += &format!("\n{f:.0}");
            chips.iter().for_each(|(_, c)| {
                text += &format!(",{:.6},{:.2}", c.measured[i].magnitude(), c.measured[i].phase());
            });
        }
        std::fs::write(file, text + "\n")?;
        println!("{file} has the impedance at each frequency.");
    }
    if let Some(file) = wanted.to {
        let [(_, chip)] = chips[..] else {
            return Err(format!("{file} takes one chip on one supply: name it, such as U1").into());
        };
        let to_wave = |z: &Complex| (*z - 50.0.into()) / (*z + 50.0.into());
        let values = chip.measured.iter().map(|z| Square::from_fn(1, |_, _| to_wave(z))).collect();
        let seen = Touchstone { hertz: noise.hertz.clone(), values, ohms: vec![50.0] };
        std::fs::write(file, seen.write(&[&format!("Impedance of {}", title(chip))]))?;
        println!("{file} has the supply as {} sees it.", name(chip.part));
    }
    if let Some(file) = wanted.picture {
        let mut shown = chips.clone();
        shown.sort_by(|a, b| share(b.1).total_cmp(&share(a.1)));
        shown.truncate(COLOURS.len());
        let curves: Vec<(String, &Quiet)> = shown.iter().map(|(_, c)| (title(c), *c)).collect();
        std::fs::write(file, picture(&noise.hertz, &curves))?;
        let which = if chips.len() > shown.len() { " the worst chips" } else { "" };
        println!("{file} shows{which} the impedance at each frequency.");
    }
    Ok(ExitCode::SUCCESS)
}

fn share(c: &Quiet) -> f64 {
    c.worst.1 / c.wanted
}

fn supply(s: &Hum, noise: &Noise, board: &Board, name: &dyn Fn(u32) -> String, all: bool) {
    let net = |n: NetId| board.nets[n.0 as usize].as_str();
    println!("\n{}, {}", net(s.net), volts(s.volts));
    let mut chips: Vec<&Quiet> = s.chips.iter().collect();
    chips.sort_by(|a, b| share(b).total_cmp(&share(a)));
    let few = if all { chips.len() } else { 6 };
    let over = chips.iter().filter(|c| c.is_over()).count();
    let rows: Vec<Vec<String>> = chips
        .iter()
        .filter(|c| all || c.is_over())
        .take(few)
        .map(|c| {
            let on = if c.net == s.net { String::new() } else { format!(" on {}", net(c.net)) };
            let ranges: Vec<String> = c
                .over(&noise.hertz)
                .iter()
                .take(3)
                .map(|r| match r[1] >= 0.99 * ABOVE {
                    true => format!("from {} on", hertz(r[0])),
                    false if r[0] == r[1] => format!("at {}", hertz(r[0])),
                    false => format!("{} to {}", hertz(r[0]), hertz(r[1])),
                })
                .collect();
            vec![
                format!("{}{on}", name(c.part)),
                format!("{} at {}", ohms(c.worst.1), hertz(c.worst.0)),
                format!("should be {} for steps of {}", ohms(c.wanted), amps(c.step)),
                if ranges.is_empty() { "fine".to_owned() } else { format!("too high {}", ranges.join(", ")) },
            ]
        })
        .collect();
    table(&rows);
    if !all && over > few {
        println!("  {} more with --all", over - few);
    }
    if let Some(c) = chips.first().filter(|c| c.is_over()) {
        println!("  {}: {}", name(c.part), Cause::all_say(&c.causes, name));
    }
    match &s.cure {
        Some(cure) => {
            let does: Vec<String> = cure.changes.iter().map(|c| c.says(name)).collect();
            let gets = match cure.is_enough() {
                true => "Then all is well".to_owned(),
                false => format!("Then it is {} instead of {} times as high as it should be", three(cure.after), three(cure.before)),
            };
            println!("  To do: {}. {gets}.", does.join("; "));
        }
        None if over > 0 => println!("  No capacitor helps here."),
        None => {}
    }
    if all && !s.capacitors.is_empty() {
        println!("  Capacitors as they are here");
        let rows: Vec<Vec<String>> = s
            .capacitors
            .iter()
            .map(|c| {
                let farads = |v: f64| amps(v).replace('A', "F");
                let left = if c.farads < 0.9 * c.told { format!("{} left", farads(c.farads)) } else { String::new() };
                vec![
                    format!("  {}", name(c.part)),
                    farads(c.told),
                    left,
                    ohms(c.ohms),
                    format!("{} nH", three(c.henries * 1e9)),
                    format!("best at {}", hertz(c.hertz())),
                ]
            })
            .collect();
        table(&rows);
    }
}

const COLOURS: [&str; 5] = ["#2563c9", "#d9601a", "#2f8f5b", "#a13fb0", "#6b7280"];
/// The plot: left, top, wide, high.
const PLOT: [f64; 4] = [80.0, 56.0, 700.0, 380.0];

/// The impedance over the frequency, both in powers of ten.
fn picture(hertz: &[f64], curves: &[(String, &Quiet)]) -> String {
    let [left, top, wide, high] = PLOT;
    let all = curves.iter().flat_map(|c| c.1.ohms.iter().map(|o| f64::from(*o)).chain([c.1.wanted]));
    let (low, most) = all.fold((f64::MAX, f64::MIN), |a, v| (a.0.min(v), a.1.max(v)));
    let (low, most) = (low.max(1e-6).log10().floor(), most.max(1e-5).log10().ceil());
    let ends = [hertz[0].log10(), hertz[hertz.len() - 1].log10()];
    let x = |f: f64| left + wide * (f.log10() - ends[0]) / (ends[1] - ends[0]);
    let y = |o: f64| top + high * (most - o.max(1e-6).log10()) / (most - low).max(1.0);
    let line = |points: &[(f64, f64)], more: &str| {
        let all: Vec<String> = points.iter().map(|(x, y)| format!("{x:.1},{y:.1}")).collect();
        format!(r#"<polyline points="{}" fill="none" {more}/>"#, all.join(" "))
    };
    let text = |x: f64, y: f64, anchor: &str, words: &str| {
        let words = words.replace('&', "&amp;").replace('<', "&lt;");
        format!(r##"<text x="{x:.1}" y="{y:.1}" text-anchor="{anchor}" fill="#1f2933" font-size="13">{words}</text>"##)
    };
    let tall = top + high + 60.0 + 20.0 * curves.len() as f64;
    let mut out = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 820 {tall}" font-family="system-ui, sans-serif"><rect width="820" height="{tall}" fill="#ffffff"/>"##
    );
    out += &text(left, 28.0, "start", "Impedance of the supply. Dashed: the most it should be");
    let grid = r##"stroke="#dfe3e8" stroke-width="1""##;
    for d in ends[0].ceil() as i32..=ends[1].floor() as i32 {
        let f = 10f64.powi(d);
        out += &line(&[(x(f), top), (x(f), top + high)], grid);
        out += &text(x(f), top + high + 20.0, "middle", &self::hertz(f));
    }
    for d in low as i32..=most as i32 {
        let o = 10f64.powi(d);
        out += &line(&[(left, y(o)), (left + wide, y(o))], grid);
        out += &text(left - 8.0, y(o) + 4.0, "end", &ohms(o));
    }
    for (i, (name, c)) in curves.iter().enumerate() {
        let colour = COLOURS[i % COLOURS.len()];
        let points: Vec<(f64, f64)> =
            hertz.iter().zip(&c.ohms).map(|(f, o)| (x(*f), y(f64::from(*o)))).collect();
        out += &line(&points, &format!(r#"stroke="{colour}" stroke-width="2" stroke-linejoin="round""#));
        let wanted = [(x(c.first), y(c.wanted)), (x(ABOVE), y(c.wanted))];
        out += &line(&wanted, &format!(r#"stroke="{colour}" stroke-width="1.5" stroke-dasharray="6 4""#));
        let at = top + high + 48.0 + 20.0 * i as f64;
        out += &format!(r#"<rect x="{left}" y="{:.1}" width="18" height="4" fill="{colour}"/>"#, at - 7.0);
        let words = format!("{name}: {} at {}, should be {}", ohms(c.worst.1), self::hertz(c.worst.0), ohms(c.wanted));
        out += &text(left + 26.0, at, "start", &words);
    }
    out + "</svg>\n"
}
