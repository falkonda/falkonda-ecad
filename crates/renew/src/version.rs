use std::fmt;

/// Such as 0.2.0. Later ones are larger.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Version([u32; 3]);

impl Version {
    /// Takes the names of tags too, such as `v0.2.0`. Only whole versions: those with a word at the
    /// end are for trying things out.
    pub fn parse(text: &str) -> Option<Version> {
        let mut parts = text.trim().trim_start_matches('v').split('.');
        let mut number = || {
            let part = parts.next().filter(|p| p.bytes().all(|b| b.is_ascii_digit()))?;
            part.parse().ok()
        };
        let version = Version([number()?, number()?, number()?]);
        parts.next().is_none().then_some(version)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c] = self.0;
        write!(f, "{a}.{b}.{c}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn later_versions_are_larger() {
        let v = |t| Version::parse(t).unwrap();
        assert!(v("v0.10.0") > v("0.9.12") && v("1.0.0") > v("0.99.99"));
        assert_eq!(v("v0.2.0").to_string(), "0.2.0");
        for wrong in ["", "1.2", "1.2.3.4", "1.2.3-beta", "1.2.+3", "1.2.", "new"] {
            assert_eq!(Version::parse(wrong), None, "{wrong}");
        }
    }
}
