//! Whether two packages go on the same pads, by the names of their footprints.

/// What a name such as `SOIC-8-1EP_3.9x4.9mm_P1.27mm_EP2.4x3.1mm` says.
#[derive(Debug, PartialEq)]
struct Package {
    /// `SOIC-8`, in capitals and without `-1EP`.
    family: String,
    body: Option<[f64; 2]>,
    pitch: Option<f64>,
    has_pad_below: bool,
}

fn size(word: &str) -> Option<[f64; 2]> {
    let (a, b) = word.trim_end_matches("mm").split_once('x')?;
    Some([a.parse().ok()?, b.parse().ok()?])
}

fn read(id: &str) -> Package {
    let name = id.split_once(':').map_or(id, |(_, name)| name);
    // `D_SOD-323` is a diode in a SOD-323.
    let name = name.strip_prefix("D_").or(name.strip_prefix("LED_")).unwrap_or(name);
    let mut words = name.split('_');
    let family = words.next().unwrap_or_default().to_uppercase();
    let mut out = Package {
        has_pad_below: family.ends_with("-1EP"),
        family: family.trim_end_matches("-1EP").to_owned(),
        body: None,
        pitch: None,
    };
    for word in words {
        if let Some(rest) = word.strip_prefix("EP") {
            out.has_pad_below |= size(rest).is_some();
        } else if let Some(rest) = word.strip_prefix('P') {
            out.pitch = out.pitch.or(rest.trim_end_matches("mm").parse().ok());
        } else {
            out.body = out.body.or(size(word));
        }
    }
    out
}

/// Many names stand for the same shape of the leads.
fn legs(family: &str) -> &str {
    let name = family.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end_matches('-');
    match name {
        "SO" | "SOP" | "SOIC" | "SSOP" | "TSSOP" | "MSOP" | "VSSOP" | "HTSSOP" | "HSOP" | "QSOP" | "HSOIC" => "wings",
        "DFN" | "SON" | "WSON" | "VSON" | "USON" | "UDFN" | "TDFN" | "WDFN" | "VDFN" | "HVSON" | "LFCSP" | "X2SON" => "two rows below",
        "QFN" | "VQFN" | "WQFN" | "TQFN" | "UQFN" | "HVQFN" | "UFQFPN" => "four rows below",
        "LQFP" | "TQFP" | "QFP" | "HTQFP" => "four rows of wings",
        _ => name,
    }
}

/// The number of leads: the last one in `SOT-23-5` and `SOIC-8`.
fn count(family: &str) -> Option<u32> {
    family.rsplit('-').next()?.parse().ok()
}

/// `SOT-23` and `SOT-23-3`, `TSOT-23-5` and `SOT-23-5` have the same pads.
fn small(family: &str) -> Option<String> {
    let name = family.strip_prefix("TSOT").map_or(family.to_owned(), |rest| format!("SOT{rest}"));
    let known = ["SOT-", "SC-", "TO-", "SOD-", "DO-", "SMA", "SMB", "SMC", "MINIMELF", "MELF", "MICROMELF"];
    let is_known = known.iter().any(|k| name.starts_with(k));
    let name = match &*name {
        "SOT-23-3" => "SOT-23".to_owned(),
        "SOT-223-3" => "SOT-223".to_owned(),
        _ => name,
    };
    is_known.then_some(name)
}

/// Whether a part in the package `b` goes on the pads for `a`.
pub fn is_same(a: &str, b: &str) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    let name = |id: &str| id.split_once(':').map_or(id, |(_, name)| name).to_owned();
    if name(a) == name(b) {
        return true;
    }
    let (a, b) = (read(a), read(b));
    if a.has_pad_below != b.has_pad_below {
        return false;
    }
    // Through a hole, standing or lying down is a matter of taste.
    if let (Some(x), Some(y)) = (small(&a.family), small(&b.family)) {
        return x == y && a.pitch.zip(b.pitch).is_none_or(|(p, q)| (p - q).abs() < 0.03);
    }
    let near = |x: f64, y: f64, by: f64| (x - y).abs() <= by;
    let has_body = a.body.zip(b.body).is_some_and(|(x, y)| {
        // Sheets give both sides in any order.
        let sorted = |s: [f64; 2]| [s[0].min(s[1]), s[0].max(s[1])];
        let (x, y) = (sorted(x), sorted(y));
        near(x[0], y[0], 0.11) && near(x[1], y[1], 0.11)
    });
    has_body
        && a.pitch.zip(b.pitch).is_some_and(|(p, q)| near(p, q, 0.01))
        && legs(&a.family) == legs(&b.family)
        && count(&a.family) == count(&b.family)
}

#[cfg(test)]
mod tests {
    use super::is_same;

    #[test]
    fn names_of_the_same_pads() {
        for (a, b, is) in [
            ("Package_SO:SOIC-8_3.9x4.9mm_P1.27mm", "Sheet_Packages:SOP-8_3.9x4.9mm_P1.27mm_4", true),
            ("Package_SO:SOIC-8_3.9x4.9mm_P1.27mm", "Package_SO:SOIC-8_5.3x5.3mm_P1.27mm", false),
            ("Package_SO:SOIC-8_3.9x4.9mm_P1.27mm", "Package_SO:SOIC-8-1EP_3.9x4.9mm_P1.27mm_EP2.4x3mm", false),
            ("Package_TO_SOT_SMD:SOT-23", "Package_TO_SOT_SMD:SOT-23-3", true),
            ("Package_TO_SOT_SMD:SOT-23", "Package_TO_SOT_SMD:SOT-23-5", false),
            ("Package_TO_SOT_SMD:SOT-23-5", "Sheet_Packages:SOT-23-5_1.6x2.9mm_P0.95mm_2", true),
            ("Package_TO_SOT_SMD:SOT-223-3_TabPin2", "Package_TO_SOT_SMD:SOT-223", true),
            ("Package_SO:MSOP-8_3x3mm_P0.65mm", "Package_SON:WSON-8_3x3mm_P0.65mm", false),
            ("Package_QFP:LQFP-48_7x7mm_P0.5mm", "Package_DFN_QFN:QFN-48_7x7mm_P0.5mm", false),
            ("Diode_SMD:D_SOD-323", "Diode_SMD:D_SOD-123", false),
            ("Diode_THT:D_DO-35_SOD27_P7.62mm_Horizontal", "Diode_THT:D_DO-35_SOD27_P10.16mm_Horizontal", false),
            ("", "", false),
        ] {
            assert_eq!(is_same(a, b), is, "{a} {b}");
        }
    }
}
