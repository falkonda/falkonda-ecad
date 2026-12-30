use crate::Outcome;
use ecad_compute::{Choice, Compute};
use ecad_product::{By, Cable, End, Finding, Fix, Level, Link, Member, Place, Product, Spot, Whole, cables, family, how, join_sure, judge, make, members, suggest, wires};
use ecad_together::{Body, bodies, clashes, stand};
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;

type Boards = Vec<Option<Arc<Member>>>;

/// `ecad product FILE [what] ...`
pub fn run(file: &str, words: &[&str]) -> Outcome {
    let path = Path::new(file);
    if !ecad_product::is_product(path) {
        return Err(format!("{file}: such a file ends in .{}", ecad_product::ENDING).into());
    }
    let json = words.contains(&"--json");
    let words: Vec<&str> = words.iter().copied().filter(|w| *w != "--json").collect();
    if let ["new", ref projects @ ..] = words[..] {
        return new(path, projects);
    }
    let mut product = Product::open(path)?;
    let boards = |product: &Product| -> Boards {
        let read = members(product, path);
        read.into_iter().map(|m| m.map_err(|e| eprintln!("{e}")).ok()).collect()
    };
    match words[..] {
        [] => return show(&product, boards(&product), json),
        ["add", ref rest @ ..] => {
            let (projects, name) = match rest {
                [projects @ .., "--name", name] => (projects, Some(*name)),
                _ => (rest, None),
            };
            add(&mut product, path, projects, name)?;
            let boards = boards(&product);
            joined(&join_sure(&mut product, &boards));
        }
        ["begin", ref rest @ ..] => {
            let boards = boards(&product);
            begin(&mut product, path, boards, rest)?;
        }
        ["remove", board] => {
            product.board(board).ok_or_else(|| no_board(&product, board))?;
            product.remove(board);
        }
        ["rename", old, new] => {
            product.board(old).ok_or_else(|| no_board(&product, old))?;
            product.rename(old, new)?;
        }
        ["join", a, b, ref options @ ..] => {
            let boards = boards(&product);
            join(&mut product, boards, [a, b], options)?;
        }
        ["cut", plug] => {
            let end = end(plug)?;
            let link = product.link_of(&end).ok_or(format!("{plug} is not joined to anything"))?;
            println!("took out {}", product.links.remove(link).title());
        }
        ["suggest"] => {
            let found = suggest(&Whole::new(&product, boards(&product)));
            for s in &found {
                println!("{}  {}  {} of {} pins agree{}", s.link.title(), by(&s.link.by), s.agree, s.named, if s.is_sure { "" } else { "?" });
            }
            if found.is_empty() {
                println!("no plugs that seem to belong together");
            }
            return Ok(ExitCode::SUCCESS);
        }
        ["suggest", "--join"] => {
            let found = suggest(&Whole::new(&product, boards(&product)));
            let links: Vec<Link> = found.into_iter().map(|s| s.link).collect();
            joined(&links);
            links.into_iter().for_each(|l| {
                product.join(l);
            });
        }
        ["pins", plug] => return pins(&product, boards(&product), &end(plug)?),
        ["follow", net] => return follow(&product, boards(&product), net),
        ["fix", ref numbers @ ..] => {
            let boards = boards(&product);
            fix(&mut product, boards, numbers)?;
        }
        ["together"] => return together(&product, boards(&product), path, None),
        ["step", out] => return together(&product, boards(&product), path, Some(Path::new(out))),
        ["gap", plug, gap] => {
            let link = product.link_of(&end(plug)?).filter(|l| product.links[*l].by == By::Plugged);
            let link = link.ok_or(format!("{plug} does not sit in another plug"))?;
            product.links[link].gap_mm = match gap {
                "usual" => None,
                _ => Some(gap.parse().ok().filter(|g: &f64| *g >= 0.0 && g.is_finite()).ok_or(format!("{gap} is no distance in mm"))?),
            };
        }
        ["put", board, ref place @ ..] => {
            let at = product.place_of(board).ok_or_else(|| no_board(&product, board))?;
            product.boards[at].spot = spot(place)?;
        }
        ["accept", ref numbers @ ..] => {
            let boards = boards(&product);
            accept(&mut product, boards, numbers)?;
        }
        ["make", folder] => {
            let made = make(&product, &boards(&product), path, Path::new(folder))?;
            println!("wrote {} files to {folder}", made.files);
            for (i, d) in made.doubts.iter().enumerate() {
                eprintln!("{}{d}", if i == 0 { "Not finished: " } else { "              " });
            }
            return Ok(if made.doubts.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE });
        }
        _ => return Err(format!("ecad product can't do: {}. See ecad help", words.join(" ")).into()),
    }
    product.save(path)?;
    Ok(ExitCode::SUCCESS)
}

/// `X,Y,Z [--turn DEGREES] [--over]`, or `free`.
fn spot(words: &[&str]) -> Result<Option<Spot>, String> {
    let [at, options @ ..] = words else { return Err("where to? X,Y,Z in mm, or free".to_owned()) };
    if *at == "free" {
        return Ok(None);
    }
    let numbers: Vec<f64> = at.split(',').filter_map(|n| n.trim().parse().ok()).filter(|n: &f64| n.is_finite()).collect();
    let at: [f64; 3] = numbers.try_into().map_err(|_| format!("{at} is no place such as 10,0,25"))?;
    let mut out = Spot { at, ..Spot::default() };
    let mut options = options.iter();
    while let Some(o) = options.next() {
        match *o {
            "--over" => out.is_over = true,
            "--turn" => out.turn = options.next().and_then(|n| n.parse().ok()).filter(|n: &f64| n.is_finite()).ok_or("--turn needs degrees")?,
            _ => return Err(format!("unknown option {o}")),
        }
    }
    Ok(Some(out))
}

/// Puts the boards into each other and tells what is in the way, or writes them all into one STEP file.
fn together(product: &Product, boards: Boards, path: &Path, step: Option<&Path>) -> Outcome {
    if let Some(out) = step
        && !out.extension().is_some_and(|e| e.eq_ignore_ascii_case("step") || e.eq_ignore_ascii_case("stp"))
    {
        return Err("the file to write has to end in .step or .stp".into());
    }
    let whole = Whole::new(product, boards);
    let read = bodies(product, path, &mut Vec::new(), ecad_together::open, None, &Compute::new(Choice::default()));
    let all: Vec<Option<Arc<Body>>> = read.into_iter().map(|b| b.map_err(|e| eprintln!("{e}")).ok()).collect();
    let stood = stand(&whole, &all);
    if let Some(out) = step {
        let there = product.boards.iter().zip(&all).zip(&stood.places);
        let members: Vec<ecad_step::Member> = there
            .filter_map(|((b, body), place)| {
                let body = body.as_deref()?;
                Some(ecad_step::Member { name: &b.name, board: &body.board, space: &body.space, shelf: &body.shelf, place: (*place)? })
            })
            .collect();
        let cables = ecad_together::cables(&whole, &stood);
        let done = ecad_step::write_all(&members, &cables, &product.name, &ecad_fab::Stamp::now().time, ecad_step::Options::default());
        std::fs::write(out, &done.text)?;
        println!("wrote {}: {} boards with {} parts, {} cables", out.display(), members.len(), done.parts, cables.len());
        done.says().iter().for_each(|l| println!("  {l}"));
        return Ok(ExitCode::SUCCESS);
    }
    for (b, place) in product.boards.iter().zip(&stood.places) {
        let Some(p) = place else { continue };
        let [x, y, z] = p.origin;
        println!("{:<20} {x:8.1} {y:8.1} {z:8.1} mm{}", b.name, if b.spot.is_some() { "" } else { "  (found by itself)" });
    }
    for (l, joint) in product.links.iter().zip(&stood.joints) {
        if let Some(gap) = joint.and_then(|j| j.gap) {
            println!("{}  {gap:.1} mm between the boards{}", l.title(), if joint.is_some_and(|j| j.is_guess) { ", by usual sizes" } else { "" });
        }
    }
    println!();
    let mut found = stood.findings.clone();
    found.extend(clashes(&whole, &all, &stood));
    found.sort_by_key(|f| f.level);
    found.iter().filter(|f| !f.is_accepted).for_each(|f| println!("{}", line(f)));
    if found.is_empty() {
        println!("nothing is in the way");
    }
    let is_wrong = all.iter().any(Option::is_none) || found.iter().any(|f| f.level == Level::Wrong && !f.is_accepted);
    Ok(if is_wrong { ExitCode::FAILURE } else { ExitCode::SUCCESS })
}

fn no_board(product: &Product, name: &str) -> String {
    let names: Vec<&str> = product.boards.iter().map(|b| &*b.name).collect();
    format!("there is no board {name}, but {}", names.join(", "))
}

fn end(text: &str) -> Result<End, String> {
    End::parse(text).ok_or(format!("{text} is not a plug of a board, such as Main.J3"))
}

fn by(by: &By) -> String {
    match by {
        By::Plugged => "plugged together".to_owned(),
        By::Cable(c) => format!("cable of {} mm", c.length_mm),
    }
}

fn joined(links: &[Link]) {
    links.iter().for_each(|l| println!("joined {}  {}", l.title(), by(&l.by)));
}

fn add(product: &mut Product, path: &Path, projects: &[&str], name: Option<&str>) -> Result<(), String> {
    if projects.is_empty() {
        return Err("which projects? Name their .kicad_pro files".to_owned());
    }
    for p in projects {
        let project = Path::new(p);
        // An own project is one with any of its files.
        if !["kicad_pro", "kicad_sch", "kicad_pcb", "sch"].iter().any(|e| project.with_extension(e).is_file()) {
            return Err(format!("{p}: there is no such project"));
        }
        println!("added {}", product.add(path, project, name));
    }
    Ok(())
}

fn new(path: &Path, projects: &[&str]) -> Outcome {
    if path.exists() {
        return Err(format!("{} is there already", path.display()).into());
    }
    let mut product = Product::new(path.file_stem().unwrap_or_default().to_string_lossy());
    add(&mut product, path, projects, None)?;
    let boards: Boards = members(&product, path).into_iter().map(|m| m.map_err(|e| eprintln!("{e}")).ok()).collect();
    joined(&join_sure(&mut product, &boards));
    product.save(path)?;
    Ok(ExitCode::SUCCESS)
}

fn join(product: &mut Product, boards: Boards, plugs: [&str; 2], options: &[&str]) -> Result<(), String> {
    let ends = [end(plugs[0])?, end(plugs[1])?];
    if ends[0] == ends[1] {
        return Err("a plug can't go into itself".to_owned());
    }
    let whole = Whole::new(product, boards.clone());
    for e in &ends {
        whole.plug(e)?;
    }
    let mut link = Link::new(ends[0].clone(), ends[1].clone(), how(&whole, ends.clone()));
    let mut by_name = false;
    let mut options = options.iter();
    while let Some(o) = options.next() {
        let mut number = |what: &str| options.next().and_then(|n| n.parse::<f64>().ok()).filter(|n| *n > 0.0 && n.is_finite()).ok_or(format!("{o} needs {what}"));
        match *o {
            "--plugged" => link.by = By::Plugged,
            "--cable" => link.by = By::Cable(Cable { length_mm: number("its length in mm")?, ..link.cable().copied().unwrap_or_default() }),
            "--wire" => link.by = By::Cable(Cable { wire_mm2: Some(number("the copper of a wire in mm²")?), ..link.cable().copied().unwrap_or_default() }),
            "--by-name" => by_name = true,
            "--pins" => {
                let text = options.next().ok_or("--pins needs pairs such as 1=2,2=1")?;
                let pair = |p: &str| p.split_once('=').map(|(a, b)| [a.trim().to_owned(), b.trim().to_owned()]).ok_or(format!("{p} is not a pair such as 1=2"));
                link.pins = Some(text.split(',').map(pair).collect::<Result<_, _>>()?);
            }
            _ => return Err(format!("unknown option {o}")),
        }
    }
    if link.pins.is_some() && link.cable().is_none() {
        return Err("which pins meet can only be chosen for a cable".to_owned());
    }
    if by_name {
        if link.cable().is_none() {
            link.by = By::Cable(Cable::default());
        }
        link.pins = wires::by_name(&whole, &whole.see(&link)).or(link.pins);
    }
    joined(std::slice::from_ref(&link));
    let at = product.join(link);
    // What is wrong with it is told at once.
    let whole = Whole::new(product, boards);
    judge(&whole).iter().filter(|f| f.link == Some(at)).for_each(|f| println!("{}", line(f)));
    Ok(())
}

fn line(f: &Finding) -> String {
    let level = match f.level {
        Level::Wrong => "wrong",
        Level::Doubt => "look",
        Level::Note => "note",
    };
    let fix = if f.fix.is_some() { " (ecad product FILE fix does it)" } else { "" };
    format!("{level}: {}\n       {}{fix}", f.says, f.help)
}

fn show(product: &Product, boards: Boards, json: bool) -> Outcome {
    let is_whole = boards.iter().all(Option::is_some);
    let whole = Whole::new(product, boards);
    let found = judge(&whole);
    let is_wrong = !is_whole || found.iter().any(|f| f.level == Level::Wrong && !f.is_accepted);
    if json {
        println!("{}", as_json(&whole, &found));
        return Ok(if is_wrong { ExitCode::FAILURE } else { ExitCode::SUCCESS });
    }
    for (i, b) in product.boards.iter().enumerate() {
        let plugs = whole.member(i).map_or(0, |m| m.plugs().count());
        println!("{}  {}  {plugs} plugs", b.name, b.project);
    }
    println!();
    for (i, l) in product.links.iter().enumerate() {
        let wire = wires::used(&whole, i).filter(|_| l.cable().is_some()).and_then(|u| u.wire);
        println!("{}  {}{}", l.title(), by(&l.by), wire.map(|w| format!(", {} wires of {}", whole.links[i].wires.len(), family::wire_name(w))).unwrap_or_default());
    }
    let open = suggest(&whole).len();
    if open > 0 {
        println!("{open} more seem to belong together: ecad product FILE suggest");
    }
    println!();
    for (i, f) in found.iter().enumerate().filter(|(_, f)| !f.is_accepted) {
        println!("[{}] {}", i + 1, line(f));
    }
    let accepted = found.iter().filter(|f| f.is_accepted).count();
    if accepted > 0 {
        println!("{accepted} said to be fine");
    }
    if found.is_empty() {
        println!("nothing wrong between the boards");
    }
    Ok(if is_wrong { ExitCode::FAILURE } else { ExitCode::SUCCESS })
}

fn as_json(whole: &Whole, found: &[Finding]) -> serde_json::Value {
    use serde_json::json;
    let product = whole.product;
    let boards = product.boards.iter().enumerate().map(|(i, b)| {
        let plugs: Vec<&str> = whole.member(i).map(|m| m.plugs().map(|p| &*p.reference).collect()).unwrap_or_default();
        json!({ "name": b.name, "project": b.project, "is_read": whole.member(i).is_some(), "plugs": plugs })
    });
    let links = product.links.iter().zip(&whole.links).map(|(l, s)| {
        let wires = s.wires.iter().map(|w| json!({ "pins": w.numbers, "nets": whole.nets_of(s, w).map(|n| n.map(|n| whole.title(n))) }));
        json!({ "from": l.ends[0].to_string(), "to": l.ends[1].to_string(), "length_mm": l.cable().map(|c| c.length_mm), "wires": wires.collect::<Vec<_>>() })
    });
    let findings = found.iter().enumerate().map(|(i, f)| {
        let places = f.places.iter().map(|(b, p)| match p {
            Place::Part(r) => json!({ "board": whole.name(*b), "part": r }),
            Place::Net(n) => json!({ "board": whole.name(*b), "net": n }),
        });
        json!({ "number": i + 1, "level": format!("{:?}", f.level).to_lowercase(), "kind": f.kind, "says": f.says, "help": f.help,
            "link": f.link.map(|l| product.links[l].title()), "can_fix": f.fix.is_some(), "is_accepted": f.is_accepted, "places": places.collect::<Vec<_>>() })
    });
    json!({ "name": product.name, "boards": boards.collect::<Vec<_>>(), "links": links.collect::<Vec<_>>(), "findings": findings.collect::<Vec<_>>() })
}

fn pins(product: &Product, boards: Boards, plug: &End) -> Outcome {
    let whole = Whole::new(product, boards);
    whole.plug(plug)?;
    let link = product.link_of(plug).ok_or(format!("{plug} is not joined to anything"))?;
    let (l, seen) = (&product.links[link], &whole.links[link]);
    // The asked one first.
    let k = usize::from(l.ends[0] != *plug);
    println!("{}  {}", l.title(), by(&l.by));
    for w in &seen.wires {
        let nets = whole.nets_of(seen, w).map(|n| n.map_or("-".to_owned(), |n| whole.title(n)));
        println!("{:>4} {:<24} {:>4} {}", w.numbers[k], nets[k], w.numbers[1 - k], nets[1 - k]);
    }
    if let Some(made) = cables::cables(&whole).iter().find(|m| m.link == link) {
        println!();
        for o in cables::orders(std::slice::from_ref(made)) {
            println!("{} {}  {}  {}", o.count, o.unit, o.what, o.number);
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn follow(product: &Product, boards: Boards, net: &str) -> Outcome {
    let whole = Whole::new(product, boards);
    let (board, name) = match net.split_once('.') {
        Some((b, n)) if product.board(b).is_some() => (product.place_of(b), n),
        _ => (None, net),
    };
    let mut seen = Vec::new();
    for at in whole.find(name, board) {
        if seen.contains(&at) {
            continue;
        }
        let all = whole.one_with(at);
        for n in &all {
            let (Some(member), Some(net)) = (whole.member(n.0), whole.net(*n)) else { continue };
            let pins: Vec<String> = net.pins.iter().map(|&(p, i)| format!("{}.{}", member.parts[p].reference, member.parts[p].pins[i].number)).collect();
            println!("{:<30} {}", whole.says(*n), pins.join(" "));
        }
        println!();
        seen.extend(all);
    }
    if seen.is_empty() { Err(format!("no board has a net {name}").into()) } else { Ok(ExitCode::SUCCESS) }
}

/// The findings with these numbers.
fn chosen<'a>(found: &'a [Finding], numbers: &[&str]) -> Result<Vec<&'a Finding>, String> {
    let one = |n: &&str| n.parse::<usize>().ok().and_then(|n| found.get(n.checked_sub(1)?)).ok_or(format!("there is no finding {n}"));
    numbers.iter().map(one).collect()
}

fn fix(product: &mut Product, boards: Boards, numbers: &[&str]) -> Result<(), String> {
    let found = judge(&Whole::new(product, boards));
    let all: Vec<&Finding> = if numbers.is_empty() { found.iter().filter(|f| f.fix.is_some() && !f.is_accepted).collect() } else { chosen(&found, numbers)? };
    if all.is_empty() {
        println!("nothing that a cable can put right");
    }
    let mut done: Vec<(Option<usize>, &Fix)> = Vec::new();
    for f in all {
        let Some(fix) = &f.fix else { return Err(format!("this has to be put right on a board: {}", f.says)) };
        // One way to cross the wires puts several things right.
        if !done.contains(&(f.link, fix)) && product.mend(f) {
            let what = match fix {
                Fix::Pins(_) => "crossed the wires of".to_owned(),
                Fix::Wire(w) => format!("took {} for", family::wire_name(*w)),
            };
            println!("{what} {}", f.link.map_or(String::new(), |i| product.links[i].title()));
            done.push((f.link, fix));
        }
    }
    Ok(())
}

fn accept(product: &mut Product, boards: Boards, numbers: &[&str]) -> Result<(), String> {
    let is_not = numbers.contains(&"--not");
    let numbers: Vec<&str> = numbers.iter().copied().filter(|n| *n != "--not").collect();
    let found = judge(&Whole::new(product, boards));
    for f in chosen(&found, &numbers)? {
        product.accepted.retain(|k| *k != f.key);
        if !is_not {
            product.accepted.push(f.key.clone());
        }
        println!("{}: {}", if is_not { "not fine" } else { "fine" }, f.says);
    }
    Ok(())
}

/// `begin NAME Main.J3 Main.J4 [--same-size|--small]`
fn begin(product: &mut Product, path: &Path, boards: Boards, words: &[&str]) -> Result<(), Box<dyn std::error::Error>> {
    use ecad_mate::Size;
    let mut size = Size::default();
    let (mut name, mut plugs): (Option<&str>, Vec<End>) = (None, Vec::new());
    for word in words {
        match *word {
            "--same-size" => size = Size::Same,
            "--small" => size = Size::Around,
            other if other.starts_with("--") => return Err(format!("unknown option {other}").into()),
            other if name.is_none() => name = Some(other),
            other => plugs.push(end(other)?),
        }
    }
    let (Some(name), Some(first)) = (name, plugs.first()) else { return Err("say what to call the new board, and a plug that it goes to: begin top Main.J3".into()) };
    if plugs.iter().any(|p| p.board != first.board) {
        return Err("all these plugs have to be on one board".into());
    }
    let place = product.place_of(&first.board).ok_or_else(|| no_board(product, &first.board))?;
    let member = boards.get(place).and_then(Option::clone).ok_or(format!("{} could not be read", first.board))?;
    let own: Vec<&str> = plugs.iter().map(|p| &*p.plug).collect();
    let from = ecad_mate::From { board: &first.board, member: &member, other: None };
    let done = ecad_mate::begin(product, path, from, &own, name, size)?;
    println!("made {}", done.project.display());
    done.notes.iter().for_each(|n| println!("{n}"));
    done.doubts.iter().for_each(|n| println!("look at this: {n}"));
    joined(&product.links[product.links.len() - own.len()..].to_vec());
    Ok(())
}
