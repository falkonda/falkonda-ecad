//! Lists that a person took from a shop: a cart, a parts list with prices, or their own table. Every
//! shop names its columns in its own way, so they are known by their words, not by their places.

use crate::offer::{Offer, Shop, State, Step};
use calamine::{Data, Reader};
use std::io::Cursor;
use std::path::Path;

/// What was read from a file.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Table {
    pub offers: Vec<Offer>,
    /// Lines with something in them that name no part.
    pub left_out: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Column {
    Number,
    Order,
    Maker,
    About,
    Stock,
    Price,
    /// A price from so many pieces on.
    PriceFrom(u64),
    Asked,
    Least,
    Multiple,
    State,
    Currency,
}

fn column(head: &str) -> Option<Column> {
    let name = crate::plain(head);
    let is = |all: &[&str]| all.contains(&&*name);
    let has = |all: &[&str]| all.iter().any(|w| name.contains(w));
    let shop = Shop::named(head).is_some();
    Some(match () {
        () if name.is_empty() => return None,
        // What the line costs in all follows from the rest.
        () if has(&["EXTENDED", "EXT", "SUBTOTAL", "TOTAL", "ORDERPRICE", "AMOUNT", "TARIFF"]) && !has(&["NEXT"]) => {
            return None;
        }
        () if has(&["PRICE", "COST"]) || is(&["EACH"]) => {
            let digits: String = head.chars().filter(char::is_ascii_digit).collect();
            digits.parse().ok().filter(|n| *n > 0).map_or(Column::Price, Column::PriceFrom)
        }
        () if is(&["CURRENCY"]) => Column::Currency,
        () if has(&["LIFECYCLE", "PRODUCTSTATUS", "PARTSTATUS"]) => Column::State,
        () if has(&["CUSTOMER", "URL", "LINK", "DATASHEET", "BACKORDER", "IMAGE"]) => return None,
        () if has(&["MOQ", "MINIMUM", "MINORDER", "MINMULT", "MINQ"]) => Column::Least,
        () if has(&["MULT"]) => Column::Multiple,
        () if has(&["STOCK", "AVAILAB", "ONHAND"]) || is(&["HAVE", "INV", "INVENTORY"]) => Column::Stock,
        () if has(&["QTY", "QUANTITY", "PIECES"]) || is(&["COUNT", "PCS"]) => Column::Asked,
        () if has(&["MPN", "MFRPN", "MFGPN", "MANUFACTURERPART", "MANUFACTUREPART", "MANUFACTURERSPART"])
            || is(&["MFR", "MFRPART", "MFRPARTNUMBER", "MFGPARTNUMBER", "MANUFACTURERNO", "MFRNO", "NUMBER"])
                && !(is(&["MFR"]) && !head.contains('#')) =>
        {
            Column::Number
        }
        () if has(&["MANUFACTURER", "BRAND", "MAKER"]) || is(&["MFR", "MFG", "MANUFACTURE"]) => Column::Maker,
        () if shop
            || has(&["PARTNUMBER", "ORDERCODE", "PARTNO", "SUPPLIERPART", "SYMBOL"])
            || is(&["SKU", "PART", "ORDERNO"]) =>
        {
            Column::Order
        }
        () if has(&["DESCRIPTION"]) => Column::About,
        () => return None,
    })
}

/// A number as shops write it: `1,234`, `1.234,50`, `12 In Stock`, `€0.0123`.
fn number(text: &str) -> Option<f64> {
    let from = text.find(|c: char| c.is_ascii_digit())?;
    let rest = &text[from..];
    let is_part = |c: char| c.is_ascii_digit() || ",.'\u{a0}\u{202f}".contains(c);
    let to = rest.find(|c| !is_part(c)).unwrap_or(rest.len());
    let rest = rest[..to].trim_end_matches(|c: char| !c.is_ascii_digit());
    let rest: String = rest.chars().filter(|c| !"'\u{a0}\u{202f}".contains(*c)).collect();
    let last = rest.rfind([',', '.']);
    let Some(at) = last else { return rest.parse().ok() };
    let sign = rest.as_bytes()[at];
    let many = rest.bytes().filter(|b| *b == sign).count();
    let has_other = rest.bytes().any(|b| (b == b',' || b == b'.') && b != sign);
    // One comma before three digits parts thousands, a point does not. What stands behind both kinds is
    // the point of the number.
    let is_thousands = many > 1 || sign == b',' && !has_other && rest.len() - at == 4 && !rest.starts_with("0,");
    let digits = |s: &str| s.chars().filter(char::is_ascii_digit).collect::<String>();
    if is_thousands {
        return digits(&rest).parse().ok();
    }
    format!("{}.{}", digits(&rest[..at]), digits(&rest[at..])).parse().ok()
}

fn whole(text: &str) -> Option<u64> {
    // `12.5` pieces are none. `1.234` is a thousand and more, as nobody counts parts in fractions.
    let n = number(text)?;
    if n.fract() == 0.0 { Some(n as u64) } else { whole_of(text) }
}

fn whole_of(text: &str) -> Option<u64> {
    let (a, b) = text.trim().split_once('.')?;
    let b: String = b.chars().take_while(char::is_ascii_digit).collect();
    (b.len() == 3).then(|| format!("{a}{b}").parse().ok()).flatten()
}

/// The currency that a text names by its letters or its sign.
fn currency(text: &str) -> Option<&'static str> {
    const ALL: [&str; 27] = [
        "USD", "EUR", "GBP", "INR", "CNY", "JPY", "PLN", "CZK", "SEK", "NOK", "DKK", "CHF", "HUF", "RON",
        "BGN", "CAD", "AUD", "NZD", "SGD", "HKD", "KRW", "TWD", "MYR", "THB", "PHP", "ILS", "TRY",
    ];
    let words = || text.split(|c: char| !c.is_ascii_alphabetic());
    if let Some(found) = ALL.iter().find(|c| words().any(|w| w.eq_ignore_ascii_case(c))) {
        return Some(found);
    }
    let signs = [("€", "EUR"), ("£", "GBP"), ("₹", "INR"), ("zł", "PLN"), ("Kč", "CZK"), ("$", "USD")];
    signs.iter().find(|(s, _)| text.contains(s)).map(|s| s.1)
}

/// The lines of a text with values between commas, semicolons or tabs.
fn lines(text: &str) -> Vec<Vec<String>> {
    let text = text.trim_start_matches('\u{feff}');
    // Excel says in a line of its own what stands between the values.
    let (said, text) = match text.strip_prefix("sep=") {
        Some(rest) => (rest.chars().next(), rest.split_once('\n').map_or("", |r| r.1)),
        None => (None, text),
    };
    let head = text.lines().take(12);
    let count = |c: char| head.clone().map(|l| l.matches(c).count()).max().unwrap_or(0);
    let between = said.unwrap_or_else(|| {
        let mut all = [',', ';', '\t'];
        all.sort_by_key(|c| std::cmp::Reverse(count(*c)));
        all[0]
    });
    let (mut rows, mut row, mut cell) = (Vec::new(), Vec::new(), String::new());
    let (mut quoted, mut chars) = (false, text.chars().peekable());
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            '"' if quoted => quoted = false,
            '"' if cell.trim().is_empty() => (quoted, cell) = (true, String::new()),
            c if quoted => cell.push(c),
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            c if c == between => row.push(std::mem::take(&mut cell)),
            c => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows
}

fn sheets(bytes: &[u8]) -> Result<Vec<Vec<Vec<String>>>, String> {
    let mut book = calamine::open_workbook_auto_from_rs(Cursor::new(bytes.to_vec()))
        .map_err(|e| format!("This table can't be read: {e}"))?;
    let says = |d: &Data| match d {
        Data::Empty => String::new(),
        d => d.to_string(),
    };
    let all = book.worksheets();
    Ok(all.iter().map(|(_, r)| r.rows().map(|row| row.iter().map(says).collect()).collect()).collect())
}

/// Text in the letters of Windows, where it is not Unicode. UTF-16 comes from Excel, too.
fn decode(bytes: &[u8]) -> String {
    let wide = |big: bool| {
        let pairs = bytes[2..].chunks_exact(2);
        let units: Vec<u16> = pairs
            .map(|p| if big { u16::from_be_bytes([p[0], p[1]]) } else { u16::from_le_bytes([p[0], p[1]]) })
            .collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xff, 0xfe, ..] => wide(false),
        [0xfe, 0xff, ..] => wide(true),
        _ => match std::str::from_utf8(bytes) {
            Ok(text) => text.to_owned(),
            Err(_) => bytes.iter().map(|b| if *b == 0x80 { '€' } else { *b as char }).collect(),
        },
    }
}

/// Whether a file of this name can hold a list of a shop.
pub fn is_table(path: &Path) -> bool {
    let end = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    ["csv", "tsv", "xls", "xlsx", "ods"].contains(&&*end)
}

/// Reads a list. The shop is taken from the columns, or else from the name of the file.
pub fn read(name: &str, bytes: &[u8], now: u64) -> Result<Table, String> {
    let is_book = bytes.starts_with(b"PK") || bytes.starts_with(&[0xd0, 0xcf, 0x11, 0xe0]);
    let all = if is_book { sheets(bytes)? } else { vec![lines(&decode(bytes))] };
    // The sheet that tells most counts.
    let read = all.iter().filter_map(|rows| rows_of(name, rows, now));
    let best = read.max_by_key(|t| t.offers.len());
    best.filter(|t| !t.offers.is_empty()).ok_or_else(|| {
        format!("{name} has no list of parts: one line has to name the columns, such as Part number, Stock and Price")
    })
}

fn rows_of(name: &str, rows: &[Vec<String>], now: u64) -> Option<Table> {
    // Above the names of the columns stand addresses and dates.
    let known = |row: &Vec<String>| row.iter().filter(|c| column(c).is_some()).count();
    let names_part = |row: &Vec<String>| {
        let mut all = row.iter().filter_map(|c| column(c));
        all.any(|c| matches!(c, Column::Number | Column::Order))
    };
    let heads = rows.iter().enumerate().take(40).filter(|(_, r)| known(r) > 1 && names_part(r));
    let (at, head) = heads.max_by_key(|(i, r)| (known(r), std::cmp::Reverse(*i)))?;
    let columns: Vec<Option<Column>> = head.iter().map(|c| column(c)).collect();
    let shop = head.iter().filter_map(|c| Shop::named(c)).next().or_else(|| Shop::named(name));
    let shop = shop.unwrap_or_else(|| {
        let name = Path::new(name).file_stem().unwrap_or_default().to_string_lossy();
        Shop::Other(name.into_owned())
    });
    let in_head = head.iter().zip(&columns);
    let mut in_head = in_head.filter(|(_, c)| matches!(c, Some(Column::Price | Column::PriceFrom(_))));
    let usual = in_head.find_map(|(h, _)| currency(h));

    let mut table = Table::default();
    for row in &rows[at + 1..] {
        let mut o = Offer { shop: shop.clone(), seen: now, ..Offer::default() };
        let mut money = usual;
        let mut price = None;
        for (cell, column) in row.iter().zip(&columns) {
            let (cell, Some(column)) = (cell.trim(), column) else { continue };
            if cell.is_empty() {
                continue;
            }
            let first = |to: &mut String| if to.is_empty() { cell.clone_into(to) };
            match column {
                Column::Number => first(&mut o.number),
                Column::Order => first(&mut o.order),
                Column::Maker => first(&mut o.maker),
                Column::About => first(&mut o.about),
                Column::Stock => o.stock = o.stock.or_else(|| stock(cell)),
                Column::Price => {
                    price = price.or_else(|| number(cell));
                    money = currency(cell).or(money);
                }
                Column::PriceFrom(from) => {
                    money = currency(cell).or(money);
                    o.steps.extend(number(cell).filter(|p| *p > 0.0).map(|each| Step { from: *from, each }));
                }
                Column::Asked => o.asked_for = o.asked_for.or_else(|| whole(cell)).filter(|n| *n > 0),
                Column::Least => {
                    // `10\10` is the least and the step.
                    let mut both = cell.split(['\\', '/']).filter_map(whole);
                    o.least = both.next().unwrap_or(1).max(1);
                    o.multiple = both.next().unwrap_or(o.multiple).max(1);
                }
                Column::Multiple => o.multiple = whole(cell).unwrap_or(1).max(1),
                Column::State => o.state = State::read(cell),
                Column::Currency => money = currency(cell).or(money),
            }
        }
        if o.number.is_empty() && o.order.is_empty() {
            table.left_out += usize::from(row.iter().any(|c| !c.trim().is_empty()));
            continue;
        }
        o.steps.sort_by_key(|s| s.from);
        if o.steps.is_empty() {
            o.steps.extend(price.filter(|p| *p > 0.0).map(|each| Step { from: 1, each }));
        } else {
            o.asked_for = None;
        }
        money.unwrap_or_default().clone_into(&mut o.currency);
        table.offers.push(o);
    }
    Some(table)
}

/// `1,234 In Stock`, `Out of stock`, `Yes`.
fn stock(cell: &str) -> Option<u64> {
    let lower = cell.to_lowercase();
    if ["none", "no", "out of stock", "not in stock"].iter().any(|w| lower.starts_with(w)) {
        return Some(0);
    }
    // `On order: 500` is not there.
    if lower.contains("on order") || lower.contains("lead") {
        return lower.contains("in stock").then(|| whole(cell)).flatten().or(Some(0));
    }
    whole(cell)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(name: &str, text: &str) -> Offer {
        let table = read(name, text.as_bytes(), 5).unwrap();
        assert_eq!(table.offers.len(), 1, "{table:?}");
        table.offers[0].clone()
    }

    #[test]
    fn numbers_in_all_ways() {
        for (text, value) in [
            ("1,234", 1234.0),
            ("1.234,50 €", 1234.5),
            ("$0.0123", 0.0123),
            ("0,012", 0.012),
            ("₹1,23,456.70", 123456.7),
            ("12 In Stock", 12.0),
            ("1 234", 1234.0),
            ("1'234.5", 1234.5),
        ] {
            let text = text.replace("1 2", "1\u{a0}2");
            assert_eq!(number(&text), Some(value), "{text}");
        }
        assert_eq!(number("Call"), None);
        assert_eq!(whole("1.234"), Some(1234));
    }

    #[test]
    fn columns_of_shops() {
        let o = one(
            "x.csv",
            "Index,Quantity,Part Number,Manufacturer Part Number,Description,Customer Reference,Available,Backorder,Unit Price,Extended Price\n\
             1,20,296-26990-1-ND,TPS54331DR,\"IC REG BUCK ADJ 3A 8SOIC\",U1,\"12,345\",0,1.93000,$38.60\n",
        );
        assert_eq!((&*o.order, &*o.number), ("296-26990-1-ND", "TPS54331DR"));
        assert_eq!((o.stock, o.asked_for, o.steps[0].each), (Some(12345), Some(20), 1.93));
        let o = one(
            "cart.csv",
            "LCSC Part Number,Manufacture Part Number,Manufacturer,Package,Description,Order Qty.,Min\\Mult Order Qty.,Unit Price($),Order Price($)\n\
             C14663,CC0603KRX7R9BB104,YAGEO,0603,\"50V 100nF\",200,100\\100,0.0021,0.42\n",
        );
        assert_eq!((&o.shop, &*o.number, &*o.maker), (&Shop::Lcsc, "CC0603KRX7R9BB104", "YAGEO"));
        assert_eq!((o.least, o.multiple, &*o.currency), (100, 100, "USD"));
        let o = one(
            "x.csv",
            "Mfr. #;Mouser #;Manufacturer;Availability;Lifecycle;Order Qty.;Price (EUR);Ext.: (EUR)\n\
             BME280;262-BME280;Bosch;1.024 In Stock;Active;5;3,45 €;17,25 €\n",
        );
        assert_eq!((&o.shop, &*o.number, o.stock), (&Shop::Mouser, "BME280", Some(1024)));
        assert_eq!((o.steps[0].each, &*o.currency, o.state), (3.45, "EUR", State::Made));
    }

    #[test]
    fn a_table_of_ones_own() {
        let text = "My shop, 28 December\n\nPart;Price 1;Price 10;Price 100;Currency;Stock\nLM358;0.5;0.4;0.1;INR;40\n;;;;;\nsum;;;;;\n";
        let table = read("corner shop.csv", text.as_bytes(), 0).unwrap();
        assert_eq!(table.offers.len(), 2);
        let o = &table.offers[0];
        assert_eq!(o.shop, Shop::Other("corner shop".to_owned()));
        assert_eq!(o.steps.iter().map(|s| s.from).collect::<Vec<_>>(), [1, 10, 100]);
        assert_eq!(o.currency, "INR");
    }

    #[test]
    fn other_files_say_what_is_missing() {
        assert!(read("a.csv", b"hello\nworld\n", 0).unwrap_err().contains("name the columns"));
        assert!(read("a.xlsx", b"PK\x03\x04broken", 0).is_err());
    }

    #[test]
    fn stock_in_words() {
        assert_eq!(stock("Out of stock"), Some(0));
        assert_eq!(stock("500 On Order"), Some(0));
        assert_eq!(stock("120 In Stock, 500 on order"), Some(120));
        assert_eq!(stock("?"), None);
    }
}
