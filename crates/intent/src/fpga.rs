//! Which two pins of an FPGA make a pair, by the names that makers give them. A signal on such a pin can be
//! anything, but one on both of them, with the name of a pair, is quick and wants 100 ohms.

/// Whether two pins are the halves of one pair, such as `IO_L16P_T2_A28_15` and `IO_L16N_T2_A27_15`.
pub fn are_mates(a: &str, b: &str) -> bool {
    let (a, b) = (a.to_uppercase(), b.to_uppercase());
    let (a, b) = (words(&a), words(&b));
    let half = |w: &[&str]| (0..w.len()).find_map(|i| half(w, i));
    let (Some((first, one)), Some((second, other))) = (half(&a), half(&b)) else { return false };
    // Each bank of AMD counts its pairs anew. Its number stands last, or before that of the pad.
    let numbers = |w: &[&str]| w[1..].iter().filter(|w| is_number(w)).map(|w| (*w).to_owned()).collect::<Vec<_>>();
    let (here, there) = (numbers(&a), numbers(&b));
    let is_same_bank = !first.starts_with('L') || here.is_empty() || here.iter().any(|n| there.contains(n));
    first == second && one != other && is_same_bank
}

/// Whether the name tells what a pin of an FPGA could be used for, and not what it is.
pub fn is_pin(name: &str) -> bool {
    let name = name.to_uppercase();
    let words = words(&name);
    name.starts_with("IO_") || (0..words.len()).any(|i| half(&words, i).is_some())
}

fn words(name: &str) -> Vec<&str> {
    name.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect()
}

fn is_number(word: &str) -> bool {
    word.bytes().all(|b| b.is_ascii_digit())
}

/// What both pins of a pair have in common, and which of them this is, if this word of a name tells it.
fn half(words: &[&str], i: usize) -> Option<(String, char)> {
    const SIDES: [&str; 4] = ["IOL", "IOR", "IOT", "IOB"];
    let word = words[i];
    let start = word.len() - word.trim_start_matches(|c: char| c.is_ascii_alphabetic()).len();
    let (head, rest) = word.split_at(start);
    let count = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let (number, tail) = rest.split_at(count);
    if number.is_empty() {
        return None;
    }
    let side = tail.chars().next().or(head.chars().next())?;
    let first = words[0];
    let is_sign = matches!(tail, "P" | "N");
    let key = match (head, tail) {
        // AMD: `IO_L16P_T2_A28_15`, and `IP_L21P_3` for pins that only listen.
        ("L", _) if is_sign && matches!(first, "IO" | "IP") => word[..word.len() - 1].to_owned(),
        // Lattice: `PL11A` goes with `PL11B`, and `PL11C` with `PL11D`.
        ("PL" | "PR" | "PT" | "PB", "A" | "B") => format!("{head}{number}A"),
        ("PL" | "PR" | "PT" | "PB", "C" | "D") => format!("{head}{number}C"),
        // Gowin: `IOT12A`. iCE40: `IOL_12B`.
        (_, "A" | "B") if SIDES.contains(&head) => format!("{head}{number}"),
        ("", "A" | "B") if i == 1 && SIDES.contains(&first) => format!("{first}{number}"),
        // GateMate: `IO_EA_A4`.
        ("A" | "B", "") if i == 2 && first == "IO" && matches!(words[1], "EA" | "EB" | "NA" | "NB" | "SA" | "SB" | "WA" | "WB" | "WC") => {
            format!("{}{number}", words[1])
        }
        // Efinix: `GPIOB_RXN00`.
        ("RXP" | "RXN" | "TXP" | "TXN" | "CLKP" | "CLKN", "") if first.starts_with("GPIO") => {
            return Some((format!("{first}{}{number}", &head[..head.len() - 1]), head.chars().last()?));
        }
        // Microchip: `MSIO159PB8`, `IO86NDB1`.
        ("MSIO" | "MSIOD" | "DDRIO" | "HSIO" | "GPIO" | "IO", _) if matches!(side, 'P' | 'N') && tail.contains('B') => {
            format!("{head}{number}{}", &tail[1..])
        }
        // Intel: `DIFFIO_RX_B1P`.
        _ if is_sign && words.iter().any(|w| w.starts_with("DIFF")) => word[..word.len() - 1].to_owned(),
        _ => return None,
    };
    Some((key, side))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halves_of_pairs() {
        for (a, b) in [
            ("IO_L16P_T2_A28_15", "IO_L16N_T2_A27_15"),
            // KiCad writes the number of the pad behind it.
            ("IO_L9P_T1_DQS_AD11P_15_J15", "IO_L9N_T1_DQS_AD11N_15_J16"),
            ("IP_L21P_3", "IP_L21N_3"),
            ("PL29C", "PL29D"),
            ("PT13A", "PT13B"),
            ("IOL_12A", "IOL_12B"),
            ("IOB_43a", "IOB_43b"),
            ("IOT12A/GCLKT_0", "IOT12B/GCLKC_0"),
            ("IO_EA_A4", "IO_EA_B4"),
            ("GPIOB_RXP00_36", "GPIOB_RXN00_37"),
            ("MSIO208PB5/CCC_SW1_CLKI3", "MSIO208NB5"),
            ("GDC0/IO86NDB1", "GDC1/IO86PDB1"),
            ("DIFFIO_RX_B1p", "DIFFIO_RX_B1n"),
        ] {
            assert!(are_mates(a, b) && are_mates(b, a) && is_pin(a), "{a} {b}");
        }
        for (a, b) in [
            ("IO_L16P_T2_A28_15", "IO_L16N_T2_A27_14"),
            ("IO_L16P_T2_A28_15", "IO_L17N_T2_A27_15"),
            ("IO_L16P_T2_A28_15", "IO_L16P_T2_A28_15"),
            ("PL29B", "PL29C"),
            ("D1A_P", "D1A_N"),
            ("A4", "B4"),
            ("PA4", "PB4"),
        ] {
            assert!(!are_mates(a, b), "{a} {b}");
        }
        for other in ["DQ3", "D1A_P", "PB12", "GPIO12", "TXP0", "PA1"] {
            assert!(!is_pin(other), "{other}");
        }
    }
}
