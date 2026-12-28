//! Farnell, Newark and element14, which are one shop with one interface for programs. Its rules allow
//! an own key in a program of one's own work, prices beside those of others for one's own use, and a
//! copy for 48 hours. Read at in.element14.com/terms-of-use-for-api on 28 December 2026.

use crate::accounts::{Farnell, STORES};
use crate::offer::{Offer, Shop, State, Step, escaped};
use serde_json::Value;

/// The address with the answer about a maker's number, or about the shop's own.
pub fn address(account: &Farnell, number: &str, is_own: bool) -> String {
    let kind = if is_own { "id" } else { "manuPartNum" };
    format!(
        "https://api.element14.com/catalog/products?term={kind}%3A{}&storeInfo.id={}\
         &callInfo.apiKey={}&callInfo.responseDataFormat=JSON&resultsSettings.offset=0\
         &resultsSettings.numberOfResults=10&resultsSettings.responseGroup=large",
        escaped(number),
        escaped(&account.store),
        escaped(&account.key),
    )
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.trim().to_owned(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

/// A number, also where it stands in quotes.
fn number(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str()?.trim().parse().ok())
}

/// Reads an answer. The name of what holds the products goes by what was asked.
pub fn read(json: &str, store: &str, now: u64) -> Result<Vec<Offer>, String> {
    let all: Value = serde_json::from_str(json).map_err(|e| format!("Farnell's answer can't be read: {e}"))?;
    if let Some(fault) = all.pointer("/Fault/Detail/searchException/exceptionString").or(all.pointer("/Fault/Reason/Text")) {
        // An unknown number is an answer as well.
        let fault = text(fault);
        return if fault.to_lowercase().contains("not valid") || fault.to_lowercase().contains("no result") {
            Ok(Vec::new())
        } else {
            Err(format!("Farnell says: {fault}"))
        };
    }
    let products = all.as_object().into_iter().flat_map(|o| o.values()).find_map(|r| r.get("products"));
    let products = products.and_then(Value::as_array).map_or(&[][..], |p| p);
    let currency = STORES.iter().find(|s| s.0 == store).map_or("", |s| s.2);
    Ok(products.iter().map(|p| offer(p, currency, now)).collect())
}

fn offer(p: &Value, currency: &str, now: u64) -> Offer {
    let first = |names: &[&str]| names.iter().map(|n| text(&p[*n])).find(|t| !t.is_empty()).unwrap_or_default();
    let count = |names: &[&str]| names.iter().find_map(|n| number(&p[*n])).filter(|n| *n >= 1.0).unwrap_or(1.0) as u64;
    let step = |s: &Value| Some(Step { from: number(&s["from"])?.max(1.0) as u64, each: number(&s["cost"])? });
    let mut steps: Vec<Step> = p["prices"].as_array().into_iter().flatten().filter_map(step).collect();
    steps.retain(|s| s.each > 0.0);
    steps.sort_by_key(|s| s.from);
    let level = number(&p["stock"]["level"]).or_else(|| number(&p["inv"]));
    let state = match (number(&p["releaseStatusCode"]).unwrap_or(0.0) as i64, State::read(&first(&["productStatus"]))) {
        (7, _) | (_, State::Gone) => State::Gone,
        (6, _) | (_, State::Ending) => State::Ending,
        (4, _) => State::Made,
        _ => State::Unknown,
    };
    Offer {
        shop: Shop::Farnell,
        order: first(&["sku"]),
        maker: first(&["brandName", "vendorName"]),
        number: first(&["translatedManufacturerPartNumber", "manufacturerPartNumber"]),
        about: first(&["displayName"]),
        stock: level.map(|l| l.max(0.0) as u64),
        steps,
        currency: currency.to_owned(),
        least: count(&["translatedMinimumOrderQuality", "translatedMinimumOrderQuantity"]),
        multiple: count(&["orderMultiples"]),
        state,
        asked_for: None,
        seen: now,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// In the form of the examples in Farnell's description of its interface.
    const ANSWER: &str = r#"{"manufacturerPartNumberSearchReturn": {"numberOfResults": 1, "products": [{
        "sku": "1360825", "displayName": "SCHURTER - 0001.1001 - FUSE", "productStatus": "STOCKED",
        "packSize": 1, "unitOfMeasure": "EACH",
        "prices": [{"to": 490, "from": 100, "cost": 0.62}, {"to": 90, "from": 10, "cost": 0.78}],
        "vendorName": "SCHURTER", "brandName": "SCHURTER",
        "translatedManufacturerPartNumber": "0001.1001", "translatedMinimumOrderQuality": 10,
        "stock": {"level": 518, "leastLeadTime": 0, "status": 1}, "releaseStatusCode": 4}]}}"#;

    #[test]
    fn an_answer_is_read() {
        let all = read(ANSWER, "uk.farnell.com", 7).unwrap();
        let o = &all[0];
        assert_eq!((&*o.order, &*o.number, &*o.currency), ("1360825", "0001.1001", "GBP"));
        assert_eq!((o.stock, o.least, o.state, o.seen), (Some(518), 10, State::Made, 7));
        assert_eq!(o.buy(12).unwrap().sum, 12.0 * 0.78);
    }

    #[test]
    fn an_unknown_number_is_no_mistake() {
        let fault = |t: &str| format!(r#"{{"Fault":{{"Detail":{{"searchException":{{"exceptionCode":"200004","exceptionString":"{t}"}}}}}}}}"#);
        assert_eq!(read(&fault("Manufacturer Part Number is not valid"), "", 0), Ok(Vec::new()));
        assert!(read(&fault("Invalid Locale"), "", 0).unwrap_err().contains("Invalid Locale"));
        assert!(read("<html>", "", 0).is_err());
    }

    #[test]
    fn numbers_are_safe_in_an_address() {
        let account = Farnell { key: "k".into(), store: "in.element14.com".into() };
        let a = address(&account, "A&B #1", false);
        assert!(a.contains("manuPartNum%3AA%26B%20%231&storeInfo.id=in.element14.com"), "{a}");
    }
}
