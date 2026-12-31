//! What the name of a net says about its job, as far as two boards can disagree about it.

/// The job of a line on a bus that everybody knows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Job {
    Sda,
    Scl,
    Mosi,
    Miso,
    Sck,
    /// The board says it sends here, or that it listens. Which one it is may be meant from the other side.
    Tx,
    Rx,
    Swdio,
    Swclk,
    CanHigh,
    CanLow,
    Positive,
    Negative,
}

fn words(name: &str) -> impl Iterator<Item = &str> {
    name.split(|c: char| !c.is_ascii_alphanumeric() && c != '+' && c != '-').filter(|w| !w.is_empty())
}

fn job_of_word(word: &str) -> Option<Job> {
    let bare = word.trim_matches(|c: char| c.is_ascii_digit());
    Some(match bare {
        "SDA" => Job::Sda,
        "SCL" => Job::Scl,
        "MOSI" | "COPI" | "PICO" => Job::Mosi,
        "MISO" | "CIPO" | "POCI" => Job::Miso,
        "SCK" | "SCLK" => Job::Sck,
        "TX" | "TXD" => Job::Tx,
        "RX" | "RXD" => Job::Rx,
        "SWDIO" => Job::Swdio,
        "SWCLK" | "SWDCLK" => Job::Swclk,
        "CANH" => Job::CanHigh,
        "CANL" => Job::CanLow,
        "DP" | "D+" | "USBDP" => Job::Positive,
        "DM" | "DN" | "D-" | "USBDM" => Job::Negative,
        _ => return None,
    })
}

/// Goes by a name in capitals, without its sheets.
pub fn job(name: &str) -> Option<Job> {
    let mut all = words(name).filter_map(job_of_word);
    let first = all.next()?;
    // `TX_RX_SEL` is neither.
    all.all(|j| j == first).then_some(first)
}

/// Whether a name is only `TX` or `RX`, with nothing that says whose.
pub fn is_bare(name: &str) -> bool {
    words(name).count() == 1
}

/// What a line is called on the board that it goes to. `TX` of one is `RX` of the other; a name that says whose line it
/// is stays.
pub fn at_other_end(name: &str) -> String {
    let (from, to) = match job(&name.to_uppercase()) {
        Some(Job::Tx) if is_bare(name) => ("TX", "RX"),
        Some(Job::Rx) if is_bare(name) => ("RX", "TX"),
        _ => return name.to_owned(),
    };
    name.replace(from, to).replace(&from.to_lowercase(), &to.to_lowercase())
}

/// Letters and digits only, and `3V3` for all ways to write it: `+3.3V` and `3V3` are the same.
pub fn plain(name: &str) -> String {
    let sign = |c: char| match c {
        '+' if name.ends_with('+') => Some('P'),
        '-' if name.ends_with('-') => Some('N'),
        c if c.is_ascii_alphanumeric() => Some(c),
        _ => None,
    };
    name.chars().filter_map(sign).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jobs() {
        for (name, want) in [
            ("SDA", Some(Job::Sda)),
            ("I2C1_SCL", Some(Job::Scl)),
            ("SDA1", Some(Job::Sda)),
            ("UART_TXD", Some(Job::Tx)),
            ("TX_RX_SEL", None),
            ("USB_D+", Some(Job::Positive)),
            ("MISOLATED", None),
            ("RESET", None),
        ] {
            assert_eq!(job(name), want, "{name}");
        }
        assert_eq!([at_other_end("TX1"), at_other_end("GPS_TX"), at_other_end("rxd")], ["RX1", "GPS_TX", "txd"]);
        assert!(is_bare("TX1") && !is_bare("GPS_TX"));
        assert_ne!(plain("D+"), plain("D-"));
        assert_eq!(plain("SPI_CLK"), plain("SPI-CLK"));
    }
}
