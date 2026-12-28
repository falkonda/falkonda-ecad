//! What a shop asks for a part, and what a number of them costs there.

use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Clone, PartialEq, Eq, Hash, Debug, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Shop {
    DigiKey,
    Mouser,
    Lcsc,
    Farnell,
    Tme,
    /// Any other, by the name of its file.
    Other(String),
}

impl Shop {
    pub const KNOWN: [Shop; 5] =
        [Shop::DigiKey, Shop::Mouser, Shop::Lcsc, Shop::Farnell, Shop::Tme];

    pub fn name(&self) -> &str {
        match self {
            Shop::DigiKey => "DigiKey",
            Shop::Mouser => "Mouser",
            Shop::Lcsc => "LCSC",
            Shop::Farnell => "Farnell",
            Shop::Tme => "TME",
            Shop::Other(name) => name,
        }
    }

    /// The shop that a text is about, such as the name of a field, a column or a file.
    pub fn named(text: &str) -> Option<Shop> {
        let text = crate::plain(text);
        let has = |words: &[&str]| words.iter().any(|w| text.contains(w));
        Some(match () {
            () if has(&["DIGIKEY"]) => Shop::DigiKey,
            () if has(&["MOUSER"]) => Shop::Mouser,
            () if has(&["LCSC", "JLCPCB", "JLCPART", "SZLCSC"]) => Shop::Lcsc,
            () if has(&["FARNELL", "NEWARK", "ELEMENT14"]) => Shop::Farnell,
            () if text.starts_with("TME") => Shop::Tme,
            () => return None,
        })
    }

    /// The page on which this shop looks for a number, to open in a browser.
    pub fn page(&self, number: &str) -> Option<String> {
        let number = escaped(number);
        Some(match self {
            Shop::DigiKey => format!("https://www.digikey.com/en/products/result?keywords={number}"),
            Shop::Mouser => format!("https://www.mouser.com/c/?q={number}"),
            Shop::Lcsc => format!("https://www.lcsc.com/search?q={number}"),
            Shop::Farnell => format!("https://www.farnell.com/search?st={number}"),
            Shop::Tme => format!("https://www.tme.eu/en/katalog/?search={number}"),
            Shop::Other(_) => return None,
        })
    }

    /// The page on which this shop takes a whole list of parts.
    pub fn list_page(&self) -> Option<&'static str> {
        Some(match self {
            Shop::DigiKey => "https://www.digikey.com/en/mylists",
            Shop::Mouser => "https://www.mouser.com/bom/",
            Shop::Lcsc => "https://www.lcsc.com/bom",
            Shop::Farnell => "https://uk.farnell.com/bom-tool",
            Shop::Tme => "https://www.tme.eu/en/quick-buy/",
            Shop::Other(_) => return None,
        })
    }
}

impl fmt::Display for Shop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A text as a part of an address.
pub(crate) fn escaped(text: &str) -> String {
    let mut out = String::new();
    for b in text.trim().bytes() {
        match b {
            b if b.is_ascii_alphanumeric() || b"-._~".contains(&b) => out.push(b as char),
            b => out += &format!("%{b:02X}"),
        }
    }
    out
}

/// Whether a part can still be had.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum State {
    /// The shop did not say.
    #[default]
    Unknown,
    Made,
    /// Not for new designs, or it ends soon.
    Ending,
    Gone,
}

impl State {
    /// Reads what a shop calls it.
    pub fn read(text: &str) -> State {
        let text = crate::plain(text);
        let has = |words: &[&str]| words.iter().any(|w| text.contains(w));
        match () {
            () if has(&["NOTRECOMMEND", "NRND", "LASTTIME", "LASTBUY", "TOBEDISC", "ENDOFLIFE", "EOL"]) => {
                State::Ending
            }
            () if has(&["OBSOLETE", "DISCONTINUED", "NOLONGERMANUF", "INACTIVE"]) => State::Gone,
            () if has(&["ACTIVE", "PRODUCTION", "NEWPRODUCT"]) => State::Made,
            () => State::Unknown,
        }
    }

    pub fn says(self) -> Option<&'static str> {
        match self {
            State::Unknown | State::Made => None,
            State::Ending => Some("ends soon, not for new designs"),
            State::Gone => Some("no longer made"),
        }
    }
}

/// A price from a number of pieces on.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Step {
    pub from: u64,
    pub each: f64,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Offer {
    pub shop: Shop,
    /// The shop's own number.
    pub order: String,
    pub maker: String,
    pub number: String,
    pub about: String,
    /// Pieces that lie there. `None` where the shop did not say.
    pub stock: Option<u64>,
    /// By growing numbers.
    pub steps: Vec<Step>,
    /// Three letters, such as `EUR`.
    pub currency: String,
    /// The fewest that one can buy, and in what steps.
    pub least: u64,
    pub multiple: u64,
    pub state: State,
    /// The number of pieces that the price was asked for, if there is only that one price.
    pub asked_for: Option<u64>,
    /// Seconds since 1970.
    pub seen: u64,
}

impl Default for Offer {
    fn default() -> Offer {
        Offer {
            shop: Shop::Other(String::new()),
            order: String::new(),
            maker: String::new(),
            number: String::new(),
            about: String::new(),
            stock: None,
            steps: Vec::new(),
            currency: String::new(),
            least: 1,
            multiple: 1,
            state: State::Unknown,
            asked_for: None,
            seen: 0,
        }
    }
}

/// How many to buy, and what that costs.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Buy {
    pub count: u64,
    pub each: f64,
    pub sum: f64,
    /// The price was asked for another number, so it can be a little different.
    pub is_rough: bool,
}

impl Offer {
    /// The cheapest way to get at least `need` pieces. That can be more of them, where a larger number
    /// costs less in all.
    pub fn buy(&self, need: u64) -> Option<Buy> {
        let multiple = self.multiple.max(1);
        let round = |n: u64| n.div_ceil(multiple).checked_mul(multiple);
        let least = round(need.max(self.least).max(1))?;
        let counts = self.steps.iter().filter_map(|s| round(s.from)).filter(|n| *n > least);
        let enough = |n: &u64| *n == least || self.stock.is_none_or(|s| s >= *n);
        let ways = std::iter::once(least).chain(counts).filter(enough).filter_map(|count| {
            let each = self.steps.iter().rev().find(|s| s.from <= count)?.each;
            let is_rough = self.asked_for.is_some_and(|n| n != count);
            Some(Buy { count, each, sum: each * count as f64, is_rough })
        });
        ways.min_by(|a, b| a.sum.total_cmp(&b.sum).then(a.count.cmp(&b.count)))
    }

    /// Whether so many lie there. `None` where nobody knows.
    pub fn has(&self, count: u64) -> Option<bool> {
        self.stock.map(|s| s >= count)
    }

    /// Whether it is this very part.
    pub fn is_for(&self, number: &str) -> bool {
        let number = crate::plain(number);
        !number.is_empty() && [&self.number, &self.order].iter().any(|n| crate::plain(n) == number)
    }
}

/// An amount as people write it: `0.0123 EUR`, `1.20 EUR`, `1,234.50 EUR`.
pub fn money(amount: f64, currency: &str) -> String {
    let digits = match amount.abs() {
        a if a >= 1.0 || a == 0.0 => 2,
        a if a >= 0.01 => 3,
        _ => 5,
    };
    let text = format!("{amount:.digits$}");
    let (whole, rest) = text.split_once('.').unwrap_or((&text, ""));
    let mut out = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) && !out.ends_with('-') {
            out.push(',');
        }
        out.push(c);
    }
    format!("{out}.{rest} {currency}").trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer(steps: &[(u64, f64)]) -> Offer {
        let steps = steps.iter().map(|&(from, each)| Step { from, each }).collect();
        Offer { steps, ..Offer::default() }
    }

    #[test]
    fn more_can_cost_less() {
        let o = offer(&[(1, 0.10), (100, 0.02)]);
        assert_eq!(o.buy(10).unwrap().count, 10);
        let many = o.buy(60).unwrap();
        assert_eq!((many.count, many.sum), (100, 2.0));
        let few = Offer { stock: Some(80), ..o };
        assert_eq!(few.buy(60).unwrap().count, 60, "there are no 100");
    }

    #[test]
    fn whole_packs_are_bought() {
        let o = Offer { least: 5, multiple: 10, ..offer(&[(1, 1.0)]) };
        assert_eq!(o.buy(2).unwrap().count, 10);
        assert_eq!(o.buy(11).unwrap().count, 20);
        // The first price can begin above what is needed.
        assert_eq!(offer(&[(50, 0.1)]).buy(3).unwrap().count, 50);
        assert_eq!(offer(&[]).buy(3), None);
    }

    #[test]
    fn amounts_are_readable() {
        assert_eq!(money(0.00123, "EUR"), "0.00123 EUR");
        assert_eq!(money(0.0123, "EUR"), "0.012 EUR");
        assert_eq!(money(1234567.5, "INR"), "1,234,567.50 INR");
        assert_eq!(money(-123456.0, ""), "-123,456.00");
        assert_eq!(money(0.0, "EUR"), "0.00 EUR");
    }

    #[test]
    fn shops_are_known_by_their_names() {
        for (text, shop) in [
            ("Digi-Key Part Number", Shop::DigiKey),
            ("LCSC Part #", Shop::Lcsc),
            ("Newark", Shop::Farnell),
            ("TME symbol", Shop::Tme),
        ] {
            assert_eq!(Shop::named(text), Some(shop));
        }
        assert_eq!(Shop::named("SMTmethod"), None);
    }

    #[test]
    fn states_are_read() {
        assert_eq!(State::read("Not Recommended for New Designs"), State::Ending);
        assert_eq!(State::read("Active"), State::Made);
        assert_eq!(State::read("NO_LONGER_MANUFACTURED"), State::Gone);
        assert_eq!(State::read("Inactive"), State::Gone);
        assert_eq!(State::read("STOCKED"), State::Unknown);
    }
}
