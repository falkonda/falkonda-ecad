//! Titles that name a whole family of parts: `MCP3004/3008`, `STM32F103x8`, `SAM D21/DA1 Family`.
//! A person needs the names that one can order, and which of them a drawing is about.

use crate::Page;

/// Beginnings of names with small letters in them.
const MIXED: [&str; 8] = ["VIPer", "ATmega", "ATtiny", "ATxmega", "nRF", "dsPIC", "ATSAM", "AVR"];

/// Whether a name with small letters is one of the known kinds.
pub fn is_mixed(word: &str) -> bool {
    let Some(rest) = MIXED.iter().find_map(|m| word.strip_prefix(m)) else { return false };
    rest.starts_with(|c: char| c.is_ascii_digit())
        && rest.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-')
}

/// `MCP3004/3008` and `MCP73831/2` are two each, `ATmega48A/PA/328/P` are four. `None` if the word
/// is no such list.
pub fn spread(word: &str) -> Option<Vec<String>> {
    let mut pieces = word.split('/');
    let first = pieces.next()?;
    let more: Vec<&str> = pieces.collect();
    if more.is_empty() || more.iter().any(|m| m.is_empty()) {
        return None;
    }
    let is_digits = |t: &str| t.bytes().all(|b| b.is_ascii_digit());
    let is_capital = |t: &str| t.bytes().all(|b| b.is_ascii_uppercase());
    if is_mixed(first) {
        let stem = MIXED.iter().find(|m| first.starts_with(*m))?;
        let number = |t: &str| t.chars().take_while(char::is_ascii_digit).collect::<String>();
        let mut last = number(&first[stem.len()..]);
        let mut out = vec![first.to_owned()];
        for m in more {
            let digits = number(m);
            if !is_capital(&m[digits.len()..]) {
                return None;
            }
            if digits.is_empty() {
                out.push(format!("{stem}{last}{m}"));
            } else {
                last = digits;
                out.push(format!("{stem}{m}"));
            }
        }
        return Some(out);
    }
    let digits = first.len() - first.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    let letters = first.bytes().take_while(u8::is_ascii_uppercase).count();
    // `RL78/13` is no list, as the shorter number would leave no more of the first one than that.
    let is_list = letters > 1
        && digits > 3
        && more.iter().all(|m| is_digits(m) && (m.len() == 1 || m.len() == digits));
    is_list.then(|| {
        let all = more.iter().map(|m| format!("{}{m}", &first[..first.len() - m.len()]));
        std::iter::once(first.to_owned()).chain(all).collect()
    })
}

/// Names of a family with places left open, such as `STM32F103x8` or `SAMD21GxxA`.
fn patterns(text: &str) -> Vec<String> {
    let text = text.replace("SAM ", "SAM");
    let mut out: Vec<String> = Vec::new();
    let mut stem = String::new();
    for word in text.split(|c: char| c.is_whitespace() || ",;()".contains(c)) {
        for (i, piece) in word.split('/').enumerate() {
            let is_letters = !piece.is_empty()
                && piece.len() < 3
                && piece.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
            let is_family = ["STM32", "STM8", "SAM", "ATSAM"].iter().any(|s| piece.starts_with(s));
            let one = if is_family && piece.bytes().any(|b| b.is_ascii_digit()) {
                piece.strip_prefix("AT").unwrap_or(piece).to_owned()
            } else if i > 0 && is_letters && stem.contains('x') {
                // The last letters after the open place: `xI/G`, `GxxA/B/D`.
                let at = stem.rfind('x').map_or(stem.len(), |a| a + 1);
                format!("{}{piece}", &stem[..at])
            } else if i > 0
                && let Some(end) = piece.strip_prefix('x')
                && let Some((stem, last)) = stem.rsplit_once('x')
                && end.len() == last.len()
            {
                // `x6/x8/xB`
                format!("{stem}{piece}")
            } else if i > 0 && piece.starts_with("DA") && stem.starts_with("SAMD") {
                format!("SAM{piece}")
            } else {
                continue;
            };
            stem.clone_from(&one);
            if !out.contains(&one) {
                out.push(one);
            }
        }
    }
    out
}

/// Whether a product is one of a pattern. An open place is one letter or digit.
fn is_one_of(product: &str, pattern: &str) -> bool {
    let product = product.strip_prefix("AT").unwrap_or(product);
    product.len() == pattern.len()
        && product.bytes().zip(pattern.bytes()).all(|(a, b)| a == b || b == b'x' && a != b'x')
}

/// What stands largest at the top of the first page.
fn title(pages: &[Page]) -> String {
    let Some(page) = pages.first() else { return String::new() };
    let top = page.words.iter().filter(|w| w.turns == 0 && w.base < page.size.1 * 0.25);
    let top: Vec<&str> = top.filter(|w| w.size > 9.0).map(|w| w.text.as_str()).collect();
    top.join(" ")
}

/// All products of a family of processors, as the sheet lists them somewhere.
pub fn products(pages: &[Page]) -> Vec<String> {
    let all = patterns(&title(pages));
    if all.is_empty() {
        return Vec::new();
    }
    let is_product = |w: &str| {
        let bare = w.strip_prefix("AT").unwrap_or(w);
        all.iter().any(|p| {
            if p.contains('x') {
                return is_one_of(w, p);
            }
            // `SAMD21` and then `G18A`.
            let Some(rest) = bare.strip_prefix(p.as_str()) else { return false };
            let b = rest.as_bytes();
            w.starts_with("AT")
                && (4..6).contains(&b.len())
                && b[0].is_ascii_uppercase()
                && b[1..3].iter().all(u8::is_ascii_digit)
                && b[3..].iter().all(u8::is_ascii_uppercase)
        })
    };
    let mut out: Vec<String> = Vec::new();
    for w in pages.iter().flat_map(|p| &p.words) {
        for w in w.text.split(|c: char| !c.is_ascii_alphanumeric()) {
            if !w.contains('x') && is_product(w) && !out.iter().any(|o| o == w) {
                out.push(w.to_owned());
            }
        }
    }
    out.sort();
    out
}

/// How many pins a processor of ST has, by the letter after its number: `C` of `STM32F103C8`. Some
/// letters have a few more as balls.
pub fn pins_by_name(product: &str) -> Option<&'static [usize]> {
    let rest = product.strip_prefix("STM32")?;
    let letter = rest.chars().nth(4)?;
    Some(match letter {
        'F' => &[20],
        'G' => &[28],
        'K' => &[32],
        'T' => &[36],
        'C' => &[48, 49],
        'R' => &[64],
        'M' => &[80, 81],
        'V' => &[100],
        'Q' => &[132],
        'Z' => &[144],
        'A' => &[169],
        'I' => &[176, 201],
        'B' => &[208],
        'N' => &[216],
        'X' => &[240, 265],
        _ => return None,
    })
}

/// Those of these products that a heading such as `SAM D21GxxA/B/D` means.
pub fn meant<'a>(heading: &str, products: &'a [String]) -> Vec<&'a String> {
    let all = patterns(heading);
    let fits = |p: &str, q: &str| {
        // `SAM D21J` is all with this letter.
        let is_begin = q.ends_with(|c: char| c.is_ascii_uppercase())
            && !q.contains('x')
            && p.strip_prefix("AT").unwrap_or(p).starts_with(q);
        q.contains('x') && is_one_of(p, q) || is_begin
    };
    products.iter().filter(|p| all.iter().any(|q| fits(p, q))).collect()
}

/// Whether something on this page says that its drawings show all of these parts: a caption with
/// all names, or `24XX256` for a 24AA256, a 24LC256 and a 24FC256.
pub fn shows_all(page: &Page, names: &[String]) -> bool {
    let is_any = |w: &str| {
        let fits = |n: &String| {
            n.len() == w.len()
                && w.bytes().zip(n.bytes()).all(|(a, b)| a == b || a.eq_ignore_ascii_case(&b'x'))
        };
        w.to_uppercase().contains("XX") && names.iter().all(fits)
    };
    let has_all = |t: &str| {
        let mut said = crate::make::names_in(t);
        said.retain(|s| names.contains(s));
        said.len() == names.len() && names.len() > 1
    };
    // The top of each page has the names as well.
    let is_inside = |w: &&crate::Word| w.base > page.size.1 * 0.08;
    page.words.iter().any(|w| is_any(&w.text))
        || crate::pinout::phrases(page, &[])
            .iter()
            .filter(is_inside)
            .any(|p| p.text.to_lowercase().contains("pin") && has_all(&p.text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_lists_of_names_are_spread() {
        let all = |t: &str| spread(t).unwrap_or_default().join(" ");
        assert_eq!(all("MCP3004/3008"), "MCP3004 MCP3008");
        assert_eq!(all("MCP73831/2"), "MCP73831 MCP73832");
        assert_eq!(
            all("ATmega48A/PA/88A/PA/328/P"),
            "ATmega48A ATmega48PA ATmega88A ATmega88PA ATmega328 ATmega328P"
        );
        assert_eq!(all("RL78/13"), "");
        assert_eq!(all("RL78/G13"), "");
    }

    #[test]
    fn a_heading_names_some_of_a_family() {
        let all = ["ATSAMD21E15BU", "ATSAMD21G18A", "ATSAMD21G17D", "ATSAMDA1G16B"];
        let all = all.map(str::to_owned);
        let meant = |t: &str| meant(t, &all).iter().map(|m| &m[2..]).collect::<Vec<_>>().join(" ");
        assert_eq!(meant("SAM D21GxxA/B and SAM DA1GxxA/B"), "SAMD21G18A SAMDA1G16B");
        assert_eq!(meant("SAM D21ExxBU"), "SAMD21E15BU");
        assert_eq!(meant("SAM D21G and SAM DA1J"), "SAMD21G18A SAMD21G17D");
        assert_eq!(patterns("STM32H743xI/G"), ["STM32H743xI", "STM32H743xG"]);
    }

    #[test]
    fn the_letter_tells_the_pins() {
        assert_eq!(pins_by_name("STM32F103C8"), Some(&[48, 49][..]));
        assert_eq!(pins_by_name("STM32G431KB"), Some(&[32][..]));
    }
}
