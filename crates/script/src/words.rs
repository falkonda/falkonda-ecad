//! Words for texts and for tables of one's own, the same in scripts for boards and for schematics.
//!
//! PartScript itself has neither, as its 3D parts need none. Designs do: names are taken apart
//! and looked up all the time.

use crate::values::{Take, flatten, list, refuse, short, text};
use kern_script::world::{Call, Datum, Refusal, Thing};
use std::collections::HashMap;

/// To go behind the words of a host. Its kinds have `book` in them.
pub const TABLE: &str = "
book() book
book.set(key:str|num,to:any) +same
book.get(key:str|num,or:any=) any
book.has(key:str|num) bool
book.drop(key:str|num) +same
book.keys() list
book.count() num

str.split(by:str=) list
str.join(texts:list) str
str.replace(what:str,by:str) str
str.find(what:str) num
str.has(what:str) bool
str.starts(with:str) bool
str.ends(with:str) bool
str.slice(from:num,to:num=) str
str.upper() str
str.lower() str
str.strip() str
str.number() num
";
/// The kind in [`TABLE`], and what to call one in messages.
pub const KIND: (&str, &str) = ("book", "a book");

/// More text than any design has, to stop a script that doubles its texts in a loop.
const LONGEST: usize = 1 << 24;
const MANY: usize = 1 << 20;

/// What was written down under names, in the order in which the names came.
#[derive(Debug, Default)]
struct Book {
    places: HashMap<String, usize>,
    /// `None` where something was dropped.
    lines: Vec<Option<(Datum, Datum)>>,
}

impl Book {
    fn line(&self, key: &str) -> Option<&(Datum, Datum)> {
        self.lines[*self.places.get(key)?].as_ref()
    }

    fn set(&mut self, name: String, key: Datum, value: Datum) {
        if let Some(&i) = self.places.get(&name) {
            self.lines[i] = Some((key, value));
            return;
        }
        self.places.insert(name, self.lines.len());
        self.lines.push(Some((key, value)));
    }
}

/// All books of a script.
#[derive(Debug, Default)]
pub struct Books {
    all: Vec<Book>,
}

impl Books {
    /// A new one, as a thing of this kind.
    pub fn open(&mut self, kind: u8) -> Datum {
        self.all.push(Book::default());
        Datum::Thing(Thing { kind, id: self.all.len() as u64 - 1 })
    }

    pub fn call(&mut self, t: Thing, mut c: Call) -> Result<Datum, Refusal> {
        let book = &mut self.all[t.id as usize];
        let key = c.take("key").unwrap_or(Datum::None);
        let name = match &key {
            // "1" and 1 are two names.
            Datum::Num(n) => format!("#{n}"),
            Datum::Text(t) => format!("\"{t}"),
            _ => String::new(),
        };
        Ok(match c.word() {
            "set" => {
                if book.lines.len() > MANY {
                    return refuse("the book is full", "it holds a million names");
                }
                book.set(name, key, c.take("to").unwrap_or(Datum::None));
                Datum::Thing(t)
            }
            "get" => match (book.line(&name), c.take("or")) {
                (Some((_, value)), _) => value.clone(),
                (None, Some(or)) => or,
                (None, None) => {
                    let what = format!("{} is not in the book", shown(&key));
                    return refuse(what, "ask with .has(key) first, or write .get(key,0) to get 0 then");
                }
            },
            "has" => Datum::Bool(book.line(&name).is_some()),
            "drop" => {
                if let Some(i) = book.places.remove(&name) {
                    book.lines[i] = None;
                }
                Datum::Thing(t)
            }
            "keys" => list(book.lines.iter().flatten().map(|(key, _)| key.clone())),
            _ => Datum::Num(book.places.len() as f64),
        })
    }

    pub fn show(&self, t: Thing, full: bool) -> String {
        const SHOWN: usize = 40;
        let book = &self.all[t.id as usize];
        let count = book.places.len();
        let title = format!("a book with {count} name{}", if count == 1 { "" } else { "s" });
        if !full || count == 0 {
            return title;
        }
        let lines = book.lines.iter().flatten().take(SHOWN);
        let all: Vec<String> = lines.map(|(k, v)| format!("{}: {}", shown(k), shown(v))).collect();
        format!("{title}: {}{}", all.join(", "), if count > SHOWN { ", ..." } else { "" })
    }
}

fn shown(d: &Datum) -> String {
    match d {
        Datum::None => "None".to_owned(),
        Datum::Num(n) => short(*n),
        Datum::Bool(true) => "True".to_owned(),
        Datum::Bool(false) => "False".to_owned(),
        Datum::Text(t) => format!("\"{t}\""),
        Datum::List(l) if l.len() > 12 => format!("[{} things]", l.len()),
        Datum::List(l) => format!("[{}]", l.iter().map(shown).collect::<Vec<_>>().join(",")),
        Datum::Shape(_) => "a shape".to_owned(),
        Datum::Path(_) => "a path".to_owned(),
        Datum::Thing(_) => "a thing".to_owned(),
    }
}

/// What a word says about the text that it was called on.
pub fn of_text(own: &str, mut c: Call) -> Result<Datum, Refusal> {
    let what = ["what", "with"].into_iter().find_map(|n| c.text(n)).unwrap_or_default();
    let by = c.text("by");
    Ok(match c.word() {
        "split" => match by {
            Some(by) if by.is_empty() => list(own.chars().map(|c| text(c.to_string()))),
            Some(by) => list(own.split(&by).map(text)),
            None => list(own.split_whitespace().map(text)),
        },
        "join" => {
            let mut parts = Vec::new();
            flatten(c.take("texts").unwrap_or(Datum::None), &mut parts);
            let parts = parts.into_iter().map(|d| match d {
                Datum::Text(t) => Ok(t.to_string()),
                Datum::Num(n) => Ok(short(n)),
                _ => refuse("only texts and numbers can be joined", "take .name or .ref of things first"),
            });
            let parts: Vec<String> = parts.collect::<Result<_, Refusal>>()?;
            text(fitting(parts.join(own))?)
        }
        "replace" if what.is_empty() => return refuse("there is nothing to look for", "give a text to replace"),
        "replace" => text(fitting(own.replace(&what, &by.unwrap_or_default()))?),
        "find" => Datum::Num(own.find(&what).map_or(-1.0, |i| own[..i].chars().count() as f64)),
        "has" => Datum::Bool(own.contains(&what)),
        "starts" => Datum::Bool(own.starts_with(&what)),
        "ends" => Datum::Bool(own.ends_with(&what)),
        "slice" => {
            let len = own.chars().count() as f64;
            // From the end if it is less than nothing, as in lists.
            let place = |v: f64| (if v < 0.0 { v + len } else { v }).clamp(0.0, len) as usize;
            let (from, to) = (place(c.num("from").unwrap_or(0.0)), place(c.num("to").unwrap_or(len)));
            text(own.chars().take(to).skip(from).collect::<String>())
        }
        "upper" => text(own.to_uppercase()),
        "lower" => text(own.to_lowercase()),
        "strip" => text(own.trim()),
        _ => match own.trim().parse::<f64>() {
            Ok(n) if n.is_finite() => Datum::Num(n),
            _ => {
                let start: String = own.chars().take(20).collect();
                return refuse(format!("\"{start}\" is not a number"), "give digits, such as \"4.7\"");
            }
        },
    })
}

fn fitting(s: String) -> Result<String, Refusal> {
    if s.len() > LONGEST { refuse("the text gets too long", "keep it below 16 million letters") } else { Ok(s) }
}

/// The words of a host with these behind them.
pub fn behind(own: &'static str) -> &'static str {
    Box::leak(format!("{own}{TABLE}").into_boxed_str())
}
