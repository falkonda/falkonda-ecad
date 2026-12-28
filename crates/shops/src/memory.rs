//! What shops said, kept for a while, so that nobody is asked twice on one day and the prices are there
//! without a network. What is too old is thrown away: the shops ask for that.

use crate::offer::{Offer, Shop};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const FILE: &str = "offers.json";
const DAY: u64 = 24 * 3600;
/// Files that a person took from a shop are theirs. Their prices are old after this, and say so.
const OLD: u64 = 30 * DAY;

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Reads a file of ours. One that is not there is empty.
pub(crate) fn load<T: DeserializeOwned + Default>(folder: Option<&Path>, name: &str) -> Result<T, String> {
    let Some(path) = folder.map(|f| f.join(name)) else { return Ok(T::default()) };
    match fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("{} can't be read: {e}", path.display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(format!("{} can't be read: {e}", path.display())),
    }
}

/// Writes it beside the old one first, so that it is never half there. Only its owner may read it.
pub(crate) fn store<T: Serialize>(folder: Option<&Path>, name: &str, what: &T) -> io::Result<()> {
    let Some(folder) = folder else { return Ok(()) };
    fs::create_dir_all(folder)?;
    let (path, new) = (folder.join(name), folder.join(format!("{name}.{}.new", std::process::id())));
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    io::Write::write_all(&mut options.open(&new)?, &serde_json::to_vec_pretty(what)?)?;
    fs::rename(&new, &path).inspect_err(|_| drop(fs::remove_file(&new)))
}

/// A question to a shop, and when it was answered.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
struct Asked {
    shop: Shop,
    number: String,
    time: u64,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Memory {
    /// From shops that were asked.
    asked: Vec<Asked>,
    answers: Vec<Offer>,
    /// From files, with the shop. A newer file of a shop puts right what it names, and leaves the rest.
    files: Vec<Offer>,
    #[serde(skip)]
    folder: Option<PathBuf>,
}

impl Memory {
    pub fn open(folder: Option<PathBuf>) -> Memory {
        // Nothing in it that can't be had again.
        let mut memory: Memory = load(folder.as_deref(), FILE).unwrap_or_default();
        memory.folder = folder;
        memory.forget(now());
        memory
    }

    pub fn save(&self) -> io::Result<()> {
        store(self.folder.as_deref(), FILE, self)
    }

    /// Throws away the answers that are older than a day.
    pub fn forget(&mut self, now: u64) {
        self.asked.retain(|a| a.time + DAY > now);
        self.answers.retain(|o| o.seen + DAY > now);
    }

    /// Whether this shop told about the number not long ago.
    pub fn knows(&self, shop: &Shop, number: &str) -> bool {
        let number = crate::plain(number);
        self.asked.iter().any(|a| a.shop == *shop && a.number == number)
    }

    pub fn learn(&mut self, shop: &Shop, number: &str, offers: Vec<Offer>, now: u64) {
        let number = crate::plain(number);
        self.asked.retain(|a| a.shop != *shop || a.number != number);
        self.answers.retain(|o| o.shop != *shop || !offers.iter().any(|n| n.order == o.order));
        self.answers.retain(|o| o.shop != *shop || !o.is_for(&number));
        self.asked.push(Asked { shop: shop.clone(), number, time: now });
        self.answers.extend(offers);
    }

    /// Takes a list that a person has.
    pub fn take(&mut self, offers: Vec<Offer>) {
        let is_same = |a: &Offer, b: &Offer| {
            let same = |x: &str, y: &str| !x.is_empty() && crate::plain(x) == crate::plain(y);
            a.shop == b.shop && (same(&a.order, &b.order) || a.order.is_empty() && same(&a.number, &b.number))
        };
        self.files.retain(|o| !offers.iter().any(|n| is_same(n, o)));
        self.files.extend(offers);
    }

    /// Forgets the lists of a shop.
    pub fn drop_files(&mut self, shop: &Shop) {
        self.files.retain(|o| o.shop != *shop);
    }

    /// The shops there are lists of, with the number of parts and the time of the newest.
    pub fn lists(&self) -> Vec<(Shop, usize, u64)> {
        let mut all: Vec<(Shop, usize, u64)> = Vec::new();
        for o in &self.files {
            match all.iter_mut().find(|a| a.0 == o.shop) {
                Some(a) => (a.1, a.2) = (a.1 + 1, a.2.max(o.seen)),
                None => all.push((o.shop.clone(), 1, o.seen)),
            }
        }
        all
    }

    /// All offers for one of these numbers, answers of shops first.
    pub fn offers<'a>(&'a self, need: &'a crate::Need) -> impl Iterator<Item = &'a Offer> {
        let number = need.number.as_deref().unwrap_or_default();
        let fits = move |o: &&Offer| {
            // A number of one shop says nothing at another.
            crate::plain(&o.number) == crate::plain(number) && !number.is_empty()
                || need.orders.iter().any(|(s, n)| *s == o.shop && o.is_for(n))
        };
        let is_answered = |o: &Offer| self.answers.iter().any(|a| a.shop == o.shop && a.order == o.order);
        let files = self.files.iter().filter(move |o| !is_answered(o));
        self.answers.iter().chain(files).filter(fits)
    }
}

/// How old a price is, if that has to be said.
pub fn age(offer: &Offer, now: u64) -> Option<String> {
    let old = now.saturating_sub(offer.seen);
    (old > OLD).then(|| format!("price is {} days old", old / DAY))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer(shop: Shop, order: &str, number: &str, seen: u64) -> Offer {
        Offer { shop, order: order.to_owned(), number: number.to_owned(), seen, ..Offer::default() }
    }

    fn need(number: &str, orders: &[(Shop, &str)]) -> crate::Need {
        let orders = orders.iter().map(|(s, n)| (s.clone(), (*n).to_owned())).collect();
        crate::Need { number: Some(number.to_owned()), orders, ..Default::default() }
    }

    #[test]
    fn answers_go_after_a_day_and_files_stay() {
        let mut m = Memory::default();
        m.learn(&Shop::Tme, "LM358", vec![offer(Shop::Tme, "LM358-ST", "LM358", 10)], 10);
        m.take(vec![offer(Shop::Lcsc, "C1", "LM358", 10)]);
        assert!(m.knows(&Shop::Tme, "lm-358"));
        assert_eq!(m.offers(&need("LM358", &[])).count(), 2);
        m.forget(10 + DAY);
        assert!(!m.knows(&Shop::Tme, "LM358"));
        assert_eq!(m.offers(&need("LM358", &[])).count(), 1);
    }

    #[test]
    fn a_number_of_one_shop_counts_only_there() {
        let mut m = Memory::default();
        m.take(vec![offer(Shop::Lcsc, "C1", "A1", 0), offer(Shop::Tme, "C1", "B1", 0)]);
        let found = need("X", &[(Shop::Lcsc, "C1")]);
        assert_eq!(m.offers(&found).map(|o| &*o.number).collect::<Vec<_>>(), ["A1"]);
        // A part without any number is nothing that a shop can have.
        let none = crate::Need::default();
        assert_eq!(m.offers(&none).count(), 0);
    }

    #[test]
    fn it_is_there_again() {
        let folder = std::env::temp_dir().join(format!("ecad-shops-{}", std::process::id()));
        let mut m = Memory::open(Some(folder.clone()));
        m.take(vec![offer(Shop::Other("me".to_owned()), "C1", "A1", now())]);
        m.save().unwrap();
        assert_eq!(Memory::open(Some(folder.clone())).lists().len(), 1);
        fs::write(folder.join("drawer.json"), "{").unwrap();
        assert!(crate::Drawer::open(Some(folder.clone())).is_err(), "it must not be written over");
        fs::remove_dir_all(folder).unwrap();
    }
}
