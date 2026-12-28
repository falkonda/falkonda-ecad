//! Finds the tables of pins among all tables, and reads them.

use crate::table::{Cell, Table, text_of};

/// A pin as the data sheet tells it.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct RawPin {
    pub number: String,
    /// `~{RESET}` has a line over it.
    pub name: String,
    /// What else the same pin can be.
    pub others: Vec<String>,
    /// As it is written: `I/O`, `Power`.
    pub kind: String,
    pub about: String,
}

/// The pins of one package.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct PinList {
    /// What stands over the numbers, such as the name of the package.
    pub heading: String,
    pub pins: Vec<RawPin>,
    /// Counted from 1.
    pub pages: Vec<usize>,
}

impl PinList {
    /// Whether the numbers are those of balls in a grid, from A1 on.
    pub fn is_grid(&self) -> bool {
        let is_ball = |p: &RawPin| p.number.starts_with(|c: char| c.is_ascii_uppercase());
        let count = self.pins.iter().filter(|p| p.number != "EP" && is_ball(p)).count();
        count == self.pins.len()
            && count >= 9
            && self.pins.iter().any(|p| ["A1", "A2", "B1"].contains(&p.number.as_str()))
    }

    /// Whether there is each number from 1 on, without a hole.
    pub fn is_whole(&self) -> bool {
        let mut numbers: Vec<u32> =
            self.pins.iter().filter_map(|p| p.number.parse().ok()).collect();
        numbers.sort_unstable();
        numbers.dedup();
        numbers.len() > 1 && numbers.iter().zip(1..).all(|(a, b)| *a == b)
    }
}

/// Words for the metal area below a part.
const METAL: [&str; 9] =
    ["EP", "PAD", "EPAD", "TAB", "DAP", "THERMAL PAD", "EXPOSED PAD", "PADDLE", "E-PAD"];

/// Whether it is a word for the metal area below a part.
pub(crate) fn is_metal(name: &str) -> bool {
    METAL.contains(&name.trim().to_uppercase().as_str())
}

fn is_number(t: &str) -> bool {
    let digits = t.trim_start_matches(|c: char| c.is_ascii_uppercase());
    let row = &t[..t.len() - digits.len()];
    // Rows of balls go on with AA and BA. `TS3` and `AN3` are uses of a pin.
    let is_row = row.len() < 2 || (row.len() == 2 && row.starts_with(['A', 'B']) && row != "AN");
    is_row
        && (1..=4).contains(&digits.len())
        && digits.bytes().all(|b| b.is_ascii_digit())
        && !digits.starts_with('0')
}

/// `A` and `7` of `A7`.
fn parts(t: &str) -> Option<(&str, u32)> {
    let at = t.find(|c: char| c.is_ascii_digit())?;
    Some((&t[..at], t[at..].parse().ok()?))
}

/// `M3(3)` and `17(4 )` without the number of the note below the table.
fn without_note(text: &str) -> &str {
    let bare = |rest: &str| {
        let n = rest.trim();
        (1..3).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit())
    };
    match text.trim().strip_suffix(')').and_then(|t| t.rsplit_once('(')) {
        Some((stem, note)) if bare(note) && !stem.contains('(') => stem.trim(),
        _ => text.trim(),
    }
}

/// The numbers in a cell such as `1, 4-6`. `None` if anything else is in it.
fn numbers(text: &str) -> Option<Vec<String>> {
    let text = without_note(text);
    let text = text.trim().trim_end_matches('.');
    // `EPAD33` beside 32 pins.
    let stem = text.trim_end_matches(|c: char| c.is_ascii_digit()).to_uppercase();
    if METAL.contains(&text.to_uppercase().as_str()) || ["EP", "EPAD"].contains(&&*stem) {
        return Some(vec!["EP".to_owned()]);
    }
    let spaced = text.replace(" to ", "-").replace("~", "-").replace(" and ", ",");
    let spaced = spaced.replace(" - ", "-").replace("- ", "-").replace(" -", "-");
    let mut out = Vec::new();
    for word in spaced.split([',', ';', '&', ' ', '/']).filter(|w| !w.is_empty()) {
        if METAL.contains(&word.to_uppercase().as_str()) {
            out.push("EP".to_owned());
        } else if is_number(word) {
            out.push(word.to_owned());
        } else {
            let (a, b) = word.split_once('-')?;
            if !is_number(a) || !is_number(b) {
                return None;
            }
            let ((row, from), (same, to)) = (parts(a)?, parts(b)?);
            if row != same || from.abs_diff(to) > 300 {
                return None;
            }
            out.extend(steps(from, to).map(|n| format!("{row}{n}")));
        }
    }
    (!out.is_empty()).then_some(out)
}

fn steps(from: u32, to: u32) -> Box<dyn Iterator<Item = u32>> {
    if from <= to { Box::new(from..=to) } else { Box::new((to..=from).rev()) }
}

fn is_blank(text: &str) -> bool {
    let text = without_note(text);
    text.chars().all(|c| "-. *".contains(c))
        || ["N/A", "NA", "NONE"].contains(&text.to_uppercase().as_str())
}

/// As many names as there are pins: `D0-D7`, `D[7:0]`, `A, B, C`.
fn names(text: &str, count: usize) -> Option<Vec<String>> {
    if count < 2 {
        return None;
    }
    let list: Vec<String> =
        text.split([',', ';']).map(str::trim).filter(|n| !n.is_empty()).map(String::from).collect();
    if list.len() == count {
        return Some(list);
    }
    // "D13 (MSB) Through D0 (LSB)"
    let mut plain = text.to_owned();
    for word in [
        " through ",
        " Through ",
        " THROUGH ",
        " thru ",
        " Thru ",
        " THRU ",
        " to ",
        "...",
        "\u{2026}",
        "~",
        "\u{2013}",
    ] {
        plain = plain.replace(word, "-");
    }
    for note in ["(MSB)", "(LSB)", "(msb)", "(lsb)", " "] {
        plain = plain.replace(note, "");
    }
    // `D[7:0]`
    if let Some((stem, rest)) = plain.split_once(['[', '<', '('])
        && let Some((inner, end)) = rest.split_once([']', '>', ')'])
        && let Some((a, b)) = inner.split_once([':', '-'])
        && let (Ok(a), Ok(b)) = (a.parse::<u32>(), b.parse::<u32>())
        && a.abs_diff(b) as usize + 1 == count
    {
        return Some(steps(a, b).map(|n| format!("{stem}{n}{end}")).collect());
    }
    // `D0-D7`
    let (a, b) = plain.split_once('-')?;
    // `S1B-S8B` counts in the middle.
    let split = |t: &str| -> Option<(String, u32, String)> {
        let to = t.rfind(|c: char| c.is_ascii_digit())? + 1;
        let stem = t[..to].trim_end_matches(|c: char| c.is_ascii_digit());
        Some((stem.to_owned(), t[stem.len()..to].parse().ok()?, t[to..].to_owned()))
    };
    let ((stem, from, end), (same, to, last)) = (split(a)?, split(b)?);
    let is_same = (stem == same || same.is_empty()) && end == last;
    // `P00 to P07` keeps its zeros.
    let digits = a.len() - stem.len() - end.len();
    let wide = if a.len() == b.len() && digits > from.to_string().len() { digits } else { 0 };
    (is_same && from.abs_diff(to) as usize + 1 == count)
        .then(|| steps(from, to).map(|n| format!("{stem}{n:0wide$}{end}")).collect())
}

/// What a column of a table of pins is for.
struct Columns {
    /// With what stands over them.
    numbers: Vec<(usize, String)>,
    /// The first that is filled in counts.
    names: Vec<usize>,
    /// Columns with other uses of a pin, one for each kind of use.
    uses: Vec<usize>,
    kind: Option<usize>,
    about: Option<usize>,
    /// Rows of the heading.
    head: usize,
}

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric() && !"/#".contains(c))
        .filter(|w| !w.is_empty())
        .map(str::to_uppercase)
        .collect()
}

fn has(text: &str, all: &[&str]) -> bool {
    words(text).iter().any(|w| all.contains(&w.as_str()))
}

const PIN: [&str; 14] = [
    "PIN",
    "PINS",
    "BALL",
    "BALLS",
    "TERMINAL",
    "TERMINALS",
    "LEAD",
    "LEADS",
    "PAD",
    "PADS",
    "PIN#",
    "PINNO",
    "BUMP",
    "BUMPS",
];
const PORT: [&str; 2] = ["PORT", "PORTS"];
const NAME: [&str; 7] = ["NAME", "NAMES", "SYMBOL", "SIGNAL", "MNEMONIC", "SYMBOLS", "SIGNALS"];
const KIND: [&str; 5] = ["TYPE", "I/O", "DIRECTION", "DIR", "I/O/P"];
const ABOUT: [&str; 7] =
    ["DESCRIPTION", "DESCRIPTIONS", "FUNCTION", "FUNCTIONS", "DEFINITION", "COMMENT", "COMMENTS"];

fn columns(t: &Table) -> Option<Columns> {
    let wide = t.columns.len() - 1;
    let text = |r: usize, c: usize| text_of(&t.rows[r][c]);
    let is_number_cell = |r: usize, c: usize| numbers(&text(r, c)).is_some();
    let head = (0..t.rows.len()).find(|&r| {
        let number = (0..wide).any(|c| is_number_cell(r, c) && !text(r, c).is_empty());
        let name = (0..wide).any(|c| {
            let t = text(r, c);
            // `PK1` below `I/O Port` is a port, not a ball.
            let is_port = || (0..r).any(|a| has(&text(a, c), &PORT));
            t.chars().any(char::is_alphabetic) && (numbers(&t).is_none() || is_port())
        });
        number && name
    })?;
    if head > 6 {
        return None;
    }
    let mut heads: Vec<String> = Vec::new();
    for c in 0..wide {
        let mut all: Vec<String> = Vec::new();
        for r in 0..head {
            let t = text(r, c);
            if !t.is_empty() && all.last() != Some(&t) {
                all.push(t);
            }
        }
        heads.push(all.join(" "));
    }
    let body = head..t.rows.len();
    // Most of what is filled in has to be numbers of pins.
    let share = |c: usize| {
        let filled: Vec<usize> = body
            .clone()
            .filter(|&r| {
                let t = text(r, c);
                !t.is_empty() && !is_blank(&t)
            })
            .collect();
        let good = filled.iter().filter(|&&r| is_number_cell(r, c)).count();
        (good, filled.len())
    };
    let is_package = |h: &String| {
        let is_grid = ["BGA", "LGA", "CSP"].iter().any(|g| h.contains(g));
        is_grid || has(h, &PIN) || crate::outline::family(h).is_some()
    };
    let has_port = heads.iter().any(|h| has(h, &PORT));
    // `Name | No. | Type | Function`
    let is_plain = |c: usize| {
        ["NO", "NO.", "#"].contains(&heads[c].trim().to_uppercase().as_str())
            && heads.iter().any(|h| has(h, &NAME))
            && share(c).0 > 4
    };
    if head > 0 && !heads.iter().any(is_package) && !(0..wide).any(is_plain) {
        return None;
    }
    let numeric: Vec<usize> = (0..wide)
        // `A1` can be a ball, or a line of a bus.
        .filter(|&c| {
            let (good, all) = share(c);
            let is_ball = |r: usize| text(r, c).starts_with(|c: char| c.is_ascii_alphabetic());
            if has_port && !is_package(&heads[c]) && body.clone().any(is_ball) {
                return false;
            }
            // The part in the smallest package may have no pin on this page.
            let is_one = crate::outline::family(&heads[c]).is_some() && heads[c].len() < 40;
            (good >= body.len().min(2) || is_one)
                && good * 10 >= all * 8
                // `Pin/ball name` can stand above the numbers of all packages.
                && (is_one || ![&NAME[..], &ABOUT, &PORT].iter().any(|w| has(&heads[c], w)))
        })
        .collect();
    let others = |c: &usize| !numeric.contains(c);
    let find = |all: &[&str]| (0..wide).filter(others).find(|&c| has(&heads[c], all));
    let filler = |w: &String| {
        PIN.contains(&w.as_str())
            || ["NO", "NUMBER", "#", "NUMBERS", "NOS", "LOCATION"].contains(&w.as_str())
    };
    let label = |c: usize| {
        let is_one = crate::outline::family(&heads[c]).is_some();
        // `Pin/ball name`
        let is_name =
            |w: &String| is_one && (NAME.contains(&w.as_str()) || w.as_str() == "PIN/BALL");
        let all = words(&heads[c]).into_iter().filter(|w| !filler(w) && !is_name(w));
        all.collect::<Vec<String>>().join(" ")
    };
    // Controllers: power in one column, ports in the next, then what each port can do.
    let is_port = |c: &usize| {
        let filled = body.clone().map(|r| text(r, *c)).filter(|t| !t.is_empty());
        heads[*c].to_uppercase() == "I/O PIN" && filled.count() > 0
    };
    let port = find(&PORT).or_else(|| (0..wide).filter(others).find(is_port));
    let port = port.filter(|_| find(&NAME).is_none());
    if let Some(port) = port.filter(|_| !numeric.is_empty() && wide > numeric.len() + 2) {
        // From which supply a port is fed is no use of it.
        let is_use = |c: &usize| *c != port && !has(&heads[*c], &["SUPPLY"]);
        let rest = (0..wide).filter(others).filter(is_use);
        let numbers = numeric.iter().map(|&c| (c, label(c))).collect();
        let uses: Vec<usize> = rest.collect();
        let names = std::iter::once(port).chain(uses.iter().copied()).collect();
        return Some(Columns { numbers, names, uses, kind: None, about: None, head });
    }
    let kind = find(&KIND);
    // `Pin name (function after reset)` is the name.
    let is_name = |c: &usize| has(&heads[*c], &NAME);
    let is_use = |c: &usize| {
        has(&heads[*c], &["ALTERNATE", "ADDITIONAL", "REMAP"])
            && has(&heads[*c], &["FUNCTION", "FUNCTIONS"])
    };
    let about = (0..wide)
        .filter(others)
        .find(|c| has(&heads[*c], &ABOUT) && (!is_name(c) || wide < 5) && !is_use(c));
    let uses: Vec<usize> = (0..wide).filter(others).filter(is_use).collect();
    let name = find(&NAME).or_else(|| {
        (0..wide).filter(others).filter(|c| Some(*c) != kind && Some(*c) != about).find(|&c| {
            let all: Vec<usize> = body.clone().map(|r| text(r, c).len()).collect();
            let filled = all.iter().filter(|l| **l > 0).count();
            let long: usize = all.iter().sum();
            filled * 2 > all.len() && long < 16 * filled
        })
    })?;
    if numeric.is_empty() || Some(name) == about {
        return None;
    }
    let numbers = numeric.iter().map(|&c| (c, label(c))).collect();
    Some(Columns { numbers, names: vec![name], uses, kind, about, head })
}

/// Pairs of numbers and names in one row of a table.
fn pairs(number: &Cell, name: &Cell) -> Vec<(String, String)> {
    let whole = text_of(name);
    // Each line of one cell belongs to the line beside it.
    let beside = number.len() > 1
        && number.len() == name.len()
        && number.iter().zip(name).all(|(a, b)| (a.base - b.base).abs() < 2.5);
    if beside {
        let all = number.iter().zip(name).filter_map(|(a, b)| {
            let all = numbers(&a.text)?;
            let named = names(&b.text, all.len());
            let name = |i: usize| named.as_ref().map_or(b.text.clone(), |n| n[i].clone());
            Some(all.iter().enumerate().map(|(i, n)| (n.clone(), name(i))).collect::<Vec<_>>())
        });
        return all.flatten().collect();
    }
    let Some(all) = numbers(&text_of(number)) else { return Vec::new() };
    let named = names(&whole, all.len());
    let name = |i: usize| named.as_ref().map_or(whole.clone(), |n| n[i].clone());
    all.iter().enumerate().map(|(i, n)| (n.clone(), name(i))).collect()
}

/// Whether a table begins with the first pin, and so with another package.
fn starts_again(t: &Table, c: &Columns, lists: &[PinList]) -> bool {
    // Processors list their pins by name, and `A1` can be anywhere.
    c.numbers.iter().zip(lists).any(|((column, _), list)| {
        let first = t.rows[c.head..].iter().find_map(|r| numbers(&text_of(&r[*column])));
        first.is_some_and(|n| {
            ["1", "A1"].contains(&n[0].as_str()) && list.pins.iter().any(|p| p.number == n[0])
        })
    })
}

/// `PIN(1) SAMD2xE` without the number of a note, which may stand over any of the columns.
fn unnoted(heading: &String) -> String {
    let is_note = |w: &&str| w.len() == 1 && w.bytes().all(|b| b.is_ascii_digit());
    let words: Vec<&str> = heading.split(' ').filter(|w| !is_note(w)).collect();
    if words.is_empty() { heading.clone() } else { words.join(" ") }
}

/// `P47*1` without the mark of a note.
fn unmarked(name: &str) -> &str {
    match name.rsplit_once('*') {
        Some((n, mark)) if !n.is_empty() && mark.bytes().all(|b| b.is_ascii_digit()) => {
            n.trim_end()
        }
        _ => name,
    }
}

/// `MTIOC9D/MTIOC9D#/ GTIOC3A` as single names.
fn single_uses(text: &str) -> Vec<String> {
    let all = text.split(['/', ' ', ',']).map(str::trim).filter(|u| !u.is_empty() && !is_blank(u));
    all.map(|u| unmarked(u).to_owned()).collect()
}

/// `Pin, Name, Pin, Name`: a table that goes on beside itself, as one that goes on below.
fn unfolded(t: Table) -> Table {
    let wide = t.columns.len() - 1;
    let text = |r: usize, c: usize| text_of(&t.rows[r][c]).to_uppercase();
    let is_again = |r: usize, k: usize| {
        let has_words = (0..k).filter(|c| text(r, *c).chars().any(char::is_alphabetic)).count();
        has_words == k && (k..wide).all(|c| text(r, c) == text(r, c % k)) && text(r, 0) != text(r, 1)
    };
    let found = (0..t.rows.len().min(4)).find_map(|r| {
        let k = (2..=wide / 2).find(|k| wide.is_multiple_of(*k) && is_again(r, *k))?;
        Some((r, k))
    });
    let Some((head, k)) = found else { return t };
    let mut rows: Vec<Vec<Cell>> = t.rows[..=head].iter().map(|r| r[..k].to_vec()).collect();
    for part in 0..wide / k {
        let more = t.rows[head + 1..].iter().map(|r| r[part * k..(part + 1) * k].to_vec());
        rows.extend(more.filter(|r| r.iter().any(|c| !text_of(c).is_empty())));
    }
    Table { rows, columns: t.columns[..=k].to_vec(), ..t }
}

/// What stands in headings such as `1.1.7 AVCC` below `Pin Descriptions`, with the first line below.
fn headed(pages: &[crate::Page]) -> Vec<Told> {
    let mut out = Vec::new();
    // The number of the chapter, once it began.
    let mut chapter: Option<String> = None;
    for (i, page) in pages.iter().enumerate() {
        // The number of a heading stands far before it.
        let mut lines: Vec<(f64, String)> = Vec::new();
        for (y, t) in crate::outline::lines(page) {
            match lines.last_mut() {
                Some((before, text)) if (*before - y).abs() < 2.0 => *text = format!("{text} {t}"),
                _ => lines.push((y, t)),
            }
        }
        for (k, (_, line)) in lines.iter().enumerate() {
            let Some((number, rest)) = line.split_once(' ') else { continue };
            let is_number = number.contains('.')
                && number.starts_with(|c: char| c.is_ascii_digit())
                && number.bytes().all(|b| b.is_ascii_digit() || b == b'.');
            // The table of contents has dots to the number of the page.
            if !is_number || rest.contains("...") {
                continue;
            }
            if rest.trim().to_lowercase().starts_with("pin description") {
                chapter = Some(format!("{}.", number.trim_end_matches('.')));
                continue;
            }
            if !chapter.as_ref().is_some_and(|c| number.starts_with(c.as_str())) {
                chapter = None;
                continue;
            }
            let name = rest.split('(').next().unwrap_or(rest).trim();
            let is_name = |n: &str| {
                let is_letter = |b: u8| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_';
                n.len() > 1 && n.bytes().all(is_letter)
            };
            let mut names: Vec<String> = name.split('/').map(str::to_owned).collect();
            // `ADC7:6`
            if let Some((a, b)) = name.split_once(':')
                && let Ok(b) = b.parse::<u32>()
            {
                let stem = a.trim_end_matches(|c: char| c.is_ascii_digit());
                if let Ok(a) = a[stem.len()..].parse::<u32>()
                    && a.abs_diff(b) < 40
                {
                    names = steps(a, b).map(|n| format!("{stem}{n}")).collect();
                }
            }
            if names.iter().all(|n| is_name(n)) {
                let about = lines.get(k + 1).map_or(String::new(), |l| l.1.clone());
                out.push(Told { names, kind: String::new(), about, page: i + 1 });
            }
        }
    }
    out
}

/// The lists of pins in these tables, which have to be in the order of the pages.
pub fn lists(tables: &[Table]) -> Vec<PinList> {
    let mut out: Vec<PinList> = Vec::new();
    // The last table, and which lists came from it.
    let mut last: Option<(&Table, usize)> = None;
    for t in tables {
        let Some(c) = columns(t) else { continue };
        let many = c.numbers.len();
        let goes_on = last.is_some_and(|(before, count)| {
            let headings = out[out.len() - count.min(out.len())..].iter().map(|l| &l.heading);
            count == many
                && (c.head == 0 || headings.map(unnoted).eq(c.numbers.iter().map(|n| unnoted(&n.1))))
                // Below the same heading, another package starts from 1 again.
                && (c.head == 0 || !starts_again(t, &c, &out[out.len() - count..]))
                && t.page <= before.page + 1
                // The same heading is enough, else the columns have to be where they were.
                && (c.head > 0
                    || (before.columns.len() == t.columns.len()
                        && before.columns.iter().zip(&t.columns).all(|(a, b)| (a - b).abs() < 12.0)))
                && !overlaps(before, t)
        });
        if c.head == 0 && !goes_on {
            continue;
        }
        if !goes_on {
            out.extend(
                c.numbers
                    .iter()
                    .map(|(_, heading)| PinList { heading: heading.clone(), ..PinList::default() }),
            );
        }
        let from = out.len() - many;
        for row in &t.rows[c.head..] {
            let filled = |i: &&usize| !is_blank(&text_of(&row[**i]));
            let main = *c.names.iter().find(filled).unwrap_or(&c.names[0]);
            let uses: Vec<String> = c
                .uses
                .iter()
                .filter(|u| **u != main)
                .flat_map(|u| single_uses(&text_of(&row[*u])))
                .collect();
            for (list, (column, _)) in out[from..].iter_mut().zip(&c.numbers) {
                let more = |c: Option<usize>| c.map_or(String::new(), |c| text_of(&row[c]));
                for (number, name) in pairs(&row[*column], &row[main]) {
                    let name = unmarked(&name).to_owned();
                    if name.is_empty() {
                        continue;
                    }
                    let (kind, about) = (more(c.kind), more(c.about));
                    match list.pins.iter_mut().find(|p| p.number == number) {
                        Some(p) if p.name == name || p.others.contains(&name) => {
                            if !p.about.contains(&about) {
                                p.about = format!("{} {about}", p.about).trim().to_owned();
                            }
                        }
                        Some(p) => p.others.push(name),
                        None => {
                            let others = uses.clone();
                            list.pins.push(RawPin { number, name, others, kind, about });
                        }
                    }
                }
            }
        }
        for list in &mut out[from..] {
            if !list.pages.contains(&t.page) {
                list.pages.push(t.page);
            }
        }
        last = Some((t, many));
    }
    out.retain(|l| l.pins.len() > 1);
    for list in &mut out {
        // `VDDIO(1)` has a note, but `OUT(1)` and `OUT(2)` are two pins.
        let stems: Vec<String> =
            list.pins.iter().map(|p| without_note(&p.name).to_owned()).collect();
        let is_alone = |i: usize| {
            stems.iter().enumerate().all(|(j, s)| {
                j == i || *s != stems[i] || list.pins[j].name == list.pins[i].name
            })
        };
        let bare: Vec<bool> = (0..stems.len()).map(|i| !stems[i].is_empty() && is_alone(i)).collect();
        for ((pin, stem), is_bare) in list.pins.iter_mut().zip(stems).zip(bare) {
            if is_bare {
                pin.name = stem;
            }
            // `IO47 c`: a small letter for a note.
            if let Some((name, note)) = pin.name.rsplit_once(' ')
                && note.len() == 1
                && note.bytes().all(|b| b.is_ascii_lowercase())
                && !name.contains(' ')
                && !name.contains(|c: char| c.is_ascii_lowercase())
            {
                pin.name = name.to_owned();
            }
        }
    }
    out
}

fn overlaps(a: &Table, b: &Table) -> bool {
    a.page == b.page && a.area.y0 < b.area.y1 && b.area.y0 < a.area.y1
}

/// The lists of pins on all pages. Tables with lines around their cells tell more, so others are
/// only taken where there are none.
pub fn read(pages: &[crate::Page]) -> (Vec<PinList>, Vec<Told>) {
    let mut tables: Vec<Table> = Vec::new();
    // With names of pins, but perhaps no numbers.
    let mut others: Vec<Table> = Vec::new();
    for (i, page) in pages.iter().enumerate() {
        let mut ruled = crate::table::ruled(page, i + 1);
        ruled.extend(crate::table::barred(page, i + 1));
        let ruled: Vec<Table> = ruled.into_iter().map(unfolded).collect();
        let (good, ruled_others): (Vec<Table>, Vec<Table>) =
            ruled.into_iter().partition(|t| columns(t).is_some());
        let loose = crate::table::loose(page, i + 1).into_iter().map(unfolded);
        let mut all: Vec<Table> =
            loose.filter(|l| !good.iter().any(|g| overlaps(g, l))).collect();
        all.extend(good);
        all.sort_by(|a, b| a.area.y0.total_cmp(&b.area.y0));
        tables.extend(all);
        for t in ruled_others {
            others.push(t);
        }
    }
    others.extend(tables.iter().cloned());
    others.sort_by(|a, b| {
        (a.page, a.area.y0).partial_cmp(&(b.page, b.area.y0)).unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut told = told(&others);
    told.extend(headed(pages));
    let mut all = lists(&tables);
    all.extend(crate::linear::lists(pages));
    (all, told)
}

/// What is said about a pin by its name alone, without a number.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Told {
    pub names: Vec<String>,
    pub kind: String,
    pub about: String,
    pub page: usize,
}

/// `VDD, VSS`, `D0-D7` and `D[7:0]` as single names.
pub(crate) fn all_names(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in text.split([',', ';']).map(str::trim).filter(|p| !p.is_empty()) {
        // `CS# (~{CS})` says it twice.
        let twice = part.split_once(' ').filter(|(a, b)| {
            let bare = |t: &str| t.chars().filter(|c| c.is_alphanumeric()).collect::<String>();
            b.contains('(') && bare(a) == bare(b)
        });
        let part = twice.map_or(part, |t| t.0);
        // `DQ0 to DQn`, as the parts of a family have more or fewer.
        let open = part.split_once(" to ").and_then(|(a, b)| {
            let stem = b.trim().strip_suffix('n')?;
            let is_same = a.trim().trim_end_matches(|c: char| c.is_ascii_digit()) == stem;
            (is_same && !stem.is_empty()).then(|| format!("{stem}x"))
        });
        if let Some(all) = open {
            out.push(all);
            continue;
        }
        // A range tells itself how many it has.
        let range = (2..=128).find_map(|n| names(part, n).filter(|_| !part.contains(',')));
        match range {
            Some(all) => out.extend(all),
            None => out.push(part.to_owned()),
        }
    }
    out
}

/// Tables that have the names of pins and what they are for, but no numbers.
pub fn told(tables: &[Table]) -> Vec<Told> {
    let mut out: Vec<Told> = Vec::new();
    // The columns of the last table: it may go on without a heading.
    let mut last: Option<(&Table, [Option<usize>; 3])> = None;
    for t in tables {
        let wide = t.columns.len() - 1;
        let text = |r: usize, c: usize| text_of(&t.rows[r][c]);
        let find = |r: usize, all: &[&str]| {
            (0..wide).find(|&c| text(r, c).len() < 24 && has(&text(r, c), all))
        };
        let head = (0..t.rows.len().min(3)).find_map(|r| {
            let about = find(r, &ABOUT)?;
            let name = find(r, &NAME).or_else(|| find(r, &PIN)).filter(|n| *n != about)?;
            Some((r + 1, [Some(name), find(r, &KIND), Some(about)]))
        });
        let (from, columns) = match (head, last) {
            (Some(h), _) => h,
            (None, Some((before, columns)))
                if t.page <= before.page + 1 && t.columns.len() == before.columns.len() =>
            {
                (0, columns)
            }
            _ => {
                last = None;
                continue;
            }
        };
        last = Some((t, columns));
        for r in from..t.rows.len() {
            let get = |i: usize| columns[i].map_or(String::new(), |c| text(r, c));
            let name = get(0);
            if name.is_empty() || name.len() > 60 || numbers(&name).is_some_and(|n| n != ["EP"]) {
                continue;
            }
            let names = all_names(&name);
            out.push(Told { names, kind: get(1), about: get(2), page: t.page });
        }
    }
    out
}

/// The page `Pin Identification` of controllers: `ANI0 to ANI14, ANI16 to ANI26: Analog input`, in
/// two columns, with names that go on in the next line after a comma.
pub fn identified(pages: &[crate::Page]) -> Vec<Told> {
    let mut out = Vec::new();
    for (i, page) in pages.iter().enumerate() {
        let phrases = crate::pinout::phrases(page, &[]);
        let phrases: Vec<&crate::Word> = phrases.iter().filter(|p| p.turns == 0).collect();
        let is_title = |p: &&crate::Word| {
            let t = p.text.to_uppercase();
            t.ends_with("PIN IDENTIFICATION") && t.len() < 28
        };
        let Some(title) = phrases.iter().find(|p| is_title(p)) else { continue };
        let below: Vec<&crate::Word> =
            phrases.iter().filter(|p| p.base > title.base + 4.0).copied().collect();
        let mut found = Vec::new();
        for p in &below {
            let Some((names, rest)) = p.text.split_once(':') else { continue };
            let is_name = |t: &str| {
                t.split([',', ' ']).filter(|w| !w.is_empty() && *w != "to").all(|w| {
                    w.starts_with(|c: char| c.is_ascii_uppercase() || c == '~')
                        && w.len() < 12
                        && !w[1..]
                            .contains(|c: char| c.is_ascii_lowercase() && c != 'x' && c != 'd')
                })
            };
            let mut text = names.trim().to_owned();
            let mut top = *p;
            // What stands above belongs to it as long as it ends with a comma.
            while let Some(above) = below.iter().find(|a| {
                (a.from - top.from).abs() < 3.0
                    && (0.5 * top.size..2.2 * top.size).contains(&(top.base - a.base))
                    && a.text.ends_with(',')
            }) {
                text = format!("{} {text}", above.text);
                top = above;
            }
            if text.is_empty() || !is_name(&text) {
                continue;
            }
            let about = if rest.trim().is_empty() {
                let right = below.iter().filter(|a| {
                    (a.base - p.base).abs() < 2.0 && a.from > p.to && a.from - p.to < 160.0
                });
                right.min_by(|a, b| a.from.total_cmp(&b.from)).map_or("", |a| a.text.as_str())
            } else {
                rest.trim()
            };
            let kind = if about.starts_with("Port ") { "I/O" } else { "" };
            let names = all_names(&text);
            found.push(Told { names, kind: kind.to_owned(), about: about.to_owned(), page: i + 1 });
        }
        if found.len() > 4 {
            out.extend(found);
        }
    }
    out
}
