//! Two people changed the same file: both changes in one file, by what the file says and not by its lines.
//!
//! A part, a track or a value is known by its id or name. What only one of the two changed is taken over. Where both
//! changed the same thing in another way one of them wins, and that is told. The result can always be opened.

mod settings;
mod tree;

use ecad_sexpr::Doc;

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Winner {
    #[default]
    Mine,
    Theirs,
}

/// Something that both changed, each in another way.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Clash {
    /// What it is about, such as `R5: Value`.
    pub what: String,
    pub mine: String,
    pub theirs: String,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Merged {
    pub text: String,
    pub clashes: Vec<Clash>,
    /// Both sides brought something, so that nobody has seen the whole yet.
    pub is_mixed: bool,
    /// Names that two parts have now, because each side gave it to a new part.
    pub twice: Vec<String>,
}

/// Merges the texts of a file. An empty `base` means that both made the file. `name` tells what kind of file it is.
pub fn merge(name: &str, base: &str, mine: &str, theirs: &str, winner: Winner) -> Result<Merged, String> {
    let whole = |text: &str| Merged { text: text.to_owned(), clashes: Vec::new(), is_mixed: false, twice: Vec::new() };
    if mine == theirs || base == theirs {
        return Ok(whole(mine));
    }
    if base == mine {
        return Ok(whole(theirs));
    }
    let ending = name.rsplit('.').next().unwrap_or_default();
    match ending {
        "kicad_pro" | "kicad_prl" => settings::merge(base, mine, theirs, winner),
        "kicad_sch" | "kicad_pcb" | "kicad_sym" | "kicad_mod" | "kicad_wks" => {
            let read = |who: &str, text: &str| Doc::parse(text).map_err(|e| format!("{who} cannot be read: {e}"));
            let (mine, theirs) = (read("yours", mine)?, read("the other one", theirs)?);
            let base = match base.trim() {
                "" => None,
                text => Some(read("the one from before", text)?),
            };
            tree::merge(base, mine, theirs, winner)
        }
        _ => {
            let mut out = whole(if winner == Winner::Mine { mine } else { theirs });
            out.clashes.push(Clash {
                what: name.to_owned(),
                mine: "changed".to_owned(),
                theirs: "changed too. Such a file can only be taken as a whole".to_owned(),
            });
            Ok(out)
        }
    }
}
