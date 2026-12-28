//! TME, by the second version of its interface for programs. Its rules give everyone with an account a
//! free licence for programs on their own computer, for personal use, with the line [`CREDIT`] beside
//! the prices. Read at developers.tme.eu (terms of 1 July 2026) on 28 December 2026.

use crate::offer::{Offer, Shop, State, Step, escaped};
use serde_json::Value;

/// TME asks for these words wherever its prices are shown.
pub const CREDIT: &str = "Data powered by TME.eu Data – no guarantee of data accuracy";

pub const SIGN_IN: &str = "https://api.tme.eu/auth/token";
/// So many numbers fit into one question.
pub const MOST: usize = 50;

/// Which parts have these numbers of makers, or these of TME.
pub fn parts_address(numbers: &[&str], is_own: bool, country: &str) -> String {
    let name = if is_own { "symbols" } else { "mpns" };
    let all = numbers.iter().map(|n| format!("&{name}%5B%5D={}", escaped(n)));
    format!("https://api.tme.eu/products?country={}{}", escaped(country), all.collect::<String>())
}

/// The prices and the stock of these parts.
pub fn prices_address(symbols: &[&str], country: &str, currency: &str) -> String {
    let all = symbols.iter().map(|n| format!("&symbols%5B%5D={}", escaped(n)));
    let money = if currency.is_empty() { String::new() } else { format!("&currency={}", escaped(currency)) };
    format!(
        "https://api.tme.eu/products/data?country={}{money}&scope%5B%5D=prices&scope%5B%5D=stock{}",
        escaped(country),
        all.collect::<String>()
    )
}

fn elements(json: &str) -> Result<Vec<Value>, String> {
    let all: Value = serde_json::from_str(json).map_err(|e| format!("TME's answer can't be read: {e}"))?;
    match all.pointer("/data/elements").and_then(Value::as_array) {
        Some(e) => Ok(e.clone()),
        None => {
            let why = ["message", "ErrorMessage", "error_description"].iter().find_map(|n| all[*n].as_str());
            Err(format!("TME says: {}", why.unwrap_or("nothing that can be read")))
        }
    }
}

/// The word that opens the rest, from the answer to signing in.
pub fn read_pass(json: &str) -> Result<String, String> {
    let all: Value = serde_json::from_str(json).map_err(|e| format!("TME's answer can't be read: {e}"))?;
    let pass = all["access_token"].as_str().map(str::to_owned);
    pass.ok_or_else(|| "TME did not let you in. Look at the token and the secret".to_owned())
}

/// The parts, still without prices.
pub fn read_parts(json: &str, now: u64) -> Result<Vec<Offer>, String> {
    let part = |p: &Value| {
        let text = |v: &Value| v.as_str().unwrap_or_default().trim().to_owned();
        let count = |v: &Value| v.as_f64().filter(|n| *n >= 1.0).unwrap_or(1.0) as u64;
        let states = p["product_status"].as_array().into_iter().flatten();
        let states: Vec<State> = states.filter_map(|s| s.as_str()).map(State::read).collect();
        let state = [State::Gone, State::Ending, State::Made].into_iter().find(|s| states.contains(s));
        Offer {
            shop: Shop::Tme,
            order: text(&p["symbol"]),
            maker: text(&p["manufacturer"]["name"]),
            number: text(&p["manufacturer_symbols"][0]),
            about: text(&p["description"]),
            least: count(&p["minimal_amount"]),
            multiple: count(&p["multiples"]),
            state: state.unwrap_or_default(),
            seen: now,
            ..Offer::default()
        }
    };
    Ok(elements(json)?.iter().map(part).filter(|o| !o.order.is_empty()).collect())
}

/// Puts the prices and the stock to the parts.
pub fn add_prices(offers: &mut [Offer], json: &str) -> Result<(), String> {
    for p in elements(json)? {
        let Some(o) = offers.iter_mut().find(|o| p["symbol"].as_str() == Some(&*o.order)) else { continue };
        o.stock = p["stock_quantity"].as_f64().map(|n| n.max(0.0) as u64);
        let steps = p["prices"]["elements"].as_array().into_iter().flatten();
        let step = |s: &Value| Some(Step { from: s["amount"].as_f64()?.max(1.0) as u64, each: s["price"].as_f64()? });
        o.steps = steps.filter_map(step).filter(|s| s.each > 0.0).collect();
        o.steps.sort_by_key(|s| s.from);
        p["prices"]["currency"].as_str().unwrap_or_default().clone_into(&mut o.currency);
        // Prices with tax can't stand beside those without.
        if p["prices"]["type"] == "GROSS" {
            let rate = &p["prices"]["tax"]["rate"];
            let rate = rate.as_f64().or_else(|| rate.as_str()?.parse().ok()).unwrap_or(0.0);
            o.steps.iter_mut().for_each(|s| s.each /= 1.0 + rate / 100.0);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// In the form of the examples in TME's description of its interface.
    #[test]
    fn answers_are_read() {
        let parts = r#"{"status":"OK","data":{"elements":[{"symbol":"02KR-6H-P","product_status":["AVAILABLE_WHILE_STOCKS_LAST"],
            "manufacturer_symbols":["02KR-6H-P"],"manufacturer":{"id":1,"name":"JST"},"description":"Plug","multiples":5,"minimal_amount":10}]}}"#;
        let prices = r#"{"status":"OK","data":{"elements":[{"stock_quantity":647,"symbol":"02KR-6H-P","unit":{"id":"ST"},
            "prices":{"elements":[{"amount":2000,"price":0.615,"special":false},{"amount":1,"price":1.23,"special":false}],
            "tax":{"type":"VAT","rate":"23"},"currency":"PLN","type":"GROSS"},"deliveries":null}]}}"#;
        let mut all = read_parts(parts, 3).unwrap();
        add_prices(&mut all, prices).unwrap();
        let o = &all[0];
        assert_eq!((&*o.maker, o.stock, o.multiple, o.least, &*o.currency), ("JST", Some(647), 5, 10, "PLN"));
        assert!((o.buy(1).unwrap().each - 1.0).abs() < 1e-9, "without tax");
        assert_eq!(o.state, State::Unknown);
    }

    #[test]
    fn mistakes_are_told() {
        assert!(read_pass(r#"{"error":"invalid_client"}"#).unwrap_err().contains("token"));
        assert_eq!(read_pass(r#"{"access_token":"x","expires_in":300}"#).unwrap(), "x");
        assert!(read_parts(r#"{"message":"Too many"}"#, 0).unwrap_err().contains("Too many"));
    }

    #[test]
    fn many_go_into_one_question() {
        assert_eq!(
            parts_address(&["A/1", "B"], false, "PL"),
            "https://api.tme.eu/products?country=PL&mpns%5B%5D=A%2F1&mpns%5B%5D=B"
        );
    }
}
