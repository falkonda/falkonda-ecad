//! What to buy where, for so many boards.

use crate::offer::{Buy, Offer, Shop, State};
use crate::{Drawer, Memory, Need};
use std::collections::BTreeMap;

/// How to choose among shops.
#[derive(Clone, PartialEq, Debug, Default)]
pub enum Way {
    /// Each part where it costs least.
    #[default]
    Cheapest,
    /// Everything here, as far as it has it. Each parcel costs, too.
    Only(Shop),
}

/// The offers that a person chose themselves: the shop and its number, by [`Need::key`].
pub type Picks = BTreeMap<String, (Shop, String)>;

/// One line of the plan.
#[derive(Clone, PartialEq, Debug)]
pub struct Choice {
    /// How many all boards have.
    pub count: u64,
    /// Those that are at home already.
    pub at_home: u64,
    /// Where to buy the rest, and all others, the best ones first.
    pub offers: Vec<(Offer, Option<Buy>)>,
    /// The first offer has them all.
    pub is_there: Option<bool>,
}

impl Choice {
    pub fn missing(&self) -> u64 {
        self.count - self.at_home
    }

    pub fn best(&self) -> Option<(&Offer, Buy)> {
        let (offer, buy) = self.offers.first().filter(|_| self.missing() > 0)?;
        Some((offer, (*buy)?))
    }
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Plan {
    /// One for each need, in the same order.
    pub lines: Vec<Choice>,
    /// What it costs at each shop.
    pub sums: BTreeMap<(Shop, String), f64>,
}

impl Plan {
    /// What all of it costs, for each currency.
    pub fn total(&self) -> BTreeMap<&str, f64> {
        let mut all = BTreeMap::new();
        for ((_, currency), sum) in &self.sums {
            *all.entry(&**currency).or_default() += sum;
        }
        all
    }

    /// Lines of which nobody knows a price.
    pub fn without_price(&self) -> usize {
        self.lines.iter().filter(|l| l.missing() > 0 && l.best().is_none()).count()
    }
}

/// How good an offer is, whatever it costs: a part that is not there helps nobody.
fn rank(offer: &Offer, buy: Option<Buy>, need: u64, way: &Way) -> (bool, u8, bool) {
    let other_shop = matches!(way, Way::Only(s) if *s != offer.shop);
    let stock = match offer.has(buy.map_or(need, |b| b.count)) {
        Some(true) => 0,
        None => 1,
        Some(false) => 2,
    };
    (other_shop, stock, buy.is_none())
}

pub fn plan(needs: &[Need], boards: u64, memory: &Memory, drawer: &Drawer, way: &Way, picks: &Picks) -> Plan {
    let mut plan = Plan::default();
    // Lines that are the same part share what is at home.
    let mut left = drawer.clone();
    // Prices in different money can't be compared, so the one that most offers have comes first.
    let mut money: BTreeMap<&str, usize> = BTreeMap::new();
    for o in needs.iter().flat_map(|n| memory.offers(n)) {
        *money.entry(&o.currency).or_default() += 1;
    }
    let usual = money.iter().max_by_key(|m| m.1).map_or("", |m| m.0).to_owned();
    for need in needs {
        let count = need.each() * boards.max(1);
        let has = left.has(need);
        let at_home = has.min(count);
        left.set(&need.key(), has - at_home);
        let missing = count - at_home;
        let mut offers: Vec<(Offer, Option<Buy>)> =
            memory.offers(need).map(|o| (o.clone(), o.buy(missing.max(1)))).collect();
        offers.sort_by(|(a, x), (b, y)| {
            let key = |o: &Offer, b: &Option<Buy>| (rank(o, *b, missing, way), o.currency != usual);
            let sum = |b: &Option<Buy>| b.map_or(f64::INFINITY, |b| b.sum);
            let ends = |o: &Offer| o.state == State::Gone;
            key(a, x).cmp(&key(b, y)).then(sum(x).total_cmp(&sum(y))).then(ends(a).cmp(&ends(b)))
        });
        // What a person chose comes before all reckoning.
        let pick = picks.get(&need.key());
        let picked = pick.and_then(|(s, n)| offers.iter().position(|o| o.0.shop == *s && o.0.order == *n));
        if let Some(at) = picked {
            offers[..=at].rotate_right(1);
        }
        // Where one shop shall do, others are only shown.
        if let Way::Only(shop) = way
            && picked.is_none()
            && offers.first().is_some_and(|o| o.0.shop != *shop)
        {
            offers.iter_mut().for_each(|o| o.1 = None);
        }
        let is_there = offers.first().and_then(|(o, b)| o.has(b.map_or(missing, |b| b.count)));
        let line = Choice { count, at_home, offers, is_there };
        if let Some((offer, buy)) = line.best() {
            *plan.sums.entry((offer.shop.clone(), offer.currency.clone())).or_default() += buy.sum;
        }
        plan.lines.push(line);
    }
    plan
}

/// The shops that have an offer for any of these.
pub fn shops(needs: &[Need], memory: &Memory) -> Vec<Shop> {
    let all = needs.iter().flat_map(|n| memory.offers(n)).map(|o| o.shop.clone());
    all.collect::<std::collections::BTreeSet<_>>().into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Step;

    fn offer(shop: Shop, number: &str, each: f64, stock: Option<u64>) -> Offer {
        let steps = vec![Step { from: 1, each }];
        let order = format!("{shop}-{number}");
        Offer { shop, order, number: number.to_owned(), steps, stock, currency: "EUR".to_owned(), ..Offer::default() }
    }

    fn need(number: &str, count: usize) -> Need {
        let references = (1..=count).map(|i| format!("R{i}")).collect();
        Need { references, number: Some(number.to_owned()), ..Need::default() }
    }

    #[test]
    fn a_part_that_is_there_wins_over_a_cheaper_one() {
        let mut memory = Memory::default();
        memory.take(vec![
            offer(Shop::Lcsc, "A", 0.1, Some(3)),
            offer(Shop::Tme, "A", 0.3, Some(500)),
            offer(Shop::Mouser, "A", 0.2, None),
            offer(Shop::Farnell, "B", 1.0, Some(5)),
        ]);
        let needs = [need("A", 2), need("B", 1), need("C", 1)];
        let all = plan(&needs, 5, &memory, &Drawer::default(), &Way::Cheapest, &Picks::new());
        assert_eq!(all.lines[0].best().unwrap().0.shop, Shop::Tme);
        assert_eq!(all.lines[0].offers.len(), 3);
        assert_eq!(all.without_price(), 1);
        let picks = Picks::from([("A".to_owned(), (Shop::Mouser, "Mouser-A".to_owned()))]);
        let own = plan(&needs, 5, &memory, &Drawer::default(), &Way::Cheapest, &picks);
        assert_eq!(own.lines[0].best().unwrap().0.shop, Shop::Mouser, "as it was chosen");
        assert_eq!(all.total()["EUR"], 10.0 * 0.3 + 5.0);
        let one = plan(&needs, 1, &memory, &Drawer::default(), &Way::Cheapest, &Picks::new());
        assert_eq!(one.lines[0].best().unwrap().0.shop, Shop::Lcsc, "for one board there are enough");
        let only = plan(&needs, 1, &memory, &Drawer::default(), &Way::Only(Shop::Farnell), &Picks::new());
        assert_eq!(only.lines[0].best(), None, "it does not have it");
        assert_eq!(only.lines[1].best().unwrap().1.sum, 1.0);
    }

    #[test]
    fn what_is_at_home_is_not_bought() {
        let mut memory = Memory::default();
        memory.take(vec![offer(Shop::Tme, "A", 1.0, Some(100))]);
        let mut drawer = Drawer::default();
        drawer.set("A", 7);
        // The same part in two lines.
        let all = plan(&[need("A", 5), need("A", 4)], 1, &memory, &drawer, &Way::Cheapest, &Picks::new());
        assert_eq!((all.lines[0].at_home, all.lines[1].at_home), (5, 2));
        assert_eq!(all.lines[0].best(), None);
        assert_eq!(all.total()["EUR"], 2.0);
    }
}
