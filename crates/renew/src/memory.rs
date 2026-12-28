//! What is remembered between two starts, one thing on each line.

use crate::Version;
use std::path::Path;

#[derive(Clone, PartialEq, Default, Debug)]
pub struct Memory {
    /// When GitHub was last asked, in seconds since 1970.
    pub looked: u64,
    /// This one was put in place last.
    pub installed: Option<Version>,
    /// This one was just installed and has not shown yet that it works.
    pub proving: Option<Version>,
    /// This one did not work here. It is not taken again without being asked for.
    pub failed: Option<Version>,
    /// The person knows about that.
    pub told: bool,
}

const FILE: &str = "renewal";

impl Memory {
    pub fn read(home: &Path) -> Memory {
        let text = std::fs::read_to_string(home.join(FILE)).unwrap_or_default();
        let mut m = Memory::default();
        for line in text.lines() {
            match line.split_once(' ').unwrap_or((line, "")) {
                ("looked", t) => m.looked = t.parse().unwrap_or(0),
                ("installed", v) => m.installed = Version::parse(v),
                ("proving", v) => m.proving = Version::parse(v),
                ("failed", v) => m.failed = Version::parse(v),
                ("told", _) => m.told = true,
                _ => {}
            }
        }
        m
    }

    /// Changes it. Several windows may do so, each for a moment only.
    pub fn change(home: &Path, how: impl FnOnce(&mut Memory)) -> std::io::Result<()> {
        let mut m = Memory::read(home);
        how(&mut m);
        let mut text = format!("looked {}\n", m.looked);
        for (name, v) in [("installed", m.installed), ("proving", m.proving), ("failed", m.failed)] {
            if let Some(v) = v {
                text += &format!("{name} {v}\n");
            }
        }
        if m.told {
            text += "told\n";
        }
        let new = home.join(format!("{FILE}.{}", std::process::id()));
        std::fs::write(&new, text)?;
        std::fs::rename(new, home.join(FILE))
    }
}
