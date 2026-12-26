//! Reads the pins of a part from a table that was copied out of a datasheet or a spreadsheet.

use crate::names::{guess, side_of, with_line_over};
use std::collections::HashSet;

/// What a pin does, as electrical checks need it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    Input,
    Output,
    Both,
    TriState,
    Passive,
    PowerIn,
    PowerOut,
    OpenCollector,
    OpenEmitter,
    NoConnect,
}

impl Kind {
    pub const ALL: [Kind; 10] = [
        Kind::Input,
        Kind::Output,
        Kind::Both,
        Kind::TriState,
        Kind::Passive,
        Kind::PowerIn,
        Kind::PowerOut,
        Kind::OpenCollector,
        Kind::OpenEmitter,
        Kind::NoConnect,
    ];

    /// The word for it in files.
    pub fn in_file(self) -> &'static str {
        match self {
            Kind::Input => "input",
            Kind::Output => "output",
            Kind::Both => "bidirectional",
            Kind::TriState => "tri_state",
            Kind::Passive => "passive",
            Kind::PowerIn => "power_in",
            Kind::PowerOut => "power_out",
            Kind::OpenCollector => "open_collector",
            Kind::OpenEmitter => "open_emitter",
            Kind::NoConnect => "no_connect",
        }
    }

    pub(crate) fn of_file(word: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.in_file() == word)
    }

    /// Reads what datasheets write in the column for it: `I/O`, `PWR`, `Digital output`.
    /// `None` if it says nothing of the kind. A supply can be meant either way: `P` is an input.
    pub fn read(text: &str) -> Option<Kind> {
        let text = text.trim().to_lowercase();
        if text.is_empty() || text.len() > 40 {
            return None;
        }
        if let Some(kind) = Kind::of_file(&text) {
            return Some(kind);
        }
        let whole: String = text.chars().filter(|c| !" .-_".contains(*c)).collect();
        if ["nc", "n/c", "dnc", "noconnect", "noconnection", "notconnected"].contains(&&*whole) {
            return Some(Kind::NoConnect);
        }
        let spaced = text.replace("i/o", " io ").replace("in/out", " io ").replace("o/i", " io ");
        let mut spaced = spaced.replace("input/output", " io ").replace("open-", "open ");
        for three in ["3-state", "3 state", "three-state", "three state", "tri-state", "3state"] {
            spaced = spaced.replace(three, "tristate");
        }
        let words: Vec<&str> =
            spaced.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
        let known = |w: &&str| {
            WORDS.iter().any(|(all, _)| all.contains(w)) || FILLERS.contains(w) || w.len() == 1
        };
        // A sentence that only starts with such a word is a description.
        if words.is_empty() || !words.iter().all(known) {
            return None;
        }
        let has = |word| words.iter().any(|w| meaning(w) == Some(word));
        let open = has(Word::Open) || has(Word::OpenDrain);
        Some(match () {
            () if has(Word::Both) || (has(Word::In) && has(Word::Out) && !has(Word::Power)) => {
                Kind::Both
            }
            () if open && has(Word::In) => Kind::Both,
            () if open => Kind::OpenCollector,
            () if has(Word::Ground) => Kind::PowerIn,
            () if has(Word::Power) && has(Word::Out) && !has(Word::In) => Kind::PowerOut,
            () if has(Word::Power) => Kind::PowerIn,
            () if has(Word::Tri) => Kind::TriState,
            () if has(Word::Out) => Kind::Output,
            () if has(Word::In) => Kind::Input,
            () if has(Word::Passive) => Kind::Passive,
            () => return None,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Word {
    In,
    Out,
    Both,
    Power,
    Ground,
    Open,
    OpenDrain,
    Tri,
    Passive,
}

const WORDS: &[(&[&str], Word)] = &[
    (&["i", "in", "input", "di", "ai", "inputs"], Word::In),
    (&["o", "out", "output", "do", "ao", "outputs"], Word::Out),
    (&["io", "dio", "aio", "b", "bi", "bidir", "bidirectional"], Word::Both),
    (&["p", "pwr", "power", "supply", "s", "pi", "ps"], Word::Power),
    (&["g", "gnd", "ground", "vss"], Word::Ground),
    (&["open"], Word::Open),
    (&["od", "oc", "opendrain"], Word::OpenDrain),
    (&["tri", "tristate", "hiz", "z"], Word::Tri),
    (&["passive", "pas", "analog", "a"], Word::Passive),
];
const FILLERS: &[&str] = &[
    "drain",
    "collector",
    "digital",
    "d",
    "state",
    "3",
    "pin",
    "ft",
    "tt",
    "ttl",
    "cmos",
    "pu",
    "pd",
    "pull",
    "up",
    "down",
    "with",
    "and",
    "or",
    "logic",
    "st",
    "schmitt",
    "3state",
    "hv",
    "lv",
    "voltage",
    "signal",
    "clock",
    "reset",
    "rst",
    "reference",
    "ref",
    "analogue",
    "tta",
];

fn meaning(word: &str) -> Option<Word> {
    WORDS.iter().find(|(all, _)| all.contains(&word)).map(|(_, w)| *w)
}

/// Where a pin stands at the symbol.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

/// A pin of a symbol that is to be made.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Pin {
    pub number: String,
    /// As KiCad writes it: `~{RESET}` has a line over it.
    pub name: String,
    pub kind: Kind,
    /// Whether `kind` was read. Otherwise it follows from the name, or is only `Passive`.
    pub is_kind_given: bool,
    /// `None` puts it where there is room.
    pub side: Option<Side>,
    /// Other names of the same pin, for its other uses.
    pub alternates: Vec<String>,
    pub description: String,
}

impl Pin {
    /// A pin with the usual kind and side for its name.
    pub fn new(number: &str, name: &str) -> Pin {
        Pin::with_kind(number, name, None)
    }

    pub fn with_kind(number: &str, name: &str, kind: Option<Kind>) -> Pin {
        let (name, alternates) = split_uses(name.trim());
        let guessed = guess(&name);
        let side = guessed.and_then(|(k, side)| {
            side.filter(|_| kind.is_none_or(|given| given == k || k == Kind::PowerIn))
        });
        let is_supply = |k| matches!(k, Kind::PowerIn | Kind::PowerOut);
        let usual = guessed.map(|(k, _)| k);
        let used = match (kind, usual) {
            // `P` in a datasheet stands for what a regulator gives, too.
            (Some(Kind::PowerIn), Some(Kind::PowerOut)) => Kind::PowerOut,
            // `I` at a supply says only which way the current goes.
            (Some(Kind::Input), Some(Kind::PowerIn)) => Kind::PowerIn,
            (Some(Kind::Output), Some(Kind::PowerOut)) => Kind::PowerOut,
            (Some(kind), _) => kind,
            (None, usual) => usual.unwrap_or(Kind::Passive),
        };
        let side = side.or_else(|| side_of(&name, used));
        // What has more uses than one is not only an input.
        let side = side.filter(|_| alternates.is_empty() || is_supply(used));
        Pin {
            number: number.trim().to_owned(),
            name: with_line_over(&name),
            kind: used,
            is_kind_given: kind.is_some(),
            side,
            alternates,
            description: String::new(),
        }
    }
}

/// `PA9/USART1_TX/TIM1_CH2` is a port with two other uses. `R/W` and `SDA/SDI` are whole names.
fn split_uses(name: &str) -> (String, Vec<String>) {
    let whole = || (name.to_owned(), Vec::new());
    let end = name.find(['/', '(', ',']).unwrap_or(name.len());
    let (first, rest) = (name[..end].trim(), &name[end..]);
    let letters = first.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.' || c == '_');
    let is_port = letters.len() < first.len()
        && (matches!(letters.as_bytes(), [b'P'] | [b'P', b'A'..=b'Z'])
            || ["GPIO", "IO", "GP", "GPIO_", "DIO"].contains(&letters));
    if rest.is_empty() || !is_port {
        return whole();
    }
    let uses = rest.split(['/', '(', ')', ',', ';']).map(str::trim).filter(|u| !u.is_empty());
    let mut seen = HashSet::from([first]);
    (first.to_owned(), uses.filter(|u| seen.insert(u)).map(with_line_over).collect())
}

/// What could be read from a table.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct PinTable {
    pub pins: Vec<Pin>,
    /// The headings of the columns with pin numbers. There are several where one table is for
    /// several packages.
    pub packages: Vec<String>,
    /// Lines that hold no pin, with their number from 1. They may be headings, but whoever pasted
    /// the table should see them.
    pub left_out: Vec<(usize, String)>,
}

impl PinTable {
    /// Reads a table with one pin in each line, in any order of columns, separated by tabs, `|`,
    /// `;`, commas or spaces. `package` says which of the columns with numbers to take, from 0.
    pub fn read(text: &str, package: usize) -> PinTable {
        let lines: Vec<(usize, &str)> = text
            .lines()
            .enumerate()
            .map(|(i, l)| (i + 1, l.trim_end_matches('\r')))
            .filter(|(_, l)| {
                // Lines of tables in Markdown.
                l.chars().any(|c| c.is_alphanumeric())
            })
            .collect();
        if let Some(split) = separator(&lines) {
            let rows: Vec<Vec<String>> = lines.iter().map(|(_, l)| split(l)).collect();
            return PinTable::of_cells(&lines, &rows, &Columns::find(&rows), package);
        }
        // Only blanks set the columns apart, and there are more ways than one to do it.
        let mut best: Option<(f64, PinTable)> = None;
        for (rows, columns) in by_blanks(&lines) {
            let table = PinTable::of_cells(&lines, &rows, &columns, package);
            let worth = table.worth();
            if best.as_ref().is_none_or(|(most, _)| worth > most + 1e-6) {
                best = Some((worth, table));
            }
        }
        best.map(|(_, table)| table).unwrap_or_default()
    }

    /// How well a reading fits: many pins with names of their own, and few lines left over.
    fn worth(&self) -> f64 {
        let mut seen = HashSet::new();
        let new = self.pins.iter().filter(|p| seen.insert(&p.number));
        let pins: f64 = new
            .map(|p| {
                let is_plain = p.number.bytes().all(|b| b.is_ascii_digit());
                let is_long = p.name.contains(' ');
                1.0 + if is_plain { 0.5 } else { 0.0 } - if is_long { 0.7 } else { 0.0 }
            })
            .sum();
        let given = self.pins.iter().filter(|p| p.is_kind_given).count() as f64;
        let names = self.pins.iter().map(|p| &p.name).collect::<HashSet<_>>().len() as f64;
        pins + 0.2 * given + 0.1 * names - 0.5 * self.left_out.len() as f64
    }

    fn of_cells(
        lines: &[(usize, &str)],
        rows: &[Vec<String>],
        columns: &Columns,
        package: usize,
    ) -> PinTable {
        let mut table = PinTable { packages: columns.packages.clone(), ..PinTable::default() };
        let cell = |row: &[String], c: Option<usize>| -> String {
            c.and_then(|c| row.get(c)).map_or(String::new(), |t| t.trim().to_owned())
        };
        let Some(&numbers) = columns.numbers.get(package).or(columns.numbers.first()) else {
            table.left_out = lines.iter().map(|(i, l)| (*i, (*l).to_owned())).collect();
            return table;
        };
        // How many pins the last row gave.
        let mut last = 0;
        for (i, row) in rows.iter().enumerate() {
            if columns.has_header && i == 0 {
                continue;
            }
            let (number, name) = (cell(row, Some(numbers)), cell(row, columns.name));
            let more = cell(row, columns.description);
            if number.is_empty() && name.is_empty() && !more.is_empty() && last > 0 {
                let from = table.pins.len() - last;
                for pin in &mut table.pins[from..] {
                    pin.description = format!("{} {more}", pin.description).trim().to_owned();
                }
                continue;
            }
            let others =
                || columns.numbers.iter().any(|&c| read_numbers(&cell(row, Some(c))).is_some());
            match read_numbers(&number) {
                Some(numbers) if !name.is_empty() => {
                    let kind = Kind::read(&cell(row, columns.kind));
                    last = numbers.len();
                    table.pins.extend(numbers.into_iter().map(|number| Pin {
                        description: more.clone(),
                        ..Pin::with_kind(&number, &name, kind)
                    }));
                }
                // This package has no such pin.
                None if is_blank(&number) && !name.is_empty() && others() => last = 0,
                _ => {
                    table.left_out.push((lines[i].0, lines[i].1.trim().to_owned()));
                    last = 0;
                }
            }
        }
        table
    }
}

fn is_blank(cell: &str) -> bool {
    cell.chars().all(|c| "-–—−. ".contains(c)) || cell.eq_ignore_ascii_case("n/a")
}

/// `7`, `A12`, `EP`.
fn is_number(t: &str) -> bool {
    let digits = t.trim_start_matches(|c: char| c.is_ascii_uppercase());
    let letters = t.len() - digits.len();
    let is_ball = letters <= 2
        && (1..=4).contains(&digits.len())
        && digits.bytes().all(|b| b.is_ascii_digit());
    is_ball || ["EP", "PAD", "EPAD", "TAB", "MP", "SH"].contains(&t)
}

/// `1`, `3, 4`, `5-8`, `A1 and B2`.
fn read_numbers(cell: &str) -> Option<Vec<String>> {
    let cell = cell.replace(['–', '—', '−'], "-").replace(" - ", "-").replace(" to ", "-");
    let cell = cell.replace(" and ", ",").replace('&', ",");
    let mut out = Vec::new();
    for t in cell.split([',', ' ', ';', '/']).filter(|t| !t.is_empty()) {
        match t.split_once('-') {
            None if is_number(t) => out.push(t.to_owned()),
            Some((a, b)) if is_number(a) && is_number(b) => {
                let split = |t: &str| {
                    let digits = t.trim_start_matches(|c: char| c.is_ascii_uppercase());
                    Some((t[..t.len() - digits.len()].to_owned(), digits.parse::<u32>().ok()?))
                };
                let ((letters, from), (other, to)) = (split(a)?, split(b)?);
                if (letters != other && !other.is_empty()) || to < from || to - from > 2000 {
                    return None;
                }
                out.extend((from..=to).map(|n| format!("{letters}{n}")));
            }
            _ => return None,
        }
    }
    (!out.is_empty()).then_some(out)
}

type Split = fn(&str) -> Vec<String>;

fn separator(lines: &[(usize, &str)]) -> Option<Split> {
    let share = |has: &dyn Fn(&str) -> bool| {
        lines.iter().filter(|(_, l)| has(l)).count() * 10 >= lines.len() * 7
    };
    if share(&|l| l.trim_matches('\n').contains('\t')) {
        return Some(|l| l.split('\t').map(own).collect());
    }
    if share(&|l| l.contains('|')) {
        return Some(|l| {
            let l = l.trim();
            l.strip_prefix('|').unwrap_or(l).split('|').map(own).collect()
        });
    }
    if share(&|l| l.contains(';')) {
        return Some(|l| quoted(l, ';'));
    }
    // Commas also stand in lists of numbers and in sentences.
    let commas: Vec<usize> = lines.iter().map(|(_, l)| quoted(l, ',').len()).collect();
    let usual = commas.iter().copied().min().unwrap_or(0);
    let first_is_whole = share(&|l| {
        let cells = quoted(l, ',');
        !cells[0].trim().contains(' ') && cells.get(1).is_some_and(|c| !c.is_empty())
    });
    if usual > 1 && first_is_whole {
        return Some(|l| quoted(l, ','));
    }
    None
}

type Reading = (Vec<Vec<String>>, Columns);

/// The ways to read a table whose columns only have blanks between them.
fn by_blanks(lines: &[(usize, &str)]) -> Vec<Reading> {
    let mut all = Vec::new();
    let wide = lines.iter().filter(|(_, l)| l.trim().contains("  ")).count();
    if wide * 10 >= lines.len() * 7 {
        let split = |l: &str| l.trim().split("  ").map(own).filter(|c| !c.is_empty()).collect();
        all.push(lines.iter().map(|(_, l)| split(l)).collect());
    }
    if wide > 0 {
        all.push(by_gaps(lines));
    }
    let mut all: Vec<Reading> = all
        .into_iter()
        .map(|rows: Vec<Vec<String>>| {
            let columns = Columns::find(&rows);
            (rows, columns)
        })
        .collect();
    let heading = lines.first().and_then(|(_, l)| Heading::read(l));
    let orders = heading.as_ref().and_then(|h| h.order).map_or(Order::ALL.to_vec(), |o| vec![o]);
    all.extend(orders.into_iter().map(|order| by_words(lines, heading.as_ref(), order)));
    all
}

/// Cells of a table that was set with one width for all letters: a column of blanks that goes
/// through all lines separates them.
fn by_gaps(lines: &[(usize, &str)]) -> Vec<Vec<String>> {
    let all: Vec<Vec<char>> = lines.iter().map(|(_, l)| l.trim_end().chars().collect()).collect();
    let width = all.iter().map(Vec::len).max().unwrap_or(0);
    let is_ink = |l: &[char], x: usize| l.get(x).is_some_and(|c| !c.is_whitespace());
    // A title or a note may run through.
    let few = all.len() / 30;
    let is_gap = |x: usize| all.iter().filter(|l| is_ink(l, x)).count() <= few;
    let mut columns: Vec<(usize, usize)> = Vec::new();
    for x in (0..width).filter(|&x| !is_gap(x)) {
        match columns.last_mut() {
            Some((_, end)) if *end == x => *end += 1,
            _ => columns.push((x, x + 1)),
        }
    }
    // What has nothing in the heading, or nothing below it, belongs to the column before it.
    let has = |l: &[char], (a, b): (usize, usize)| (a..b).any(|x| is_ink(l, x));
    let heading = lines.first().is_some_and(|(_, l)| Heading::read(l).is_some());
    if heading {
        let mut joined: Vec<(usize, usize)> = Vec::new();
        for c in columns {
            let is_whole = has(&all[0], c) && all[1..].iter().any(|l| has(l, c));
            match joined.last_mut() {
                Some(last) if !is_whole => last.1 = c.1,
                _ => joined.push(c),
            }
        }
        columns = joined;
    }
    let cells = |(l, (_, line)): (&Vec<char>, &(usize, &str))| {
        let is_between = |x: usize| !columns.iter().any(|(a, b)| (*a..*b).contains(&x));
        if (0..l.len()).any(|x| is_ink(l, x) && is_between(x)) {
            return vec![format!("? {line}")];
        }
        let cell = |(a, b): &(usize, usize)| l.iter().take(*b).skip(*a).collect::<String>();
        columns.iter().map(cell).map(|t| own(&t)).collect()
    };
    all.iter().zip(lines).map(cells).collect()
}

/// In which order the words of a line stand. What describes the pin always comes last.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Order {
    NumberNameKind,
    NameNumberKind,
    NumberKindName,
    NameKindNumber,
}

impl Order {
    const ALL: [Order; 4] = [
        Order::NumberNameKind,
        Order::NameNumberKind,
        Order::NumberKindName,
        Order::NameKindNumber,
    ];

    fn numbers_first(self) -> bool {
        matches!(self, Order::NumberNameKind | Order::NumberKindName)
    }
}

/// A line such as `Pin Name Type`.
struct Heading {
    order: Option<Order>,
    /// Words that name no column: the packages.
    others: Vec<String>,
}

impl Heading {
    fn read(line: &str) -> Option<Heading> {
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Of {
            Number,
            Name,
            Kind,
            Rest,
        }
        let (mut found, mut others) = (Vec::new(), Vec::new());
        for word in line.split_whitespace() {
            let word = word.trim_matches(|c: char| "().,:".contains(c));
            found.push(match &*word.to_lowercase() {
                "pin" | "pins" | "no" | "nr" | "number" | "numbers" | "#" | "ball" | "terminal" => {
                    Of::Number
                }
                "name" | "names" | "symbol" | "signal" | "mnemonic" | "label" => Of::Name,
                "type" | "i/o" | "direction" | "dir" | "kind" | "electrical" => Of::Kind,
                "description" | "function" | "functions" | "comment" | "comments" | "note"
                | "notes" => Of::Rest,
                "" => continue,
                _ => {
                    others.push(word.to_owned());
                    continue;
                }
            });
        }
        // `Pin Name` is one heading if the numbers have another one, as in `Pin Name Pin No.`.
        found.dedup();
        let mut i = 0;
        while i + 1 < found.len() {
            if found.iter().filter(|f| **f == found[i]).count() > 1 {
                found.remove(i);
            } else {
                i += 1;
            }
        }
        if found.len() < 2 || others.len() > found.len() + 1 {
            return None;
        }
        let at = |of| found.iter().position(|f| *f == of);
        // Without a name of its own, the function is the name.
        let name = at(Of::Name).or(at(Of::Rest));
        let order = match (at(Of::Number), name, at(Of::Kind)) {
            (Some(n), Some(name), Some(kind)) if n < kind && kind < name => {
                Some(Order::NumberKindName)
            }
            (Some(n), Some(name), Some(kind)) if name < kind && kind < n => {
                Some(Order::NameKindNumber)
            }
            (Some(n), Some(name), _) if n < name => Some(Order::NumberNameKind),
            (Some(_), Some(_), _) => Some(Order::NameNumberKind),
            _ => None,
        };
        Some(Heading { order, others })
    }
}

fn own(t: &str) -> String {
    t.trim().trim_matches('"').trim().to_owned()
}

fn quoted(line: &str, by: char) -> Vec<String> {
    let mut cells = vec![String::new()];
    let mut inside = false;
    for c in line.chars() {
        if c == '"' {
            inside = !inside;
        } else if c == by && !inside {
            cells.push(String::new());
        } else {
            cells.last_mut().expect("there is one").push(c);
        }
    }
    cells
}

/// Rows of a table whose columns are only separated by one space, as they come out of a PDF:
/// the numbers, the name, the kind and the rest.
fn by_words(lines: &[(usize, &str)], heading: Option<&Heading>, order: Order) -> Reading {
    let read = |(i, (_, l)): (usize, &(usize, &str))| match heading {
        Some(_) if i == 0 => None,
        _ => Row::read(l, order),
    };
    let rows: Vec<Option<Row>> = lines.iter().enumerate().map(read).collect();
    // Where most rows have two numbers, the table is for two packages.
    let mut counts = [0; 9];
    rows.iter().flatten().for_each(|r| counts[r.numbers.len().min(8)] += 1);
    let columns = (1..9).max_by_key(|&n| (counts[n], 9 - n)).unwrap_or(1);
    let cells = |(row, (_, line)): (Option<Row>, &(usize, &str))| match row {
        Some(r) if r.numbers.len() == columns => {
            let mut cells = r.numbers;
            cells.extend([r.name, r.kind, r.rest]);
            cells
        }
        // The numbers of a list, separated by spaces.
        Some(mut r) if columns == 1 => {
            r.numbers.retain(|n| !is_blank(n));
            vec![r.numbers.join(","), r.name, r.kind, r.rest]
        }
        _ => {
            let mut cells = vec![String::new(); columns + 2];
            // Neither a number nor a name, but not lost either.
            cells[0] = format!("? {line}");
            cells
        }
    };
    let others = heading.map(|h| h.others.clone()).filter(|o| o.len() == columns);
    let found = Columns {
        has_header: heading.is_some(),
        numbers: (0..columns).collect(),
        packages: others.unwrap_or(vec![String::new(); columns]),
        name: Some(columns),
        kind: Some(columns + 1),
        description: Some(columns + 2),
    };
    (rows.into_iter().zip(lines).map(cells).collect(), found)
}

struct Row {
    numbers: Vec<String>,
    name: String,
    kind: String,
    rest: String,
}

impl Row {
    fn read(line: &str, order: Order) -> Option<Row> {
        let numbers_first = order.numbers_first();
        // Lists of numbers become one word.
        let all: Vec<&str> = line.split_whitespace().collect();
        let mut joined: Vec<String> = Vec::new();
        for (i, word) in all.iter().enumerate() {
            let is_dash = |w: &str| ["-", "–", "to"].contains(&w);
            let is_range = |i: usize| {
                let ends = i.checked_sub(1).and_then(|b| Some([*all.get(b)?, *all.get(i + 1)?]));
                is_dash(all[i]) && ends.is_some_and(|e| e.iter().all(|w| is_number(w)))
            };
            let is_list = |last: &str| {
                let is_open = last.ends_with(',') || word.starts_with(',');
                is_open && read_numbers(last).is_some() && read_numbers(word).is_some()
            };
            match joined.last_mut() {
                Some(last) if is_list(last) => last.push_str(word),
                Some(last) if is_range(i) => last.push('-'),
                Some(last) if i > 1 && is_range(i - 1) => last.push_str(word),
                _ => joined.push((*word).to_owned()),
            }
        }
        let words: Vec<&str> = joined.iter().map(String::as_str).collect();
        let is_cell = |w: &&&str| read_numbers(w).is_some() || is_blank(w);
        // `Digital input`, but only `I` of `I Input voltage`.
        let kind_of = |rest: &[&str]| {
            let is_short = |w: &&str| w.len() < 4 || w.contains('/');
            let most = if rest.first().is_some_and(is_short) { 1 } else { 2 };
            let is_kind = |n: &usize| Kind::read(&rest[..*n].join(" ")).is_some();
            (1..=rest.len().min(most)).rev().find(is_kind).unwrap_or(0)
        };
        // Before the name or the number, the next word may be those already: `Output OUT`.
        let kind_before = |rest: &[&str]| {
            let long = ["input", "output", "supply", "ground", "power", "drain", "input/output"];
            let is_two = rest.len() > 2
                && Kind::read(&rest[..2].join(" ")).is_some()
                && (Kind::read(rest[0]).is_none() || long.contains(&&*rest[1].to_lowercase()))
                && read_numbers(rest[1]).is_none();
            let is_one = rest.len() > 1 && Kind::read(rest[0]).is_some();
            if is_two { 2 } else { usize::from(is_one) }
        };
        // How many words the kind has that stands before the numbers.
        let before = if order == Order::NameKindNumber { kind_before(words.get(1..)?) } else { 0 };
        let start = if numbers_first { 0 } else { 1 + before };
        let count = words.get(start..)?.iter().take_while(is_cell).count();
        // A name can look like a number too: `10 A0`. Something has to be the name.
        let count = if numbers_first && start + count == words.len() { count - 1 } else { count };
        let is_there = |w: &&str| read_numbers(w).is_some();
        if count == 0 || !words[start..start + count].iter().any(is_there) {
            return None;
        }
        // With `1 A0 Input` the second is no second number.
        let is_plain = |w: &str| w.bytes().all(|b| !b.is_ascii_alphabetic());
        let mut count = count;
        if numbers_first && is_plain(words[0]) {
            count = words[..count].iter().take_while(|w| is_plain(w)).count();
        } else if numbers_first && count > 1 {
            count -= usize::from(words.get(count).is_none_or(|w| Kind::read(w).is_some()));
        }
        let numbers = words[start..start + count].iter().map(|w| (*w).to_owned()).collect();
        // The kind between the number and the name, or a dash there.
        let between = match order {
            Order::NumberKindName => kind_before(words.get(count..)?),
            _ => 0,
        };
        let name_at = if numbers_first { count + between } else { 0 };
        let name = (*words.get(name_at)?).to_owned();
        if Kind::read(&name) == Some(Kind::Both) || name.chars().all(|c| !c.is_alphanumeric()) {
            return None;
        }
        let rest = &words[if numbers_first { name_at + 1 } else { start + count }..];
        let (kind, rest) = match () {
            () if between > 0 => (&words[count..name_at], rest),
            () if before > 0 => (&words[1..start], rest),
            () => rest.split_at(kind_of(rest)),
        };
        // A dash where others have a kind.
        let rest = if rest.first().is_some_and(|w| is_blank(w)) { &rest[1..] } else { rest };
        Some(Row { numbers, name, kind: kind.join(" "), rest: rest.join(" ") })
    }
}

#[derive(Default)]
struct Columns {
    has_header: bool,
    numbers: Vec<usize>,
    packages: Vec<String>,
    name: Option<usize>,
    kind: Option<usize>,
    description: Option<usize>,
}

impl Columns {
    fn find(rows: &[Vec<String>]) -> Columns {
        let width = rows.iter().map(Vec::len).max().unwrap_or(0);
        let Some(first) = rows.first() else { return Columns::default() };
        let has_header = rows.len() > 1
            && !first.iter().any(|c| read_numbers(c).is_some())
            && first.iter().any(|c| {
                let c = c.to_lowercase();
                ["pin", "name", "no.", "number", "type", "description", "function", "symbol", "#"]
                    .iter()
                    .any(|w| c.contains(w))
            });
        let body = &rows[usize::from(has_header)..];
        let head = |c: usize| {
            let text = if has_header { first.get(c).map_or("", |t| t.trim()) } else { "" };
            text.to_lowercase()
        };
        let cells = |c: usize| body.iter().filter_map(move |r| r.get(c)).map(|t| t.trim());
        let filled = |c: usize| cells(c).filter(|t| !is_blank(t)).count();
        let share = |c: usize, is: &dyn Fn(&str) -> bool| {
            let n = cells(c).filter(|t| !is_blank(t) && is(t)).count();
            n as f64 / filled(c).max(1) as f64
        };
        let length =
            |c: usize| cells(c).map(str::len).sum::<usize>() as f64 / filled(c).max(1) as f64;
        let is_named = |c: usize| {
            let h = head(c);
            ["name", "symbol", "signal", "mnemonic", "label"].iter().any(|w| h.contains(w))
        };
        let mut numbers: Vec<usize> = (0..width)
            .filter(|&c| {
                let mut all = HashSet::new();
                let is_new = cells(c).filter(|t| !is_blank(t) && all.insert(*t)).count();
                filled(c) > 0
                    && !is_named(c)
                    && share(c, &|t| read_numbers(t).is_some()) >= 0.7
                    && is_new * 10 >= filled(c) * 8
            })
            .collect();
        // Names such as `PA0` and `D7` look like the numbers of balls.
        let is_plain = |c: usize| share(c, &|t| t.bytes().all(|b| !b.is_ascii_alphabetic())) > 0.5;
        if numbers.iter().any(|&c| is_plain(c)) {
            numbers.retain(|&c| is_plain(c));
        }
        let is_text = |c: usize| filled(c) > 0 && share(c, &|t| Kind::read(t).is_none()) > 0.5;
        let is_left = |numbers: &[usize]| {
            (0..width).any(|c| !numbers.contains(&c) && is_text(c) && length(c) < 25.0)
        };
        if numbers.len() > 1 && !is_left(&numbers) {
            let longest = numbers.iter().copied().max_by(|a, b| length(*a).total_cmp(&length(*b)));
            numbers.retain(|c| Some(*c) != longest);
        }
        let rest: Vec<usize> = (0..width).filter(|c| !numbers.contains(c)).collect();
        let kind_share = |c: usize| share(c, &|t| Kind::read(t).is_some());
        let is_kind = |c: usize| {
            let h = head(c);
            let said = ["type", "i/o", "direction", "electrical"].iter().any(|w| h.contains(w));
            filled(c) > 0 && !is_named(c) && kind_share(c) >= if said { 0.3 } else { 0.7 }
        };
        let name = rest.iter().copied().find(|&c| is_named(c)).or_else(|| {
            let words = |t: &str| t.split_whitespace().count() <= 2;
            let is_name = |c: &usize| {
                filled(*c) * 10 >= body.len() * 6 && share(*c, &words) > 0.7 && !is_kind(*c)
            };
            let first = rest.iter().copied().find(|c| is_name(c));
            // A table of numbers and names only, with names such as `IN` and `OUT`.
            first.or_else(|| rest.iter().copied().find(|&c| filled(c) > 0))
        });
        let kind = rest.iter().copied().find(|&c| Some(c) != name && is_kind(c));
        let others = rest.iter().copied().filter(|&c| Some(c) != name && Some(c) != kind);
        let description = others.max_by(|a, b| length(*a).total_cmp(&length(*b)));
        let title = |&c: &usize| {
            if has_header { first.get(c).map_or(String::new(), |t| own(t)) } else { String::new() }
        };
        let packages = numbers.iter().map(title).collect();
        Columns { has_header, numbers, packages, name, kind, description }
    }
}
