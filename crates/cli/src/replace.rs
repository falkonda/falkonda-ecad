use crate::around::{save, texts};
use ecad_board::Board;
use ecad_replace::{Hit, Kind, NAME, Trouble, Wish, board_texts, change_design, in_board, in_design, lost_rules};
use ecad_schematic::Design;
use std::path::Path;
use std::process::ExitCode;

/// `ecad replace SCHEMATIC|BOARD WHAT WITH [--in nets,values,…] [--case] [--whole] [--anyway] [--write]`
pub fn run(file: &str, words: &[&str]) -> crate::Outcome {
    let (mut plain, mut kinds) = (Vec::new(), Kind::ALL.to_vec());
    let (mut wish, mut write, mut anyway) = (Wish::default(), false, false);
    let mut words = words.iter();
    while let Some(&word) = words.next() {
        match word {
            "--case" => wish.case = true,
            "--whole" => wish.whole = true,
            "--write" => write = true,
            "--anyway" => anyway = true,
            "--in" => {
                let all = Kind::ALL.map(Kind::word).join(", ");
                let named = words.next().ok_or(format!("--in needs some of {all}"))?;
                let kind = |n: &str| Kind::ALL.into_iter().find(|k| k.word() == n).ok_or(format!("--in knows {all}, not {n}"));
                kinds = named.split(',').map(|n| kind(n.trim())).collect::<Result<_, _>>()?;
            }
            _ if word.starts_with("--") => return Err(format!("unknown option {word}").into()),
            _ => plain.push(word),
        }
    }
    let [what, with] = *plain.as_slice() else { return Err("expected what to look for, and what to put there".into()) };
    (wish.what, wish.with) = (what.to_owned(), with.to_owned());
    let is_on = |h: &&Hit| h.trouble.is_none_or(|t| anyway && t.is_allowed());
    if file.ends_with(".kicad_sch") {
        let mut design = Design::load(Path::new(file)).map_err(|e| format!("{file}: {e}"))?;
        let mut hits = in_design(&design, &wish);
        hits.retain(|h| kinds.contains(&h.kind));
        show(&hits, |s| design.sheets[s].own_name.clone());
        let chosen: Vec<&Hit> = hits.iter().filter(is_on).collect();
        if write && !chosen.is_empty() {
            let old = design.clone();
            change_design(&mut design, chosen.iter().copied())?;
            save(&design, &texts(&old))?;
            for (net, class) in lost_rules(&old, &design) {
                println!("the net class {class} still goes by the old name {net}: change it in the rules of the board");
            }
        }
        tell(chosen.len(), write);
    } else {
        let mut board = Board::open(Path::new(file)).map_err(|e| format!("{file}: {e}"))?;
        // What the parts are called comes from the schematic, if there is one.
        let is_alone = !Path::new(file).with_extension("kicad_sch").exists();
        let mut hits = in_board(&board, &wish, is_alone);
        hits.retain(|h| kinds.contains(&h.kind));
        show(&hits, |_| String::new());
        let new = board_texts(hits.iter().filter(is_on));
        if write && !new.is_empty() {
            board.edit(NAME, |e| new.iter().try_for_each(|(n, t)| e.set_text(*n, t)))?;
            crate::files::save(&board, Path::new(file))?;
        }
        tell(new.len(), write);
    }
    Ok(ExitCode::SUCCESS)
}

fn show(hits: &[Hit], sheet: impl Fn(usize) -> String) {
    for h in hits {
        let on = h.sheet.map_or(String::new(), |s| format!(" on {}", sheet(s)));
        let why = h.trouble.map_or(String::new(), |t: Trouble| format!("  (left out: {})", t.words()));
        println!("{}{on}: {} -> {}{why}", h.of, h.before, h.after);
    }
}

fn tell(count: usize, write: bool) {
    let places = if count == 1 { "1 place".to_owned() } else { format!("{count} places") };
    match (count, write) {
        (0, _) => println!("nothing to replace"),
        (_, true) => println!("replaced in {places}"),
        _ => println!("{places}. --write replaces them"),
    }
}
