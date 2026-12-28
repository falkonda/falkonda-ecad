use ecad_board::Board;
use ecad_finish::{ALL_NETS, FACTORIES, Limit, Size, Sizes, Verdict, keep, too_large};
use ecad_roles::Roles;
use std::path::Path;
use std::process::ExitCode;

/// `ecad rules BOARD [NAME=VALUE...] [--remove CLASS]`: sizes, net classes and limits of a board. They are kept in
/// the project beside it, where KiCad has them, too.
pub fn run(path: &str, words: &[&str]) -> crate::Outcome {
    let mut board = Board::open(Path::new(path))?;
    let layers = board.layers.iter().filter(|l| l.layer.is_copper()).count();
    let mut sizes = Sizes::of(&board)?;
    let before = sizes.clone();
    let mut words = words.iter();
    while let Some(word) = words.next() {
        if *word == "--remove" {
            let name = words.next().ok_or("which net class? Its name has to follow --remove")?;
            if !sizes.classes().iter().any(|c| c.name == *name) {
                return Err(format!("there is no net class {name}").into());
            }
            sizes.remove_class(name);
            continue;
        }
        let (name, value) =
            word.split_once('=').ok_or(format!("expected something like track=0.2, not {word}"))?;
        if let Some(note) = change(&mut sizes, name, value, layers)? {
            eprintln!("{note}");
        }
    }
    if sizes != before {
        sizes.put(&mut board, "Change the rules");
        let file = board.path.clone();
        keep(&mut board, &file)?;
        eprintln!("wrote {}", file.with_extension("kicad_pro").display());
    }
    tell(&board, &sizes, layers);
    Ok(ExitCode::SUCCESS)
}

/// A number of millimetres that somebody typed. Nothing is the usual.
fn length(text: &str) -> Result<Option<f64>, String> {
    let bare = text.trim().trim_end_matches("mm").trim();
    if bare.is_empty() {
        return Ok(None);
    }
    bare.parse().map(Some).map_err(|_| format!("expected millimetres, not {text}"))
}

fn change(
    sizes: &mut Sizes,
    name: &str,
    value: &str,
    layers: usize,
) -> Result<Option<String>, String> {
    if name == "factory" {
        let all = || FACTORIES.map(|f| f.name).join(", ");
        let found = FACTORIES.iter().find(|f| f.name.eq_ignore_ascii_case(value));
        let f =
            found.ok_or_else(|| format!("known are the limits of {}, not of {value}", all()))?;
        f.apply(sizes, layers)
            .ok_or(format!("the page of {} says nothing about {layers} layers", f.name))?;
        return Ok(None);
    }
    if let Some(of) = Limit::ALL.into_iter().find(|l| l.word() == name) {
        return sizes.set_limit(of, length(value)?.unwrap_or(of.usual())).map(|()| None);
    }
    let (class, what) = name.rsplit_once('.').unwrap_or((ALL_NETS, name));
    let size = Size::ALL.into_iter().find(|s| s.word() == what);
    if size.is_none() && (what != "nets" || class == ALL_NETS) {
        let known = Size::ALL.map(Size::word).join(", ");
        let limits = Limit::ALL.map(Limit::word).join(", ");
        return Err(format!(
            "{name} is not known. There are {known}; the limits {limits}; factory; and CLASS.nets"
        ));
    }
    if class != ALL_NETS && !sizes.classes().iter().any(|c| c.name == class) {
        sizes.add_class(class)?;
    }
    match size {
        Some(size) => sizes.set(class, size, length(value)?),
        None => {
            let nets: Vec<String> =
                value.split(',').map(|n| n.trim().to_owned()).filter(|n| !n.is_empty()).collect();
            sizes.add_nets(class, &nets).map(|()| None)
        }
    }
}

fn tell(board: &Board, sizes: &Sizes, layers: usize) {
    let shows = |is_laser: bool| layers > 2 || !is_laser;
    println!("All nets, in mm:");
    for s in Size::ALL.into_iter().filter(|s| shows(s.is_laser())) {
        println!("  {:<16} {:<7} {}", s.word(), sizes.get(ALL_NETS, s), s.name());
    }
    println!("\nLimits of the check:");
    for l in Limit::ALL.into_iter().filter(|l| shows(l.is_laser())) {
        println!("  {:<16} {:<7} {}", l.word(), sizes.limit(l), l.name());
    }
    for class in sizes.classes() {
        println!(
            "\nNet class {}{}:",
            class.name,
            if class.is_made { ", made by the app" } else { "" }
        );
        for (size, value) in
            Size::ALL.into_iter().zip(class.sizes).filter_map(|(s, v)| Some((s, v?)))
        {
            println!("  {:<16} {value}", size.word());
        }
        println!("  {:<16} {}", "nets", class.nets.join(", "));
    }
    println!("\nWho can make it:");
    for f in FACTORIES {
        let verdict = match f.judge(sizes, layers) {
            Verdict::Fine => "yes".to_owned(),
            Verdict::Limits(w) => format!("yes. {w}"),
            Verdict::Dearer(w) => format!("costs more. {w}"),
            Verdict::No(w) => format!("no. {w}"),
            Verdict::Unknown => format!("its page says nothing about {layers} layers"),
        };
        println!("  {:<10} {verdict} ({}, read {})", f.name, f.page, f.read);
    }
    for words in too_large(board, &Roles::of(board), sizes) {
        println!("\nwarning: {words}");
    }
}
