//! Lists to order by, in a form that the pages of shops take: a line for each part, with its number,
//! how many, and which parts of the board it is for.

use crate::{Need, Plan, Shop};

fn row(cells: &[&str]) -> String {
    let cell = |c: &&str| {
        // A program for tables must not take a name for a formula.
        let safe = if c.starts_with(['=', '+', '-', '@']) { format!("'{c}") } else { (*c).to_owned() };
        format!("\"{}\"", safe.replace('"', "\"\""))
    };
    cells.iter().map(cell).collect::<Vec<_>>().join(",") + "\n"
}

/// What to buy at one shop, or with `None` all that is missing, to ask any shop for prices. Gives the list
/// and the parts that can't be on it, as they have no number.
pub fn list(needs: &[Need], plan: &Plan, shop: Option<&Shop>) -> (String, Vec<String>) {
    let mut text = row(&["Quantity", "Manufacturer Part Number", "Manufacturer", "Order Number", "Reference", "Description"]);
    let mut left_out = Vec::new();
    for (need, line) in needs.iter().zip(&plan.lines).filter(|(_, l)| l.missing() > 0) {
        let best = line.best();
        let (mut count, mut number) = (line.missing(), need.number.clone().unwrap_or_default());
        let known = need.orders.first().filter(|_| shop.is_none());
        let (mut maker, mut order) = (need.maker.clone(), known.map(|o| o.1.clone()).unwrap_or_default());
        if let Some(shop) = shop {
            let Some((offer, buy)) = best.filter(|b| b.0.shop == *shop) else { continue };
            count = buy.count;
            order.clone_from(&offer.order);
            for (own, theirs) in [(&mut number, &offer.number), (&mut maker, &offer.maker)] {
                if !theirs.is_empty() {
                    own.clone_from(theirs);
                }
            }
        }
        let references = need.references.join(" ");
        if number.is_empty() && order.is_empty() {
            left_out.push(references);
            continue;
        }
        let about = format!("{} {}", need.value, need.package);
        text += &row(&[&count.to_string(), &number, &maker, &order, &references, about.trim()]);
    }
    (text, left_out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Drawer, Memory, Offer, Step, Way, plan};

    #[test]
    fn a_list_for_each_shop() {
        let need = |number: Option<&str>, reference: &str| Need {
            references: vec![reference.to_owned()],
            value: "x\"".to_owned(),
            number: number.map(str::to_owned),
            ..Need::default()
        };
        let needs = [need(Some("A"), "R1"), need(Some("B"), "R2"), need(None, "R3")];
        let mut memory = Memory::default();
        memory.take(vec![Offer {
            shop: Shop::Tme,
            order: "T-A".to_owned(),
            number: "A".to_owned(),
            multiple: 10,
            steps: vec![Step { from: 1, each: 0.1 }],
            ..Offer::default()
        }]);
        let plan = plan(&needs, 2, &memory, &Drawer::default(), &Way::Cheapest, &crate::plan::Picks::new());
        let (text, left_out) = list(&needs, &plan, Some(&Shop::Tme));
        assert_eq!(text.lines().nth(1), Some(r#""10","A","","T-A","R1","x""""#));
        assert_eq!((text.lines().count(), left_out.len()), (2, 0));
        let (text, left_out) = list(&needs, &plan, None);
        assert_eq!((text.lines().count(), left_out), (3, vec!["R3".to_owned()]));
        // What we write can be read again.
        assert_eq!(crate::table::read("a.csv", text.as_bytes(), 0).unwrap().offers.len(), 2);
    }
}
