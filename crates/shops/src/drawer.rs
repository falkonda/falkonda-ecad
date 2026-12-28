//! The parts that a person has at home. They are used up before anything is bought.

use crate::need::Need;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

const FILE: &str = "drawer.json";

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Drawer {
    /// How many there are, by order number, or by value and package where there is none.
    parts: BTreeMap<String, u64>,
    #[serde(skip)]
    folder: Option<PathBuf>,
}

impl Drawer {
    /// The one in this folder. If its file can't be read it is told, as writing would lose it.
    pub fn open(folder: Option<PathBuf>) -> Result<Drawer, String> {
        let mut drawer: Drawer = crate::memory::load(folder.as_deref(), FILE)?;
        drawer.folder = folder;
        Ok(drawer)
    }

    pub fn save(&self) -> std::io::Result<()> {
        crate::memory::store(self.folder.as_deref(), FILE, self)
    }

    fn find(&self, key: &str) -> Option<&String> {
        let plain = crate::plain(key);
        self.parts.keys().find(|k| crate::plain(k) == plain)
    }

    pub fn has(&self, need: &Need) -> u64 {
        self.count(&need.key())
    }

    pub fn count(&self, key: &str) -> u64 {
        self.find(key).map_or(0, |k| self.parts[k])
    }

    pub fn set(&mut self, key: &str, count: u64) {
        let old = self.find(key).cloned();
        if let Some(old) = &old {
            self.parts.remove(old);
        }
        if count > 0 {
            self.parts.insert(old.unwrap_or_else(|| key.trim().to_owned()), count);
        }
    }

    /// Takes the parts of so many boards out, once they are soldered. Gives what was not there, with its number.
    pub fn take(&mut self, needs: &[Need], boards: u64) -> Vec<(String, u64)> {
        let mut missing = Vec::new();
        for need in needs {
            let (key, count) = (need.key(), need.each() * boards);
            let has = self.count(&key);
            self.set(&key, has.saturating_sub(count));
            if has < count {
                missing.push((key, count - has));
            }
        }
        missing
    }

    pub fn all(&self) -> impl Iterator<Item = (&str, u64)> {
        self.parts.iter().map(|(k, n)| (&**k, *n))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_there_is_used_up() {
        let mut drawer = Drawer::default();
        drawer.set("RC0603FR-0710KL", 50);
        let need = Need {
            references: vec!["R1".to_owned(), "R2".to_owned()],
            number: Some("rc0603fr 0710kl".to_owned()),
            ..Need::default()
        };
        assert_eq!(drawer.has(&need), 50);
        assert_eq!(drawer.take(std::slice::from_ref(&need), 20), []);
        assert_eq!(drawer.has(&need), 10);
        assert_eq!(drawer.take(&[need], 6), [("rc0603fr 0710kl".to_owned(), 2)]);
        assert_eq!(drawer.all().count(), 0);
    }
}
