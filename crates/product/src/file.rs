//! The file that says which boards belong together, and what joins them. It is JSON, like the project files
//! beside it. What this version does not know in it stays there.

use serde_json::{Map, Value, json};
use std::fmt;
use std::path::{Path, PathBuf};

/// What such files end in.
pub const ENDING: &str = "ecad_product";
/// The key that tells what the file is, with the number of its form.
const MARK: &str = "ecad_product";
const VERSION: u64 = 1;

type Rest = Map<String, Value>;

/// Boards that are one thing together.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Product {
    pub name: String,
    pub boards: Vec<Used>,
    pub links: Vec<Link>,
    /// What somebody has looked at and found right, by [`crate::Finding::key`].
    pub accepted: Vec<String>,
    rest: Rest,
}

/// A board in a product. The same project can be in it several times.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Used {
    /// No two have the same.
    pub name: String,
    /// The project file, from the folder of the product on, with `/` between folders.
    pub project: String,
    /// Where it is in the case, if somebody has said so. Else a good place is found for it.
    pub spot: Option<Spot>,
    rest: Rest,
}

/// Where the middle of a board is in the product, and how the board is turned.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Spot {
    /// Millimetres to the right, to the back and up.
    pub at: [f64; 3],
    /// Degrees to the left, seen from above.
    pub turn: f64,
    /// Its back is on top.
    pub is_over: bool,
}

/// A plug of one of the boards.
#[derive(Clone, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct End {
    /// The name of the board in the product.
    pub board: String,
    /// The reference there, such as `J3`.
    pub plug: String,
}

/// Two plugs that are joined.
#[derive(Clone, PartialEq, Debug)]
pub struct Link {
    pub ends: [End; 2],
    pub by: By,
    /// Which pin goes to which, if not each to the one with its number.
    pub pins: Option<Vec<[String; 2]>>,
    /// Millimetres between the two boards if one plug sits in the other. Worked out from the plugs if left open.
    pub gap_mm: Option<f64>,
    rest: Rest,
}

/// How two plugs are joined.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum By {
    /// One sits in the other.
    Plugged,
    Cable(Cable),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Cable {
    pub length_mm: f64,
    /// The copper of one wire. Chosen by the currents if left open.
    pub wire_mm2: Option<f64>,
}

/// As long as most cables between boards in one case.
pub const USUAL_LENGTH: f64 = 200.0;

impl Default for Cable {
    fn default() -> Cable {
        Cable { length_mm: USUAL_LENGTH, wire_mm2: None }
    }
}

impl Spot {
    fn read(value: &Value) -> Option<Spot> {
        let at = |i: usize| value["at"][i].as_f64().filter(|v| v.is_finite());
        let turn = value["turn"].as_f64().filter(|v| v.is_finite()).unwrap_or(0.0);
        Some(Spot { at: [at(0)?, at(1)?, at(2)?], turn, is_over: value["over"].as_bool().unwrap_or(false) })
    }
}

impl End {
    pub fn new(board: impl Into<String>, plug: impl Into<String>) -> End {
        End { board: board.into(), plug: plug.into() }
    }

    /// `Main.J3`. The name of the board may have dots in it.
    pub fn parse(text: &str) -> Option<End> {
        let (board, plug) = text.rsplit_once('.')?;
        (!board.is_empty() && !plug.is_empty()).then(|| End::new(board, plug))
    }
}

impl fmt::Display for End {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.board, self.plug)
    }
}

impl Link {
    pub fn new(a: End, b: End, by: By) -> Link {
        Link { ends: [a, b], by, pins: None, gap_mm: None, rest: Rest::new() }
    }

    pub fn cable(&self) -> Option<&Cable> {
        match &self.by {
            By::Cable(c) => Some(c),
            By::Plugged => None,
        }
    }

    pub fn has(&self, end: &End) -> bool {
        self.ends.contains(end)
    }

    /// Its two ends in words, the same for each time it is asked.
    pub fn title(&self) -> String {
        format!("{} – {}", self.ends[0], self.ends[1])
    }
}

/// Takes a text out of what is left of an object.
fn take_text(rest: &mut Rest, key: &str) -> Option<String> {
    match rest.remove(key)? {
        Value::String(s) => Some(s),
        other => {
            // Not what we know: it stays.
            rest.insert(key.to_owned(), other);
            None
        }
    }
}

fn take_objects(rest: &mut Rest, key: &str) -> Vec<Rest> {
    match rest.remove(key) {
        Some(Value::Array(all)) => all.into_iter().filter_map(|v| if let Value::Object(o) = v { Some(o) } else { None }).collect(),
        _ => Vec::new(),
    }
}

impl Product {
    pub fn new(name: impl Into<String>) -> Product {
        Product { name: name.into(), ..Product::default() }
    }

    pub fn parse(text: &str) -> Result<Product, String> {
        let value: Value = serde_json::from_str(text).map_err(|e| format!("it can't be read: {e}"))?;
        let Value::Object(mut rest) = value else { return Err("it is not a product of several boards".to_owned()) };
        match rest.remove(MARK).and_then(|v| v.as_u64()) {
            None => return Err("it is not a product of several boards".to_owned()),
            Some(v) if v > VERSION => return Err("it was made by a newer version of this program".to_owned()),
            Some(_) => {}
        }
        let mut out = Product { name: take_text(&mut rest, "name").unwrap_or_default(), ..Product::default() };
        for mut b in take_objects(&mut rest, "boards") {
            let name = take_text(&mut b, "name").ok_or("a board in it has no name")?;
            let project = take_text(&mut b, "project").ok_or(format!("the board {name} in it has no project"))?;
            if out.board(&name).is_some() {
                return Err(format!("two boards in it are called {name}"));
            }
            let spot = b.get("spot").and_then(Spot::read);
            if spot.is_some() {
                b.remove("spot");
            }
            out.boards.push(Used { name, project, spot, rest: b });
        }
        for mut l in take_objects(&mut rest, "links") {
            let mut end = |key: &str| {
                let text = take_text(&mut l, key).ok_or("a connection in it lacks one of its ends")?;
                End::parse(&text).ok_or(format!("{text} in it is not a plug, such as Main.J3"))
            };
            let ends = [end("from")?, end("to")?];
            let by = match l.remove("cable") {
                Some(Value::Object(c)) => {
                    let number = |key: &str| c.get(key).and_then(Value::as_f64).filter(|v| *v > 0.0 && v.is_finite());
                    By::Cable(Cable { length_mm: number("length_mm").unwrap_or(USUAL_LENGTH), wire_mm2: number("wire_mm2") })
                }
                _ => By::Plugged,
            };
            let pair = |v: &Value| {
                let text = |i: usize| v.get(i).and_then(Value::as_str).map(str::to_owned);
                Some([text(0)?, text(1)?])
            };
            let pins = l.remove("pins").and_then(|p| p.as_array().map(|a| a.iter().filter_map(pair).collect()));
            let gap_mm = l.get("gap_mm").and_then(Value::as_f64).filter(|v| *v >= 0.0 && v.is_finite());
            if gap_mm.is_some() {
                l.remove("gap_mm");
            }
            out.links.push(Link { ends, by, pins, gap_mm, rest: l });
        }
        if let Some(Value::Array(all)) = rest.remove("accepted") {
            out.accepted = all.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect();
        }
        out.rest = rest;
        Ok(out)
    }

    pub fn write(&self) -> String {
        let boards = self.boards.iter().map(|b| {
            let mut o = Rest::new();
            o.insert("name".to_owned(), json!(b.name));
            o.insert("project".to_owned(), json!(b.project));
            if let Some(spot) = &b.spot {
                o.insert("spot".to_owned(), json!({ "at": spot.at, "turn": spot.turn, "over": spot.is_over }));
            }
            o.extend(b.rest.clone());
            Value::Object(o)
        });
        let links = self.links.iter().map(|l| {
            let mut o = Rest::new();
            o.insert("from".to_owned(), json!(l.ends[0].to_string()));
            o.insert("to".to_owned(), json!(l.ends[1].to_string()));
            if let By::Cable(c) = &l.by {
                let mut cable = json!({ "length_mm": c.length_mm });
                if let Some(wire) = c.wire_mm2 {
                    cable["wire_mm2"] = json!(wire);
                }
                o.insert("cable".to_owned(), cable);
            }
            if let Some(pins) = &l.pins {
                o.insert("pins".to_owned(), json!(pins));
            }
            if let Some(gap) = l.gap_mm {
                o.insert("gap_mm".to_owned(), json!(gap));
            }
            o.extend(l.rest.clone());
            Value::Object(o)
        });
        let mut o = Rest::new();
        o.insert(MARK.to_owned(), json!(VERSION));
        o.insert("name".to_owned(), json!(self.name));
        o.insert("boards".to_owned(), Value::Array(boards.collect()));
        o.insert("links".to_owned(), Value::Array(links.collect()));
        if !self.accepted.is_empty() {
            o.insert("accepted".to_owned(), json!(self.accepted));
        }
        o.extend(self.rest.clone());
        let mut text = serde_json::to_string_pretty(&Value::Object(o)).unwrap_or_default();
        text.push('\n');
        text
    }

    pub fn open(path: &Path) -> Result<Product, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Product::parse(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Writes it in one go, so that nobody finds half a file.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let part = path.with_extension(format!("{ENDING}.part"));
        std::fs::write(&part, self.write())?;
        std::fs::rename(&part, path)
    }

    pub fn board(&self, name: &str) -> Option<&Used> {
        self.boards.iter().find(|b| b.name == name)
    }

    pub fn place_of(&self, name: &str) -> Option<usize> {
        self.boards.iter().position(|b| b.name == name)
    }

    /// A name like this one that no board has yet: `Motor`, `Motor 2`.
    pub fn free_name(&self, wish: &str) -> String {
        let wish = wish.trim();
        let wish = if wish.is_empty() { "Board" } else { wish };
        let names = std::iter::once(wish.to_owned()).chain((2..).map(|n| format!("{wish} {n}")));
        names.into_iter().find(|n| self.board(n).is_none()).unwrap_or_default()
    }

    /// Takes a project in. `file` is where the product is or will be. Gives the name of the board.
    pub fn add(&mut self, file: &Path, project: &Path, name: Option<&str>) -> String {
        let project = project.with_extension("kicad_pro");
        let own = project.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let name = self.free_name(name.unwrap_or(&own));
        self.boards.push(Used { name: name.clone(), project: relative(file, &project), spot: None, rest: Rest::new() });
        name
    }

    /// Takes a board out, with all that is joined to it.
    pub fn remove(&mut self, name: &str) {
        self.boards.retain(|b| b.name != name);
        self.links.retain(|l| l.ends.iter().all(|e| e.board != name));
    }

    pub fn rename(&mut self, old: &str, new: &str) -> Result<(), String> {
        let new = new.trim();
        if new.is_empty() {
            return Err("A board needs a name".to_owned());
        }
        if new != old && self.board(new).is_some() {
            return Err(format!("There is another board with the name {new}"));
        }
        let ends = self.links.iter_mut().flat_map(|l| l.ends.iter_mut().map(|e| &mut e.board));
        let names = self.boards.iter_mut().map(|b| &mut b.name);
        names.chain(ends).filter(|n| *n == old).for_each(|n| new.clone_into(n));
        Ok(())
    }

    /// The project file of a board, for a product that lies at `file`.
    pub fn project_of(file: &Path, used: &Used) -> PathBuf {
        let folder = file.parent().unwrap_or(Path::new(""));
        folder.join(used.project.split('/').collect::<PathBuf>())
    }

    /// The link of a plug, if it has one.
    pub fn link_of(&self, end: &End) -> Option<usize> {
        self.links.iter().position(|l| l.has(end))
    }

    /// Puts right what a finding tells how to. False if it does not.
    pub fn mend(&mut self, finding: &crate::Finding) -> bool {
        let Some(link) = finding.link.and_then(|i| self.links.get_mut(i)) else { return false };
        match (&finding.fix, &mut link.by) {
            (Some(crate::Fix::Pins(pins)), By::Cable(_)) => link.pins = Some(pins.clone()),
            (Some(crate::Fix::Wire(wire)), By::Cable(c)) => c.wire_mm2 = Some(*wire),
            _ => return false,
        }
        true
    }

    /// Joins two plugs. A plug sits in one place only, so what was at either goes.
    pub fn join(&mut self, link: Link) -> usize {
        self.links.retain(|l| !link.ends.iter().any(|e| l.has(e)));
        self.links.push(link);
        self.links.len() - 1
    }
}

/// The way from the folder of one file to another file. The full path where there is none, as from one drive
/// to another.
fn relative(from: &Path, to: &Path) -> String {
    let full = |p: &Path| {
        let p = std::path::absolute(p).unwrap_or_else(|_| p.to_owned());
        // A folder that is there may be reached in two ways, over a link or not.
        let folder = p.parent().and_then(|f| f.canonicalize().ok());
        folder.zip(p.file_name()).map_or(p.clone(), |(f, n)| f.join(n))
    };
    let (from, to) = (full(from), full(to));
    let folder: Vec<_> = from.parent().map(|p| p.components().collect()).unwrap_or_default();
    let way: Vec<_> = to.components().collect();
    let same = folder.iter().zip(&way).take_while(|(a, b)| a == b).count();
    if same == 0 {
        return to.to_string_lossy().replace('\\', "/");
    }
    let up = std::iter::repeat_n("..".to_owned(), folder.len() - same);
    let down = way[same..].iter().map(|c| c.as_os_str().to_string_lossy().into_owned());
    up.chain(down).collect::<Vec<_>>().join("/")
}

/// Whether a file is such a product, by its name.
pub fn is_product(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == ENDING)
}

/// How far above a project its product may lie, in folders.
const UP: usize = 2;

/// The product that a design belongs to: a file in its folder, or in one of those just above.
pub fn product_of(design: &Path) -> Option<PathBuf> {
    let project = std::path::absolute(design).ok()?.with_extension("kicad_pro");
    let same = |a: &Path, b: &Path| a == b || a.canonicalize().ok().is_some_and(|a| b.canonicalize().is_ok_and(|b| a == b));
    project.ancestors().skip(1).take(1 + UP).find_map(|folder| {
        let mut files: Vec<PathBuf> = std::fs::read_dir(folder).ok()?.flatten().map(|e| e.path()).filter(|p| is_product(p)).collect();
        files.sort();
        files.into_iter().find(|file| {
            let Ok(product) = Product::open(file) else { return false };
            product.boards.iter().any(|b| same(&Product::project_of(file, b), &project))
        })
    })
}

/// Where the file of a product of these projects belongs: in the folder that has them all, if that is close to
/// each, or else beside the first.
pub fn place_for(projects: &[&Path]) -> PathBuf {
    let full = |p: &Path| std::path::absolute(p).unwrap_or_else(|_| p.to_owned());
    let Some(first) = projects.first().map(|p| full(p)) else { return PathBuf::new() };
    let all: Vec<PathBuf> = projects.iter().map(|p| full(p)).collect();
    let has_all = |folder: &&Path| all.iter().all(|p| p.ancestors().skip(1).take(1 + UP).any(|f| f == *folder));
    let folder = first.ancestors().skip(1).find(has_all).or(first.parent()).unwrap_or(Path::new(""));
    // Not at the root of a disk or of somebody's home, where nobody looks for it.
    let is_bare = folder.parent().is_none() || std::env::home_dir().is_some_and(|home| home.starts_with(folder));
    let folder = if is_bare { first.parent().unwrap_or(folder) } else { folder };
    let own = || first.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let name = if Some(folder) == first.parent() { own() } else { folder.file_name().map_or_else(own, |n| n.to_string_lossy().into_owned()) };
    folder.join(format!("{name}.{ENDING}"))
}

/// Projects in the same folder as this one and in those beside it, at most so many.
pub fn nearby(project: &Path, most: usize) -> Vec<PathBuf> {
    let project = std::path::absolute(project).unwrap_or_else(|_| project.to_owned()).with_extension("kicad_pro");
    let mut out: Vec<PathBuf> = Vec::new();
    let look = |folder: &Path, out: &mut Vec<PathBuf>| {
        let mut all: Vec<PathBuf> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()).collect();
        all.sort();
        let is_new = |p: &PathBuf| p.extension().is_some_and(|e| e == "kicad_pro") && *p != project;
        for p in all.iter().filter(|p| is_new(p)) {
            if out.len() < most && !out.contains(p) {
                out.push(p.clone());
            }
        }
        all.into_iter().filter(|p| p.is_dir() && !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'))).take(200).collect::<Vec<_>>()
    };
    let Some(own) = project.parent() else { return out };
    for folder in look(own, &mut out) {
        look(&folder, &mut out);
    }
    if let Some(above) = own.parent().filter(|a| a.components().count() >= 3) {
        for folder in look(above, &mut out) {
            if folder != own {
                look(&folder, &mut out);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_what_it_does_not_know() {
        let mut p = Product::new("Robot");
        p.add("/x/a.ecad_product".as_ref(), "/x/m.kicad_pro".as_ref(), None);
        p.boards[0].spot = Some(Spot { at: [1.0, -2.5, 3.0], turn: 90.0, is_over: true });
        let mut link = Link::new(End::new("m", "J1"), End::new("n", "J1"), By::Plugged);
        link.gap_mm = Some(8.0);
        p.join(link);
        assert_eq!(Product::parse(&p.write()).unwrap(), p);
        let text = r#"{ "ecad_product": 1, "name": "Robot", "colour": "red",
            "boards": [ { "name": "Main", "project": "main/main.kicad_pro", "side": 3 }, { "name": "Eye v1.2", "project": "eye/eye.kicad_pro" } ],
            "links": [ { "from": "Main.J3", "to": "Eye v1.2.J1", "cable": { "length_mm": 300 }, "pins": [["1", "2"], ["2", "1"]], "maker": "me" } ] }"#;
        let p = Product::parse(text).unwrap();
        assert_eq!(p.links[0].ends[1], End::new("Eye v1.2", "J1"));
        assert_eq!(p.links[0].cable().unwrap().length_mm, 300.0);
        let written = p.write();
        for part in ["\"colour\": \"red\"", "\"side\": 3", "\"maker\": \"me\"", "\"from\": \"Main.J3\""] {
            assert!(written.contains(part), "{part} in {written}");
        }
        assert_eq!(Product::parse(&written).unwrap(), p);
        assert!(Product::parse("{}").is_err() && Product::parse("[").is_err());
        assert!(Product::parse(&text.replace("Eye v1.2\", \"proj", "Main\", \"proj")).unwrap_err().contains("two boards"));
    }

    #[test]
    fn names_and_ways() {
        let folder = std::env::temp_dir().join(format!("ecad-product-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("a/deep")).unwrap();
        let file = folder.join("a/robot.ecad_product");
        let mut p = Product::new("robot");
        assert_eq!(p.add(&file, &folder.join("a/deep/motor.kicad_sch"), None), "motor");
        assert_eq!(p.add(&file, &folder.join("a/deep/motor.kicad_pro"), None), "motor 2");
        assert_eq!(p.add(&file, &folder.join("other.kicad_pcb"), Some("Eye")), "Eye");
        assert_eq!(p.boards[0].project, "deep/motor.kicad_pro");
        assert_eq!(p.boards[2].project, "../other.kicad_pro");
        p.join(Link::new(End::new("motor", "J1"), End::new("Eye", "J1"), By::Plugged));
        p.join(Link::new(End::new("motor 2", "J1"), End::new("Eye", "J1"), By::Plugged));
        assert_eq!(p.links.len(), 1, "a plug is in one place only");
        p.rename("Eye", "Camera").unwrap();
        assert_eq!(p.links[0].ends[1].board, "Camera");
        assert!(p.rename("motor", "Camera").is_err());
        p.save(&file).unwrap();
        std::fs::write(folder.join("a/deep/motor.kicad_pro"), "{}").unwrap();
        assert_eq!(product_of(&folder.join("a/deep/motor.kicad_sch")).unwrap().file_name(), file.file_name());
        assert_eq!(product_of(&folder.join("a/deep/fan.kicad_sch")), None);
        std::fs::create_dir_all(folder.join("a/eye")).unwrap();
        std::fs::write(folder.join("a/eye/eye.kicad_pro"), "{}").unwrap();
        let (motor, eye) = (folder.join("a/deep/motor.kicad_pro"), folder.join("a/eye/eye.kicad_pro"));
        assert_eq!(nearby(&motor, 9), [eye.clone()]);
        assert_eq!(place_for(&[&motor, &eye]).file_name().unwrap(), "a.ecad_product");
        assert_eq!(place_for(&[&motor]).file_name().unwrap(), "motor.ecad_product");
        p.remove("Camera");
        assert!(p.links.is_empty() && p.boards.len() == 2);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
