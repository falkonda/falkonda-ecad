//! The accounts of the user at shops. They stay on this computer, in a file that only its owner may
//! read, and go nowhere but to that shop.

use crate::offer::Shop;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const FILE: &str = "accounts.json";

/// The shops of Farnell that programs can ask, with the country and the money of each.
pub const STORES: [(&str, &str, &str); 45] = [
    ("at.farnell.com", "Austria", "EUR"),
    ("au.element14.com", "Australia", "AUD"),
    ("be.farnell.com", "Belgium", "EUR"),
    ("bg.farnell.com", "Bulgaria", "EUR"),
    ("canada.newark.com", "Canada", "CAD"),
    ("ch.farnell.com", "Switzerland", "CHF"),
    ("cn.element14.com", "China", "CNY"),
    ("cz.farnell.com", "Czechia", "CZK"),
    ("de.farnell.com", "Germany", "EUR"),
    ("dk.farnell.com", "Denmark", "DKK"),
    ("ee.farnell.com", "Estonia", "EUR"),
    ("es.farnell.com", "Spain", "EUR"),
    ("fi.farnell.com", "Finland", "EUR"),
    ("fr.farnell.com", "France", "EUR"),
    ("hk.element14.com", "Hong Kong", "HKD"),
    ("hu.farnell.com", "Hungary", "HUF"),
    ("ie.farnell.com", "Ireland", "EUR"),
    ("il.farnell.com", "Israel", "ILS"),
    ("in.element14.com", "India", "INR"),
    ("it.farnell.com", "Italy", "EUR"),
    ("kr.element14.com", "South Korea", "KRW"),
    ("lt.farnell.com", "Lithuania", "EUR"),
    ("lv.farnell.com", "Latvia", "EUR"),
    ("mexico.newark.com", "Mexico", "USD"),
    ("my.element14.com", "Malaysia", "MYR"),
    ("nl.farnell.com", "Netherlands", "EUR"),
    ("no.farnell.com", "Norway", "NOK"),
    ("nz.element14.com", "New Zealand", "NZD"),
    ("ph.element14.com", "Philippines", "PHP"),
    ("pl.farnell.com", "Poland", "PLN"),
    ("pt.farnell.com", "Portugal", "EUR"),
    ("ro.farnell.com", "Romania", "RON"),
    ("se.farnell.com", "Sweden", "SEK"),
    ("sg.element14.com", "Singapore", "SGD"),
    ("si.farnell.com", "Slovenia", "EUR"),
    ("sk.farnell.com", "Slovakia", "EUR"),
    ("th.element14.com", "Thailand", "THB"),
    ("tr.farnell.com", "Turkey", "EUR"),
    ("tw.element14.com", "Taiwan", "TWD"),
    ("uk.farnell.com", "United Kingdom", "GBP"),
    ("vn.element14.com", "Vietnam", "USD"),
    ("www.newark.com", "United States", "USD"),
    ("export.farnell.com", "Any other country", "GBP"),
    ("cpc.farnell.com", "CPC, United Kingdom", "GBP"),
    ("cpcireland.farnell.com", "CPC, Ireland", "EUR"),
];

/// The store that a person means: `India`, `in.element14.com`.
pub fn store(text: &str) -> Option<&'static (&'static str, &'static str, &'static str)> {
    let text = text.trim().to_lowercase();
    STORES.iter().find(|s| s.0 == text || s.1.to_lowercase() == text)
}

/// The two letters of the country of a store.
pub fn code(store: &str) -> &'static str {
    let known = STORES.iter().find(|s| s.0 == store).map_or("", |s| s.0);
    match known.split('.').next().unwrap_or_default() {
        "uk" | "cpc" | "export" | "" => "GB",
        "www" => "US",
        "canada" => "CA",
        "mexico" => "MX",
        "cpcireland" => "IE",
        // All others begin with them.
        two => CODES.iter().find(|c| c.eq_ignore_ascii_case(two)).copied().unwrap_or("GB"),
    }
}

const CODES: [&str; 38] = [
    "AT", "AU", "BE", "BG", "CH", "CN", "CZ", "DE", "DK", "EE", "ES", "FI", "FR", "HK", "HU", "IE", "IL", "IN",
    "IT", "KR", "LT", "LV", "MY", "NL", "NO", "NZ", "PH", "PL", "PT", "RO", "SE", "SG", "SI", "SK", "TH", "TR",
    "TW", "VN",
];

/// The country that this computer is set to, as the name of a store. Nothing is asked for it.
pub fn here() -> Option<&'static str> {
    let name = |n| std::env::var(n).ok().filter(|v| !v.is_empty());
    from_language(&["LC_ALL", "LC_MONETARY", "LANG"].into_iter().find_map(name)?)
}

/// `en_IN.UTF-8` is India.
fn from_language(text: &str) -> Option<&'static str> {
    let country = text.split_once('_')?.1.get(..2)?;
    STORES.iter().find(|s| code(s.0) == country).map(|s| s.1)
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Accounts {
    pub farnell: Option<Farnell>,
    pub tme: Option<Tme>,
    #[serde(skip)]
    folder: Option<PathBuf>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Farnell {
    pub key: String,
    /// One of [`STORES`].
    pub store: String,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Tme {
    pub token: String,
    pub secret: String,
    /// Two letters, such as `PL`.
    pub country: String,
    pub currency: String,
}

impl Tme {
    /// For the country of one of [`STORES`]. TME sells in few currencies, and takes its usual one elsewhere.
    pub fn new(token: String, secret: String, store: &str) -> Tme {
        let money = STORES.iter().find(|s| s.0 == store).map_or("", |s| s.2);
        let currency = if ["EUR", "USD", "GBP", "PLN"].contains(&money) { money } else { "" };
        Tme { token, secret, country: code(store).to_owned(), currency: currency.to_owned() }
    }
}

/// Keys stand in no message, not even by mistake.
impl std::fmt::Debug for Farnell {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Farnell({})", self.store)
    }
}

impl std::fmt::Debug for Tme {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Tme({})", self.country)
    }
}

/// Where a free account is made.
pub fn sign_up(shop: &Shop) -> Option<&'static str> {
    match shop {
        Shop::Farnell => Some("https://partner.element14.com"),
        Shop::Tme => Some("https://developers.tme.eu/en/signup"),
        _ => None,
    }
}

impl Accounts {
    pub fn open(folder: Option<PathBuf>) -> Result<Accounts, String> {
        let mut all: Accounts = crate::memory::load(folder.as_deref(), FILE)?;
        all.folder = folder;
        Ok(all)
    }

    pub fn save(&self) -> std::io::Result<()> {
        crate::memory::store(self.folder.as_deref(), FILE, self)
    }

    /// The shops that can be asked.
    pub fn shops(&self) -> Vec<Shop> {
        let farnell = self.farnell.iter().map(|_| Shop::Farnell);
        farnell.chain(self.tme.iter().map(|_| Shop::Tme)).collect()
    }

    pub fn remove(&mut self, shop: &Shop) {
        match shop {
            Shop::Farnell => self.farnell = None,
            Shop::Tme => self.tme = None,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_not_told() {
        let farnell = Farnell { key: "topsecret".into(), store: "in.element14.com".into() };
        let all = Accounts { farnell: Some(farnell), ..Accounts::default() };
        assert!(!format!("{all:?}").contains("topsecret"));
        assert_eq!(all.shops(), [Shop::Farnell]);
    }

    #[test]
    fn stores_are_found_by_country() {
        assert_eq!(store(" india").map(|s| s.2), Some("INR"));
        assert_eq!(store("atlantis"), None);
        assert_eq!(from_language("en_IN.UTF-8"), Some("India"));
        assert_eq!(from_language("en_GB"), Some("United Kingdom"));
        assert_eq!((from_language("C.UTF-8"), from_language("de_ZZ")), (None, None));
        // Each store has its country.
        assert!(STORES.iter().filter(|s| code(s.0) == "GB").count() == 3);
        assert_eq!(Tme::new(String::new(), String::new(), "in.element14.com").currency, "");
    }
}
