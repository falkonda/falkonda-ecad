//! The parts that a design needs, those that are the same together.

use crate::offer::Shop;
use ecad_board::Board;
use ecad_library::passive::{Order, Passive};
use ecad_schematic::{Audience, Design, Nets};
use ecad_sexpr::NodeId;

/// Parts that are the same.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Need {
    /// In their order: `R2`, `R10`.
    pub references: Vec<String>,
    pub value: String,
    /// The name of the footprint without its library.
    pub package: String,
    pub maker: String,
    /// The maker's order number, if one is known.
    pub number: Option<String>,
    /// The number is only the value, which looks like one.
    pub is_guess: bool,
    /// The numbers at shops.
    pub orders: Vec<(Shop, String)>,
}

impl Need {
    /// How many one board has.
    pub fn each(&self) -> u64 {
        self.references.len() as u64
    }

    /// By what the part is known in the drawer: its order number, or else value and package.
    pub fn key(&self) -> String {
        match &self.number {
            Some(n) => n.clone(),
            None => format!("{} {}", self.value, self.package).trim().to_owned(),
        }
    }

    /// An order number for a plain resistor or capacitor that has none, with its maker, and what
    /// it is beyond what the schematic says: `X7R, 50 V`.
    pub fn suggestion(&self) -> Option<(Order, Option<String>)> {
        if self.number.is_some() || !self.orders.is_empty() {
            return None;
        }
        let part = Passive::of_design(&self.references[0], &self.value, &self.package)?;
        Some((part.order?, part.is_like))
    }

    /// What a person calls it.
    pub fn title(&self) -> &str {
        match &self.number {
            Some(n) if !n.is_empty() => n,
            _ => &self.value,
        }
    }
}

/// What a field says of buying.
#[derive(PartialEq, Debug)]
enum Says {
    Number,
    Maker,
    Order(Shop),
}

fn says(field: &str) -> Option<Says> {
    let name = crate::plain(field);
    // `Mouser Price/Stock` and `DigiKey_Link` name no part.
    if ["PRICE", "STOCK", "DESCRIPTION", "URL", "LINK", "QTY"].iter().any(|w| name.contains(w)) {
        return None;
    }
    if let Some(shop) = Shop::named(field) {
        return Some(Says::Order(shop));
    }
    let is = |all: &[&str]| all.contains(&&*name);
    if is(&["MANUFACTURER", "MFR", "MFG", "MAKER", "MANF", "MF", "MANUFACTURERNAME", "MFRNAME", "MFGNAME"]) {
        return Some(Says::Maker);
    }
    let within = ["MPN", "PARTNUMBER", "PARTNO", "ORDERNUMBER", "MFRNO", "MANUFACTURERPART"];
    let is_number = is(&["PN", "MFRPN", "MFGPN"]) || within.iter().any(|w| name.contains(w));
    // The number of a supplier that is not named helps nobody.
    let is_other = ["SUPPLIER", "DISTRIBUTOR", "VENDOR", "INTERNAL"].iter().any(|w| name.contains(w));
    (is_number && !is_other).then_some(Says::Number)
}

/// Whether the maker's order number stands in a field of this name.
pub fn is_number_field(name: &str) -> bool {
    says(name) == Some(Says::Number)
}

/// Whether the maker stands there.
pub fn is_maker_field(name: &str) -> bool {
    says(name) == Some(Says::Maker)
}

/// One part of a design.
struct One<'a> {
    reference: String,
    value: String,
    package: String,
    fields: Vec<(&'a str, &'a str)>,
}

fn collect<'a>(all: impl Iterator<Item = One<'a>>) -> Vec<Need> {
    let mut needs: Vec<Need> = Vec::new();
    for one in all {
        let mut need = Need { value: one.value, package: one.package, ..Need::default() };
        for (name, value) in one.fields {
            let value = value.trim();
            if ["", "~", "-"].contains(&value) {
                continue;
            }
            match says(name) {
                Some(Says::Number) if need.number.is_none() => need.number = Some(value.to_owned()),
                Some(Says::Maker) => value.clone_into(&mut need.maker),
                Some(Says::Order(shop)) if !need.orders.iter().any(|o| o.0 == shop) => {
                    need.orders.push((shop, value.to_owned()));
                }
                _ => {}
            }
        }
        need.orders.sort();
        if need.number.is_none() && is_number(&need.value) {
            (need.number, need.is_guess) = (Some(need.value.clone()), true);
        }
        // The same order number is the same part, whatever the schematic calls it: `USB1`, `USB2`.
        let is_same = |n: &&mut Need| {
            let numbers = [&n.number, &need.number].map(|n| n.as_deref().map(crate::plain));
            numbers[0] == numbers[1]
                && n.orders == need.orders
                && (numbers[0].is_some() || (&n.value, &n.package) == (&need.value, &need.package))
        };
        match needs.iter_mut().find(is_same) {
            Some(n) => n.references.push(one.reference),
            None => {
                need.references.push(one.reference);
                needs.push(need);
            }
        }
    }
    for n in &mut needs {
        n.references.sort_by(|a, b| natural(a, b));
    }
    needs.sort_by(|a, b| natural(&a.references[0], &b.references[0]));
    needs
}

/// Whether a value is an order number, such as `TPS54331DR`, and not `100nF` or `Conn_01x04`.
fn is_number(value: &str) -> bool {
    let digits = value.chars().filter(char::is_ascii_digit).count();
    let letters = value.chars().filter(char::is_ascii_uppercase).count();
    // `16MHZ` is a value, `2N7002` is not.
    let after = value.trim_start_matches(|c: char| c.is_ascii_digit());
    let is_amount = after.len() < value.len() && !after.contains(|c: char| c.is_ascii_digit());
    value.is_ascii()
        && !is_amount
        && (5..40).contains(&value.len())
        && !value.contains(['_', ' ', ','])
        && value.starts_with(|c: char| c.is_ascii_uppercase() || c == '1' || c == '2' || c == '7')
        && digits > 1
        && (letters > 1 || letters == 1 && digits > 3)
        && !value.chars().any(|c| c.is_ascii_lowercase())
}

/// The names of parts as people count them.
fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    let split = |s: &str| {
        let at = s.find(|c: char| c.is_ascii_digit()).unwrap_or(s.len());
        let number: String = s[at..].chars().take_while(char::is_ascii_digit).collect();
        (s[..at].to_owned(), number.parse::<u64>().unwrap_or(0), s.to_owned())
    };
    split(a).cmp(&split(b))
}

/// Whether a field tells how to buy this one part: a number, a maker, a shop's page or price.
pub fn is_of_buying(name: &str) -> bool {
    says(name).is_some() || Shop::named(name).is_some()
}

/// Where a symbol keeps what one orders it by.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Place {
    pub page: usize,
    pub symbol: NodeId,
    /// The names of its fields, the usual ones if it has none yet.
    pub number: String,
    pub maker: String,
    /// All its fields that tell how to buy this one part.
    pub of_buying: Vec<String>,
}

/// The symbols of these parts. One that is on a page used twice is there once.
pub fn places(design: &Design, references: &[String]) -> Vec<Place> {
    let of = design.parts.iter().filter(|p| references.contains(&p.reference));
    let mut all: Vec<Place> = of
        .map(|part| {
            let symbol = design.symbol(part);
            let own = |is: fn(&str) -> bool, usual: &str| {
                let field = symbol.fields.iter().find(|f| is(&f.name));
                field.map_or(usual.to_owned(), |f| f.name.to_string())
            };
            Place {
                page: design.sheets[part.sheet].page,
                symbol: symbol.node,
                number: own(is_number_field, "MPN"),
                maker: own(is_maker_field, "Manufacturer"),
                of_buying: symbol.fields.iter().map(|f| &*f.name).filter(|n| is_of_buying(n)).map(str::to_owned).collect(),
            }
        })
        .collect();
    all.sort();
    all.dedup();
    all
}

fn package(id: &str) -> String {
    id.split_once(':').map_or(id, |(_, name)| name).to_owned()
}

/// The parts of a schematic, in the variant that is chosen. What is not fitted, or not bought, is left out.
pub fn needs_of_design(design: &Design) -> Vec<Need> {
    let all = design.components(&Nets::new(design), Audience::PartsList);
    let bought = all.iter().filter(|c| c.in_bom && !c.dnp && !c.reference.starts_with('#'));
    // Logos, holes and strips of tape have no pins. Only a screw or heat sink with a number is bought.
    let is_part = |c: &&ecad_schematic::Component| {
        !c.terminals.is_empty()
            || c.fields.iter().any(|(n, v)| matches!(says(n), Some(Says::Number | Says::Order(_))) && !matches!(v.trim(), "" | "~" | "-"))
    };
    collect(bought.filter(is_part).map(|c| One {
        reference: c.reference.clone(),
        value: c.value.clone(),
        package: package(&c.footprint),
        fields: c.fields.iter().map(|(n, v)| (&**n, &**v)).collect(),
    }))
}

/// The same for a board that has no schematic beside it. Prints without pads are no parts.
pub fn needs_of_board(board: &Board) -> Vec<Need> {
    let is_out = ["exclude_from_bom", "virtual", "dnp"];
    let bought = board.footprints.iter();
    let bought = bought.filter(|f| !f.pads.is_empty() && !is_out.iter().any(|a| f.has_attribute(a)));
    collect(bought.map(|f| One {
        reference: f.reference().to_owned(),
        value: f.value().to_owned(),
        package: package(&f.lib_id),
        fields: f.texts.iter().filter_map(|t| Some((t.field.as_deref()?, &*t.text))).collect(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one<'a>(reference: &str, value: &str, fields: &[(&'a str, &'a str)]) -> One<'a> {
        One {
            reference: reference.to_owned(),
            value: value.to_owned(),
            package: "R_0603".to_owned(),
            fields: fields.to_vec(),
        }
    }

    #[test]
    fn the_same_parts_are_one_line() {
        let all = [
            one("R10", "10k", &[("MPN", "RC0603FR-0710KL"), ("Manufacturer", "Yageo")]),
            one("R2", "10k", &[("MPN", "RC0603FR-0710KL")]),
            one("R1", "10k", &[("MPN", "~")]),
            one("R3", "pull up", &[("MPN", "rc0603fr-0710kl")]),
            one("U1", "TPS54331DR", &[("Mouser Price/Stock", "x"), ("LCSC Part", "C9865")]),
        ];
        let all = collect(all.into_iter());
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].number, None);
        assert_eq!(all[0].key(), "10k R_0603");
        assert_eq!((all[1].references.join(" "), &*all[1].maker), ("R2 R3 R10".to_owned(), "Yageo"));
        assert_eq!(all[2].orders, [(Shop::Lcsc, "C9865".to_owned())]);
        assert!(all[2].is_guess);
    }

    #[test]
    fn fields_say_what_they_are() {
        assert_eq!(says("Manufacturer Part Number"), Some(Says::Number));
        assert_eq!(says("Manufacturer_Name"), Some(Says::Maker));
        assert_eq!(says("Mouser Part Number"), Some(Says::Order(Shop::Mouser)));
        assert_eq!(says("Supplier Part Number"), None);
        assert_eq!(says("Height"), None);
    }

    #[test]
    fn values_are_no_order_numbers() {
        for value in ["100nF", "10k", "Conn_01x04", "LED", "USB_C", "4K7", "16MHZ", "SW_Push"] {
            assert!(!is_number(value), "{value}");
        }
        for value in ["TPS54331DR", "1N4148", "2N7002", "BME280", "74HC595", "ATMEGA328P-AU"] {
            assert!(is_number(value), "{value}");
        }
    }
}
