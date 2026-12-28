//! The records of a STEP file as they are, to put its exact surfaces into another one.

use crate::step::file::{File, Value};
use crate::unpack::unpack;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

/// A STEP file whose records are numbered from 0 without gaps.
#[derive(Clone, Debug, Default)]
pub struct Exact {
    /// Text and the places in it where a number has to be put.
    records: Vec<Vec<Piece>>,
    /// What the file shows and nothing else in it contains: the product, and its shapes.
    pub tops: Vec<(usize, usize)>,
}

#[derive(Clone, Debug)]
enum Piece {
    Text(String),
    Record(usize),
}

impl Exact {
    /// `None` for files of another kind, and for those that don't say what they show, or that name
    /// records which are not there.
    pub fn read(bytes: &[u8]) -> Option<Exact> {
        let unpacked = unpack(bytes).ok()?;
        let text = String::from_utf8_lossy(unpacked.as_deref().unwrap_or(bytes));
        if !text.contains("ISO-10303-21") {
            return None;
        }
        let file = File::new(&text).ok()?;
        let numbers: HashMap<u64, usize> = file.all().enumerate().map(|(i, r)| (r.0, i)).collect();
        if numbers.len() != file.all().count() {
            return None;
        }
        let records = file.all().map(|(_, text)| pieces(text, &numbers)).collect::<Option<_>>()?;

        let inside: HashSet<u64> = file
            .find(|n| n == "NEXT_ASSEMBLY_USAGE_OCCURRENCE")
            .iter()
            .filter_map(|(_, e)| e.values().get(4)?.id())
            .collect();
        let shown = file.find(|n| n == "SHAPE_DEFINITION_REPRESENTATION");
        let mut tops: Vec<(usize, usize)> = Vec::new();
        for (_, e) in shown {
            let ids = e.values().first().and_then(Value::id).zip(e.values().get(1).and_then(Value::id));
            let Some((property, shapes)) = ids else { continue };
            let Some(property) = file.entity(property) else { continue };
            let Some(product) = property.values().get(2).and_then(Value::id) else { continue };
            let is_product = file.entity(product).is_some_and(|e| {
                e.names().any(|n| n.starts_with("PRODUCT_DEFINITION") && !n.ends_with("SHAPE"))
            });
            let top = (*numbers.get(&product)?, *numbers.get(&shapes)?);
            // A second one for the same product shows it in another way.
            if is_product && !inside.contains(&product) && !tops.iter().any(|t| t.0 == top.0) {
                tops.push(top);
            }
        }
        (!tops.is_empty()).then_some(Exact { records, tops })
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// Writes all records, the first with the number `first`.
    pub fn write(&self, first: usize, out: &mut String) {
        for (i, pieces) in self.records.iter().enumerate() {
            let _ = write!(out, "#{}=", first + i);
            for p in pieces {
                match p {
                    Piece::Text(t) => out.push_str(t),
                    Piece::Record(i) => {
                        let _ = write!(out, "#{}", first + i);
                    }
                }
            }
            out.push_str(";\n");
        }
    }
}

fn pieces(text: &str, numbers: &HashMap<u64, usize>) -> Option<Vec<Piece>> {
    let mut out = Vec::new();
    let mut now = String::with_capacity(text.len());
    let mut quoted = false;
    let mut rest = text.chars().peekable();
    while let Some(c) = rest.next() {
        match c {
            '\'' => {
                quoted = !quoted;
                now.push(c);
            }
            '#' if !quoted => {
                let mut id = 0u64;
                let mut any = false;
                while let Some(d) = rest.peek().and_then(|c| c.to_digit(10)) {
                    id = id.checked_mul(10)?.checked_add(u64::from(d))?;
                    any = true;
                    rest.next();
                }
                if !any {
                    return None;
                }
                out.push(Piece::Text(std::mem::take(&mut now)));
                out.push(Piece::Record(*numbers.get(&id)?));
            }
            '/' if !quoted && rest.peek() == Some(&'*') => {
                rest.next();
                let mut before = ' ';
                for c in rest.by_ref() {
                    if before == '*' && c == '/' {
                        break;
                    }
                    before = c;
                }
            }
            '\r' | '\n' | '\t' => {
                if !quoted && !now.ends_with(' ') {
                    now.push(' ');
                }
            }
            c if c.is_ascii() => now.push(c),
            // Only plain letters may stand in such files.
            _ => now.push('?'),
        }
    }
    out.push(Piece::Text(now));
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "ISO-10303-21;HEADER;ENDSEC;DATA;\n\
        #5=PRODUCT_DEFINITION('it''s #7','',$,$);\n#9=PRODUCT_DEFINITION_SHAPE('','',#5);\n\
        #20=SHAPE_REPRESENTATION('é',(\n#9),$);/* #3 */\n#30=SHAPE_DEFINITION_REPRESENTATION(#9,#20);\nENDSEC;";

    #[test]
    fn numbers_again() {
        let e = Exact::read(FILE.as_bytes()).unwrap();
        assert_eq!((e.len(), e.tops.as_slice()), (4, [(0, 2)].as_slice()));
        let mut out = String::new();
        e.write(100, &mut out);
        assert_eq!(
            out,
            "#100=PRODUCT_DEFINITION('it''s #7','',$,$);\n#101=PRODUCT_DEFINITION_SHAPE('','',#100);\n\
             #102=SHAPE_REPRESENTATION('?',( #101),$);\n#103=SHAPE_DEFINITION_REPRESENTATION(#101,#102);\n"
        );
    }

    #[test]
    fn refuses_what_is_not_whole() {
        assert!(Exact::read(FILE.replace("(#9,#20)", "(#9,#21)").as_bytes()).is_none());
        assert!(Exact::read(FILE.replace("ISO-10303-21", "x").as_bytes()).is_none());
        assert!(Exact::read(b"").is_none());
    }
}
