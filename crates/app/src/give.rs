//! Falkonda's collection of parts on GitHub: it is followed in the background, and a person can give
//! an own part to everyone, without knowing Git.

use crate::app::{App, Request};
use crate::theme;
use crate::ui::{Area, Ui, text};
use ecad_collection::{Finding, Gift};
use ecad_library::outside::Outside;
use ecad_library::{Libraries, Places};
use ecad_parts::Store;
use std::path::PathBuf;
use std::sync::mpsc::channel;
use std::time::Duration;

const LINE: f32 = 18.0;
/// How often the collection is asked for new parts.
const OFTEN: Duration = Duration::from_secs(20 * 3600);
/// So many own parts are shown at once.
const ROWS: usize = 6;

/// A part on its way to everyone.
pub(crate) struct Giving {
    pub parts: Vec<String>,
    pub gift: Gift,
    /// What was found about which words. `Err` says what has to be done first.
    found: Option<(Gift, Result<Vec<Finding>, String>)>,
    asking: Option<Gift>,
    pub is_busy: bool,
    pub why: Option<String>,
}

pub(crate) enum Given {
    Checked(Gift, Result<Vec<Finding>, String>),
    /// The zip lies here now, and this page is the form.
    Ready(Result<(PathBuf, String), String>),
}

impl Giving {
    /// What was under way ended without an answer.
    pub fn lose(&mut self, why: String) {
        if let Some(gift) = self.asking.clone() {
            self.take(gift, Err(why.clone()));
        }
        if std::mem::take(&mut self.is_busy) {
            self.why = Some(why);
        }
    }

    pub fn new(store: &Store) -> Giving {
        let parts = store.names();
        let gift = parts.first().map(|p| Gift::of(store, p)).unwrap_or_default();
        Giving { parts, gift, found: None, asking: None, is_busy: false, why: None }
    }

    /// What has to be checked now, once for each state of the words.
    pub fn asks(&mut self) -> Option<Gift> {
        let is_known = self.found.as_ref().is_some_and(|f| f.0 == self.gift);
        if self.parts.is_empty() || is_known || self.asking.is_some() {
            return None;
        }
        self.asking = Some(self.gift.clone());
        self.asking.clone()
    }

    pub fn take(&mut self, gift: Gift, found: Result<Vec<Finding>, String>) {
        (self.found, self.asking) = (Some((gift, found)), None);
    }

    pub fn is_looking(&self) -> bool {
        self.asking.is_some() || self.is_busy
    }

    pub fn wrong(&self) -> Vec<String> {
        match &self.found {
            Some((_, Ok(all))) => all.iter().filter(|f| f.is_bad).map(|f| f.text.clone()).collect(),
            Some((_, Err(why))) => vec![why.clone()],
            None => Vec::new(),
        }
    }

    /// Whether nothing stands in the way.
    pub fn is_good(&self) -> bool {
        let good = |f: &(Gift, Result<Vec<Finding>, String>)| {
            f.0 == self.gift && f.1.as_ref().is_ok_and(|all| all.iter().all(|f| !f.is_bad))
        };
        self.found.as_ref().is_some_and(good) && !self.is_busy
    }

    /// The own parts to choose from. Gives the one that was clicked.
    pub fn list(&self, ui: &mut Ui, rest: &mut Area) -> Option<String> {
        let mut go = None;
        let rows = self.parts.len().min(ROWS) as f32;
        let place = rest.cut_top(rows * 26.0);
        ui.scrolled("parts to give", place, |ui, at| {
            let mut rest = Area { h: 1e6, w: at.w - 8.0, ..at };
            for part in &self.parts {
                if ui.check(&format!("give {part}"), rest.cut_top(26.0), part, *part == self.gift.part) {
                    go = Some(part.clone());
                }
            }
            rest.y - at.y
        });
        go
    }

    /// What was found, the worst first.
    pub fn findings(&self, ui: &mut Ui, rest: &mut Area) {
        let quiet = text(theme::SMALL, theme::QUIET);
        let mut say = |words: &str, style| {
            let h = ui.paragraph(*rest, words, LINE, style);
            rest.cut_top(h + 4.0);
        };
        let warn = text(theme::SMALL, theme::WARNING);
        if let Some(why) = &self.why {
            say(why, warn);
        }
        match &self.found {
            Some((_, Err(why))) => say(why, warn),
            Some((_, Ok(all))) => {
                for f in all {
                    let style = if f.is_bad { warn } else { quiet };
                    let mut words = f.text.clone();
                    if let Some(first) = words.get_mut(0..1) {
                        first.make_ascii_uppercase();
                    }
                    say(&words, style);
                }
                if all.iter().all(|f| !f.is_bad) {
                    say("No mistakes were found. Only you can compare the pins with the data sheet: please do.", quiet);
                }
            }
            None => say("Looking for mistakes…", quiet),
        }
    }
}

/// Checks a part in the background.
pub(crate) fn check(store: &Store, gift: Gift) -> Given {
    // What everybody has. The parts of this computer don't count.
    let known = Libraries::with(&Places { built_in: true, ..Places::default() });
    let found = gift.check(store, &known).map_err(|e| e.to_string());
    Given::Checked(gift, found)
}

/// Writes the zip where downloads are, so that a person finds it for the form.
pub(crate) fn ready(store: &Store, gift: &Gift, folder: Option<PathBuf>) -> Given {
    let folder = folder.unwrap_or_else(|| store.folder().to_owned());
    let name = gift.part.replace(|c: char| !c.is_ascii_alphanumeric() && !"-_.".contains(c), "_");
    let path = folder.join(format!("{name}-for-everyone.zip"));
    let made = gift.zip(store).map_err(|e| e.to_string());
    let made = made.and_then(|zip| std::fs::write(&path, zip).map_err(|e| crate::unread::unwritten(&e)));
    Given::Ready(made.map(|()| (path, gift.page())))
}

impl App {
    /// Asks the collection for new parts, once while the app is open and not every time.
    pub(crate) fn follow_collection(&mut self) {
        if !self.prefs.new_parts || self.has_followed {
            return;
        }
        let (Some(address), Some(store)) = (self.collection.clone(), self.own_parts()) else { return };
        self.has_followed = true;
        let (send, news) = channel();
        let wake = self.wake.clone();
        self.following = Some(news);
        // It waits for the network, so it takes no place from those who work.
        std::thread::spawn(move || {
            // Without a network everything goes on as before, so there is nothing to tell.
            let has_new = Outside::in_own(store.folder()).follow(&address, OFTEN).unwrap_or(false);
            if send.send(has_new).is_ok() {
                wake();
            }
        });
    }

    /// Whether the collection is being asked.
    pub fn is_following(&self) -> bool {
        self.following.is_some()
    }

    /// Reads the libraries again when new parts came.
    pub(crate) fn hear_collection(&mut self) {
        let Some(news) = &self.following else { return };
        let has_new = match news.try_recv() {
            Ok(has_new) => has_new,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => false,
        };
        self.following = None;
        if has_new {
            self.shelves.renew(self.own_parts.as_deref(), &self.compute, &self.wake);
            self.read_packs();
        }
    }

    /// Takes the collection away for good, as somebody removed it among the packs.
    pub(crate) fn leave_collection(&mut self, folder: &Outside) -> bool {
        let Some(address) = &self.collection else { return false };
        if folder.unfollow(address).is_err() {
            return false;
        }
        (self.prefs.new_parts, self.has_followed) = (false, false);
        self.requests.push(Request::Prefs);
        self.tell("Falkonda’s collection is gone. The preferences bring it back".to_owned(), false);
        true
    }

    /// Tells where the zip is, and opens the form.
    pub(crate) fn open_form(&mut self, zip: &std::path::Path, page: String) {
        let name = zip.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let folder = zip.parent().and_then(|f| f.file_name()).unwrap_or_default().to_string_lossy().into_owned();
        self.requests.push(Request::Show(page.into()));
        self.tell(format!("Drop {name} from your folder {folder} on the page that opens"), false);
    }
}
