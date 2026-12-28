//! What the parts of a design cost, who has them, and what is at home already.

use crate::Outcome;
use ecad_shops::accounts::{self, Farnell, Tme};
use ecad_shops::need;
use ecad_shops::offer::money;
use ecad_shops::{Accounts, Drawer, Memory, Need, Picks, Shop, Way, memory, order, plan, table, tme};
use std::error::Error;
use std::path::Path;
use std::process::ExitCode;

fn is_board(file: &str) -> bool {
    Path::new(file).extension().is_some_and(|e| e == "kicad_pcb")
}

fn needs(file: &str, variant: Option<&str>) -> Result<Vec<Need>, Box<dyn Error>> {
    Ok(match is_board(file) {
        true => ecad_shops::needs_of_board(&crate::variants::board(Path::new(file), variant)?),
        false => ecad_shops::needs_of_design(&crate::variants::design(file, variant)?),
    })
}

fn boards(word: &str) -> Result<u64, String> {
    word.parse().ok().filter(|n| *n > 0).ok_or(format!("how many boards is {word}?"))
}

/// `R1 R2 R3 R4 and 12 more`.
fn some(references: &[String]) -> String {
    const SHOWN: usize = 6;
    match references.len() {
        n if n > SHOWN + 1 => format!("{} and {} more", references[..SHOWN].join(" "), n - SHOWN),
        _ => references.join(" "),
    }
}

pub fn buy(words: &[&str]) -> Outcome {
    let (variant, words) = crate::variants::taken(words)?;
    let (mut file, mut count, mut way, mut ask, mut fill) = (None, 1, Way::Cheapest, false, false);
    let (mut lists, mut out) = (Vec::new(), None);
    let mut words = words.iter();
    while let Some(&word) = words.next() {
        let mut next = || words.next().copied().ok_or(format!("{word} needs a value"));
        match word {
            "--boards" => count = boards(next()?)?,
            "--only" => {
                let name = next()?;
                way = Way::Only(Shop::named(name).unwrap_or(Shop::Other(name.to_owned())));
            }
            "--ask" => ask = true,
            "--fill" => fill = true,
            "--prices" => lists.push(next()?),
            "--list" => out = Some(next()?),
            w if w.starts_with("--") => return Err(format!("unknown option {w}").into()),
            w if file.is_none() => file = Some(w),
            w => return Err(format!("one design at a time, not also {w}").into()),
        }
    }
    let file = file.ok_or("say: ecad parts buy SCHEMATIC, or a board")?;
    let mut needs = needs(file, variant)?;
    if fill {
        needs = give_numbers(file, variant, needs)?;
    }
    if needs.is_empty() {
        println!("there is nothing to buy");
        return Ok(ExitCode::SUCCESS);
    }
    let folder = ecad_shops::folder();
    let mut memory = Memory::open(folder.clone());
    for list in &lists {
        let bytes = std::fs::read(list).map_err(|e| format!("{list}: {e}"))?;
        let name = Path::new(list).file_name().unwrap_or_default().to_string_lossy();
        let read = table::read(&name, &bytes, memory::now())?;
        eprintln!("{list}: {} parts of {}", read.offers.len(), read.offers[0].shop);
        memory.take(read.offers);
    }
    let mut failed = false;
    if ask {
        let accounts = Accounts::open(folder.clone())?;
        if accounts.shops().is_empty() {
            return Err("there is no account at a shop yet: see ecad parts shops".into());
        }
        let mut answers = Vec::new();
        let wrong = ecad_shops::ask::ask(&needs, &accounts, &memory, &mut |shop, number, offers| {
            eprintln!("{shop}: {number}: {}", if offers.is_empty() { "does not have it" } else { "found" });
            answers.push((shop.clone(), number.to_owned(), offers));
            true
        });
        for (shop, number, offers) in answers {
            memory.learn(&shop, &number, offers, memory::now());
        }
        failed = !wrong.is_empty();
        wrong.iter().for_each(|w| eprintln!("warning: {w}"));
    }
    if ask || !lists.is_empty() {
        memory.save()?;
    }
    let plan = plan(&needs, count, &memory, &Drawer::open(folder)?, &way, &Picks::new());
    for (need, line) in needs.iter().zip(&plan.lines) {
        let guess = if need.is_guess { " (number taken from the value)" } else { "" };
        let value = if need.title() == need.value { String::new() } else { format!("  {}", need.value) };
        println!("{} x {}{value}  {}{guess}", line.count, need.title(), some(&need.references));
        if line.at_home > 0 {
            println!("    at home: {}", line.at_home);
        }
        match line.best() {
            _ if line.missing() == 0 => {}
            Some((offer, buy)) => {
                let mut says = format!(
                    "    {} at {} ({}), {} each, {}",
                    buy.count,
                    offer.shop,
                    if offer.order.is_empty() { &offer.number } else { &offer.order },
                    money(buy.each, &offer.currency),
                    money(buy.sum, &offer.currency)
                );
                match (line.is_there, offer.stock) {
                    (Some(false), Some(n)) => says += &format!(", only {n} there"),
                    (_, Some(n)) => says += &format!(", {n} there"),
                    _ => says += ", stock not known",
                }
                let more = [
                    offer.state.says().map(str::to_owned),
                    buy.is_rough.then(|| "price was for another number of pieces".to_owned()),
                    memory::age(offer, memory::now()),
                ];
                more.into_iter().flatten().for_each(|m| says += &format!(", {m}"));
                println!("{says}");
            }
            None if need.number.is_none() && need.orders.is_empty() => match need.suggestion() {
                Some((order, like)) => {
                    let like = like.map_or(String::new(), |l| format!(" ({l})"));
                    println!("    has no order number; {} {}{like} fits, take it with --fill", order.maker, order.number);
                }
                None => println!("    has no order number"),
            },
            None => println!("    no price is known"),
        }
    }
    let total = plan.total();
    println!();
    for ((shop, currency), sum) in &plan.sums {
        println!("{shop}: {}", money(*sum, currency));
    }
    if plan.sums.len() > 1 {
        let all: Vec<String> = total.iter().map(|(c, s)| money(*s, c)).collect();
        println!("in all: {}", all.join(" and "));
    }
    let none = plan.without_price();
    if none > 0 {
        println!("without a price: {none} of {} kinds of parts", needs.len());
    }
    if plan.sums.keys().any(|(s, _)| *s == Shop::Tme) {
        println!("{}", tme::CREDIT);
    }
    if let Some(out) = out {
        let shop = if let Way::Only(shop) = &way { Some(shop) } else { None };
        let (text, left_out) = order::list(&needs, &plan, shop);
        std::fs::write(out, text)?;
        println!("{out}: upload it at a shop, and give its answer back with --prices");
        if !left_out.is_empty() {
            eprintln!("not in the list, as they have no order number: {}", left_out.join(" "));
        }
    }
    Ok(if none > 0 || failed { ExitCode::FAILURE } else { ExitCode::SUCCESS })
}

/// Writes the order numbers of plain resistors and capacitors into the schematic.
fn give_numbers(file: &str, variant: Option<&str>, old: Vec<Need>) -> Result<Vec<Need>, Box<dyn Error>> {
    if is_board(file) {
        return Err("order numbers go into the schematic: name that instead of the board".into());
    }
    let known: Vec<_> = old.iter().filter_map(|n| Some((&n.references, n.suggestion()?.0))).collect();
    if known.is_empty() {
        eprintln!("no plain resistor or capacitor is without an order number");
        return Ok(old);
    }
    let mut design = crate::variants::design(file, variant)?;
    let before = crate::around::texts(&design);
    for (references, order) in &known {
        for place in need::places(&design, references) {
            design.edit(place.page, "Give an order number", |e| {
                e.set_field(place.symbol, &place.number, &order.number)?;
                e.set_field(place.symbol, &place.maker, order.maker)
            })?;
        }
    }
    crate::around::save(&design, &before)?;
    eprintln!("{} kinds of parts have an order number now", known.len());
    needs(file, variant)
}

/// The parts at home.
pub fn have(words: &[&str]) -> Outcome {
    let mut drawer = Drawer::open(ecad_shops::folder())?;
    match words {
        [] => {
            drawer.all().for_each(|(part, n)| println!("{n}\t{part}"));
            if drawer.all().next().is_none() {
                println!("nothing yet; say what you have with: ecad parts have PART NUMBER_OF_PIECES");
            }
        }
        ["used", file, rest @ ..] => {
            let count = match rest {
                [] => 1,
                ["--boards", n] => boards(n)?,
                _ => return Err("say: ecad parts have used SCHEMATIC --boards 5".into()),
            };
            let missing = drawer.take(&needs(file, None)?, count);
            drawer.save()?;
            missing.iter().for_each(|(part, n)| eprintln!("{n} more than were there: {part}"));
            println!("taken out for {count} {}", if count == 1 { "board" } else { "boards" });
        }
        [part, count] => {
            let count = count.parse().map_err(|_| format!("how many is {count}?"))?;
            drawer.set(part, count);
            drawer.save()?;
            println!("{count}\t{part}");
        }
        _ => return Err("say: ecad parts have PART 50, or: ecad parts have used SCHEMATIC".into()),
    }
    Ok(ExitCode::SUCCESS)
}

/// A line that a person types or a program gives. A key in a command would stay in the history of the shell.
fn typed(what: &str) -> Result<String, Box<dyn Error>> {
    eprint!("{what}: ");
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    match line.trim() {
        "" => Err(format!("{what} is missing").into()),
        line => Ok(line.to_owned()),
    }
}

/// The accounts at shops.
pub fn shops(words: &[&str]) -> Outcome {
    let mut all = Accounts::open(ecad_shops::folder())?;
    let new = match words {
        [] => {
            println!("Farnell, Newark and element14: {}", match &all.farnell {
                Some(a) => format!("asks {}", a.store),
                None => format!("free key at {}, then: ecad parts shops farnell COUNTRY", accounts::sign_up(&Shop::Farnell).unwrap_or_default()),
            });
            println!("TME: {}", match &all.tme {
                Some(a) => format!("asks for {}", a.country),
                None => format!("free token at {}, then: ecad parts shops tme COUNTRY", accounts::sign_up(&Shop::Tme).unwrap_or_default()),
            });
            println!("DigiKey, Mouser, LCSC and others: ecad parts buy DESIGN --list ORDER.csv writes a list to upload there.");
            println!("    Save what the shop makes of it, and read it with: ecad parts buy DESIGN --prices FILE");
            return Ok(ExitCode::SUCCESS);
        }
        ["remove", name] => {
            let shop = Shop::named(name).filter(|s| all.shops().contains(s));
            let shop = shop.ok_or(format!("there is no account at {name}"))?;
            all.remove(&shop);
            all.save()?;
            println!("the account at {shop} is forgotten");
            return Ok(ExitCode::SUCCESS);
        }
        [name, country @ ..] if [Some(Shop::Farnell), Some(Shop::Tme)].contains(&Shop::named(name)) && !country.is_empty() => {
            let country = country.join(" ");
            let Some(store) = accounts::store(&country) else {
                let all: Vec<&str> = accounts::STORES.iter().map(|s| s.1).collect();
                return Err(format!("there is no store for {country}, but for {}", all.join(", ")).into());
            };
            if Shop::named(name) == Some(Shop::Tme) {
                all.tme = Some(Tme::new(typed("Token")?, typed("Secret")?, store.0));
                Shop::Tme
            } else {
                all.farnell = Some(Farnell { key: typed("Key")?, store: store.0.to_owned() });
                Shop::Farnell
            }
        }
        _ => return Err("say: ecad parts shops farnell India, or: ecad parts shops tme India".into()),
    };
    ecad_shops::ask::try_out(&all, &new)?;
    all.save()?;
    println!("{new} answers. Now: ecad parts buy DESIGN --ask");
    Ok(ExitCode::SUCCESS)
}
