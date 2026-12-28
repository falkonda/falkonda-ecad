//! Asks the shops that the user has an account at. Only the order numbers go there, never the design,
//! its name or how many boards are made. It happens when a person asks for it, not by itself.

use crate::{Accounts, Memory, Need, Shop};

/// The numbers to ask a shop about: the maker's, or the shop's own where the design names it.
pub fn questions(needs: &[Need], shop: &Shop, memory: &Memory) -> (Vec<String>, Vec<String>) {
    let (mut numbers, mut own) = (Vec::new(), Vec::new());
    for need in needs {
        let order = need.orders.iter().find(|o| o.0 == *shop);
        let (list, number) = match (order, &need.number) {
            (Some((_, n)), _) => (&mut own, n),
            (None, Some(n)) => (&mut numbers, n),
            (None, None) => continue,
        };
        if !memory.knows(shop, number) && !list.contains(number) {
            list.push(number.clone());
        }
    }
    (numbers, own)
}

/// Whether anything would be asked.
pub fn is_needed(needs: &[Need], accounts: &Accounts, memory: &Memory) -> bool {
    let is_open = |s: &Shop| {
        let (a, b) = questions(needs, s, memory);
        a.len() + b.len() > 0
    };
    accounts.shops().iter().any(is_open)
}

#[cfg(feature = "net")]
pub use net::{ask, try_out};

#[cfg(feature = "net")]
mod net {
    use super::questions;
    use crate::accounts::{Farnell, Tme};
    use crate::memory::now;
    use crate::{Accounts, Memory, Need, Offer, Shop, farnell, tme};
    use std::time::Duration;

    /// Between two questions, so that no shop has to complain.
    const PAUSE: Duration = Duration::from_millis(520);
    const LONGEST: u64 = 1 << 23;

    fn agent() -> ureq::Agent {
        use ureq::tls::{RootCerts, TlsConfig};
        let tls = TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build();
        let config = ureq::Agent::config_builder();
        config
            .timeout_global(Some(Duration::from_secs(20)))
            .https_only(true)
            .http_status_as_error(false)
            .tls_config(tls)
            .build()
            .into()
    }

    /// The text of an answer, whatever its number. An address can hold the key, so it is never told.
    fn text(answer: Result<ureq::http::Response<ureq::Body>, ureq::Error>, shop: &Shop) -> Result<String, String> {
        let mut answer = answer.map_err(|e| match e {
            ureq::Error::Timeout(_) => format!("{shop} did not answer in time"),
            _ => format!("{shop} could not be reached"),
        })?;
        let status = answer.status().as_u16();
        let body = answer.body_mut().with_config().limit(LONGEST).read_to_string();
        match status {
            401 | 403 => Err(format!("{shop} did not accept the key")),
            429 => Err(format!("{shop} was asked too often. Try again in a while")),
            500.. => Err(format!("{shop} has trouble itself. Try again in a while")),
            _ => body.map_err(|_| format!("{shop} broke off")),
        }
    }

    fn ask_farnell(agent: &ureq::Agent, account: &Farnell, number: &str, is_own: bool) -> Result<Vec<Offer>, String> {
        let address = farnell::address(account, number, is_own);
        // An unknown number comes with 400 or so, and says it in the text.
        farnell::read(&text(agent.get(&address).call(), &Shop::Farnell)?, &account.store, now())
    }

    fn sign_in(agent: &ureq::Agent, account: &Tme) -> Result<String, String> {
        let both = base64(format!("{}:{}", account.token.trim(), account.secret.trim()).as_bytes());
        let post = agent.post(tme::SIGN_IN).header("Authorization", format!("Basic {both}"));
        tme::read_pass(&text(post.send_form([("grant_type", "client_credentials")]), &Shop::Tme)?)
    }

    fn ask_tme(agent: &ureq::Agent, account: &Tme, pass: &str, numbers: &[&str], is_own: bool) -> Result<Vec<Offer>, String> {
        let get = |address: String| {
            let get = agent.get(address).header("Authorization", format!("Bearer {pass}"));
            text(get.header("Accept-Language", "en").call(), &Shop::Tme)
        };
        let mut offers = tme::read_parts(&get(tme::parts_address(numbers, is_own, &account.country))?, now())?;
        let symbols: Vec<String> = offers.iter().map(|o| o.order.clone()).collect();
        for (i, some) in symbols.chunks(tme::MOST).enumerate() {
            if i > 0 {
                std::thread::sleep(PAUSE);
            }
            let some: Vec<&str> = some.iter().map(String::as_str).collect();
            let prices = get(tme::prices_address(&some, &account.country, &account.currency))?;
            tme::add_prices(&mut offers, &prices)?;
        }
        Ok(offers)
    }

    fn base64(bytes: &[u8]) -> String {
        const ALL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for three in bytes.chunks(3) {
            let n = three.iter().fold(0u32, |n, b| n << 8 | u32::from(*b)) << (8 * (3 - three.len()));
            for i in 0..4 {
                let at = (n >> (18 - 6 * i) & 63) as usize;
                out.push(if i <= three.len() { ALL[at] as char } else { '=' });
            }
        }
        out
    }

    /// Asks one question, to see whether an account works.
    pub fn try_out(accounts: &Accounts, shop: &Shop) -> Result<(), String> {
        let agent = agent();
        match (shop, &accounts.farnell, &accounts.tme) {
            (Shop::Farnell, Some(a), _) => ask_farnell(&agent, a, "1N4148", false).map(drop),
            (Shop::Tme, _, Some(a)) => sign_in(&agent, a).map(drop),
            _ => Err(format!("There is no account at {shop} yet")),
        }
    }

    /// Asks each shop about what is not known yet. `heard` gets each answer at once, and says whether to
    /// go on. Gives what went wrong: one shop that fails does not keep the others from answering.
    pub fn ask(
        needs: &[Need],
        accounts: &Accounts,
        memory: &Memory,
        heard: &mut dyn FnMut(&Shop, &str, Vec<Offer>) -> bool,
    ) -> Vec<String> {
        let agent = agent();
        let mut wrong = Vec::new();
        if let Some(account) = &accounts.farnell {
            let (numbers, own) = questions(needs, &Shop::Farnell, memory);
            let all = numbers.iter().map(|n| (n, false)).chain(own.iter().map(|n| (n, true)));
            for (i, (number, is_own)) in all.enumerate() {
                if i > 0 {
                    std::thread::sleep(PAUSE);
                }
                match ask_farnell(&agent, account, number, is_own) {
                    Ok(offers) => {
                        if !heard(&Shop::Farnell, number, offers) {
                            return wrong;
                        }
                    }
                    Err(why) => {
                        wrong.push(why);
                        break;
                    }
                }
            }
        }
        if let Some(account) = &accounts.tme {
            let (numbers, own) = questions(needs, &Shop::Tme, memory);
            let mut ask = || -> Result<bool, String> {
                if numbers.is_empty() && own.is_empty() {
                    return Ok(true);
                }
                let pass = sign_in(&agent, account)?;
                for (list, is_own) in [(&numbers, false), (&own, true)] {
                    for some in list.chunks(tme::MOST) {
                        let words: Vec<&str> = some.iter().map(String::as_str).collect();
                        let offers = ask_tme(&agent, account, &pass, &words, is_own)?;
                        for number in some {
                            let mine = offers.iter().filter(|o| o.is_for(number)).cloned().collect();
                            if !heard(&Shop::Tme, number, mine) {
                                return Ok(false);
                            }
                        }
                        std::thread::sleep(PAUSE);
                    }
                }
                Ok(true)
            };
            if let Err(why) = ask() {
                wrong.push(why);
            }
        }
        wrong
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn base64_is_right() {
            for (a, b) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foobar", "Zm9vYmFy")] {
                assert_eq!(super::base64(a.as_bytes()), b);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_number_is_asked_once() {
        let need = |number: Option<&str>, order: Option<&str>| Need {
            number: number.map(str::to_owned),
            orders: order.map(|o| (Shop::Tme, o.to_owned())).into_iter().collect(),
            ..Need::default()
        };
        let needs = [need(Some("A1"), None), need(Some("A1"), None), need(Some("B1"), Some("T-B")), need(None, None)];
        let mut memory = Memory::default();
        let (numbers, own) = questions(&needs, &Shop::Tme, &memory);
        assert_eq!((numbers, own), (vec!["A1".to_owned()], vec!["T-B".to_owned()]));
        memory.learn(&Shop::Tme, "A1", Vec::new(), 1);
        assert_eq!(questions(&needs, &Shop::Tme, &memory).0.len(), 0, "nothing found is an answer, too");
    }
}
