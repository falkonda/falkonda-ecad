//! The rules of a board as a person reads and changes them: sizes of tracks, gaps and vias for all nets and for net
//! classes, and the limits that the check goes by. They are KiCad's own fields of the project, so the autorouter,
//! routing by hand, the check and KiCad all go by them.

use crate::factories::{Used, short};
use crate::fine::{STEPS, fits, sizes_beside};
use ecad_board::{Board, LayerSet, NetId};
use ecad_geom::Rect;
use ecad_roles::Roles;
use ecad_rules::Settings;
use ecad_shape::{Shape, item::pad_copper};
use ecad_stackup::fields;
use serde_json::{Value, json};
use std::collections::HashSet;

/// The text variable that the autorouter reads, `ecad_autoroute::wishes::OLD_SIZES`.
pub(crate) const OLD_SIZES: &str = "ROUTE_OLD_SIZES";

/// The class that all nets are in.
pub const ALL_NETS: &str = "Default";

/// A size that a net class gives to its nets.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Size {
    Track,
    Gap,
    Via,
    Hole,
    PairTrack,
    PairGap,
    LaserVia,
    LaserHole,
}

/// The least that the check allows, anywhere on the board.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Limit {
    Edge,
    Track,
    Gap,
    Via,
    Hole,
    Ring,
    BetweenHoles,
    HoleToCopper,
    LaserVia,
    LaserHole,
}

impl Size {
    pub const ALL: [Size; 8] = [
        Size::Track,
        Size::Gap,
        Size::Via,
        Size::Hole,
        Size::PairTrack,
        Size::PairGap,
        Size::LaserVia,
        Size::LaserHole,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Size::Track => "Track width",
            Size::Gap => "Gap to other nets",
            Size::Via => "Via",
            Size::Hole => "Hole of a via",
            Size::PairTrack => "Tracks of a pair",
            Size::PairGap => "Gap in a pair",
            Size::LaserVia => "Laser via",
            Size::LaserHole => "Hole of a laser via",
        }
    }

    /// As a command calls it.
    pub fn word(self) -> &'static str {
        match self {
            Size::Track => "track",
            Size::Gap => "gap",
            Size::Via => "via",
            Size::Hole => "hole",
            Size::PairTrack => "pair-track",
            Size::PairGap => "pair-gap",
            Size::LaserVia => "laser-via",
            Size::LaserHole => "laser-hole",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Size::Track => "track_width",
            Size::Gap => "clearance",
            Size::Via => "via_diameter",
            Size::Hole => "via_drill",
            Size::PairTrack => "diff_pair_width",
            Size::PairGap => "diff_pair_gap",
            Size::LaserVia => "microvia_diameter",
            Size::LaserHole => "microvia_drill",
        }
    }

    /// What KiCad gives a project where nobody chose anything.
    pub fn usual(self) -> f64 {
        match self {
            Size::Track | Size::Gap | Size::PairTrack => 0.2,
            Size::Via => 0.6,
            Size::Hole | Size::LaserVia => 0.3,
            Size::PairGap => 0.25,
            Size::LaserHole => 0.1,
        }
    }

    /// The limits that hold for it.
    fn limit(self) -> Limit {
        match self {
            Size::Track | Size::PairTrack => Limit::Track,
            Size::Gap | Size::PairGap => Limit::Gap,
            Size::Via => Limit::Via,
            Size::Hole => Limit::Hole,
            Size::LaserVia => Limit::LaserVia,
            Size::LaserHole => Limit::LaserHole,
        }
    }

    pub fn is_laser(self) -> bool {
        matches!(self, Size::LaserVia | Size::LaserHole)
    }
}

impl Limit {
    pub const ALL: [Limit; 10] = [
        Limit::Edge,
        Limit::Track,
        Limit::Gap,
        Limit::Via,
        Limit::Hole,
        Limit::Ring,
        Limit::BetweenHoles,
        Limit::HoleToCopper,
        Limit::LaserVia,
        Limit::LaserHole,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Limit::Edge => "Copper to the edge",
            Limit::Track => "Thinnest track",
            Limit::Gap => "Smallest gap",
            Limit::Via => "Smallest via",
            Limit::Hole => "Smallest hole",
            Limit::Ring => "Ring around a hole",
            Limit::BetweenHoles => "Hole to hole",
            Limit::HoleToCopper => "Hole to copper",
            Limit::LaserVia => "Smallest laser via",
            Limit::LaserHole => "Smallest laser hole",
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Limit::Edge => "edge",
            Limit::Track => "least-track",
            Limit::Gap => "least-gap",
            Limit::Via => "least-via",
            Limit::Hole => "least-hole",
            Limit::Ring => "least-ring",
            Limit::BetweenHoles => "hole-to-hole",
            Limit::HoleToCopper => "hole-to-copper",
            Limit::LaserVia => "least-laser-via",
            Limit::LaserHole => "least-laser-hole",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Limit::Edge => "min_copper_edge_clearance",
            Limit::Track => "min_track_width",
            Limit::Gap => "min_clearance",
            Limit::Via => "min_via_diameter",
            Limit::Hole => "min_through_hole_diameter",
            Limit::Ring => "min_via_annular_width",
            Limit::BetweenHoles => "min_hole_to_hole",
            Limit::HoleToCopper => "min_hole_clearance",
            Limit::LaserVia => "min_microvia_diameter",
            Limit::LaserHole => "min_microvia_drill",
        }
    }

    /// What holds if a project says nothing.
    pub fn usual(self) -> f64 {
        match self {
            Limit::Edge | Limit::Via => 0.5,
            Limit::Track | Limit::LaserVia => 0.2,
            Limit::Gap => 0.0,
            Limit::Hole => 0.3,
            Limit::Ring | Limit::LaserHole => 0.1,
            Limit::BetweenHoles | Limit::HoleToCopper => 0.25,
        }
    }

    pub fn is_laser(self) -> bool {
        matches!(self, Limit::LaserVia | Limit::LaserHole)
    }
}

/// The keys of all limits in a project file.
pub(crate) fn limit_keys() -> [&'static str; 10] {
    Limit::ALL.map(Limit::key)
}

/// A net class with sizes of its own.
#[derive(Clone, PartialEq, Debug)]
pub struct NetClass {
    pub name: String,
    /// In the order of [`Size::ALL`]. What is not set is as for all nets.
    pub sizes: [Option<f64>; 8],
    /// Names of nets, or patterns with `*`.
    pub nets: Vec<String>,
    /// The app made it by itself, for fast signals or for a wide gap to the mains.
    pub is_made: bool,
}

/// The rules of a board, to look at and to change. Lengths are in millimetres.
#[derive(Clone, PartialEq, Debug)]
pub struct Sizes {
    json: Value,
}

/// Sizes outside of this are slips of the hand.
const MOST: f64 = 25.0;
const LEAST: f64 = 0.01;

fn mm(value: f64) -> String {
    format!("{} mm", short(value))
}

impl Sizes {
    /// Those that a board goes by now. Fails with words if it keeps them where they can't be changed.
    pub fn of(board: &Board) -> Result<Sizes, String> {
        if Settings::are_in(board) {
            return Err("This board keeps its rules in the board file, as KiCad 5 did. \
                Open and save it once in a newer KiCad, then they can be changed here"
                .to_owned());
        }
        let mut json: Value = serde_json::from_str(&sizes_beside(board)).unwrap_or_default();
        ecad_classes::up_to_date(&mut json);
        let classes = json["net_settings"]["classes"].as_array_mut();
        if let Some(all) = classes.filter(|c| c.iter().all(|c| c["name"] != ALL_NETS)) {
            let mut class = json!({ "name": ALL_NETS, "priority": i32::MAX, "tuning_profile": "" });
            Size::ALL.iter().for_each(|s| class[s.key()] = s.usual().into());
            all.insert(0, class);
        }
        Ok(Sizes { json })
    }

    /// Lets the board go by them, as one change that can be undone.
    pub fn put(&self, board: &mut Board, label: &str) {
        let mut new = self.clone();
        if let Ok(old) = Sizes::of(board) {
            new.remember(&old);
        }
        board.set_beside(label, new.json.to_string());
    }

    /// Writes down the sizes that nets had until now. Otherwise the autorouter takes tracks from before a
    /// change for some that a person made wider by hand, and lays them as wide again.
    fn remember(&mut self, old: &Sizes) {
        /// Those from long ago tell nothing any more.
        const MOST_KEPT: usize = 16;
        let now = self.classes();
        let all = [(ALL_NETS.to_owned(), Vec::new())];
        let all = all.into_iter().chain(old.classes().into_iter().map(|c| (c.name, c.nets)));
        let text = self.json["text_variables"][OLD_SIZES].as_str().unwrap_or_default();
        let mut kept: Vec<String> =
            text.split(',').map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()).collect();
        let count = kept.len();
        for (name, nets) in all {
            let same = name == ALL_NETS || now.iter().any(|c| c.name == name && c.nets == nets);
            let size = |of: &Sizes, s: Size| short(of.get(&name, s));
            let track = |of: &Sizes| size(of, Size::Track).to_string();
            let via = |of: &Sizes| format!("{}/{}", size(of, Size::Via), size(of, Size::Hole));
            for (before, today) in [(track(old), track(self)), (via(old), via(self))] {
                if (!same || before != today) && !kept.contains(&before) {
                    kept.push(before);
                }
            }
        }
        if kept.len() > count {
            if !self.json["text_variables"].is_object() {
                self.json["text_variables"] = json!({});
            }
            let kept = &kept[kept.len().saturating_sub(MOST_KEPT)..];
            self.json["text_variables"][OLD_SIZES] = kept.join(", ").into();
        }
    }

    fn class_json(&self, name: &str) -> Option<&Value> {
        self.json["net_settings"]["classes"].as_array()?.iter().find(|c| c["name"] == name)
    }

    fn class_mut(&mut self, name: &str) -> Result<&mut Value, String> {
        let all = self.json["net_settings"]["classes"].as_array_mut();
        all.and_then(|a| a.iter_mut().find(|c| c["name"] == name))
            .ok_or(format!("There is no net class {name}"))
    }

    /// What a class itself says.
    fn own(&self, class: &str, size: Size) -> Option<f64> {
        self.class_json(class)?[size.key()].as_f64()
    }

    /// What holds for the nets of a class.
    pub fn get(&self, class: &str, size: Size) -> f64 {
        self.own(class, size).or(self.own(ALL_NETS, size)).unwrap_or(size.usual())
    }

    pub fn limit(&self, of: Limit) -> f64 {
        self.json["board"]["design_settings"]["rules"][of.key()].as_f64().unwrap_or(of.usual())
    }

    /// The net classes besides that of all nets, the most important first.
    pub fn classes(&self) -> Vec<NetClass> {
        let all = self.json["net_settings"]["classes"].as_array().into_iter().flatten();
        let mut all: Vec<&Value> =
            all.filter(|c| c["name"] != ALL_NETS && c["name"].is_string()).collect();
        all.sort_by_key(|c| c["priority"].as_i64().unwrap_or(i64::MAX));
        let nets = |name: &str| {
            let all =
                self.json["net_settings"]["netclass_patterns"].as_array().into_iter().flatten();
            let own = all.filter(|p| p["netclass"] == name);
            own.filter_map(|p| p["pattern"].as_str().map(str::to_owned)).collect()
        };
        let read = |c: &Value| {
            let name = c["name"].as_str().unwrap_or_default().to_owned();
            let is_made = ecad_classes::is_ours(&name) || ecad_isolation::is_ours(&name);
            NetClass {
                sizes: Size::ALL.map(|s| c[s.key()].as_f64()),
                nets: nets(&name),
                is_made,
                name,
            }
        };
        all.into_iter().map(read).collect()
    }

    /// Changes a size of a class. Nothing means the same as for all nets, or the usual one there. Says what else
    /// changed with it.
    pub fn set(
        &mut self,
        class: &str,
        size: Size,
        value: Option<f64>,
    ) -> Result<Option<String>, String> {
        let value = match value {
            None if class == ALL_NETS => Some(size.usual()),
            v => v,
        };
        if let Some(v) = value {
            in_range(
                size.name(),
                v,
                if matches!(size, Size::Gap | Size::PairGap) { 0.0 } else { LEAST },
            )?;
        }
        let mut new = self.clone();
        let entry = new.class_mut(class)?;
        match (value, entry.as_object_mut()) {
            (Some(v), _) => entry[size.key()] = v.into(),
            (None, Some(entry)) => drop(entry.remove(size.key())),
            _ => {}
        }
        // A class can take one of the two from all nets, so each has to fit in all classes.
        let names: Vec<String> = [ALL_NETS.to_owned()]
            .into_iter()
            .chain(new.classes().into_iter().map(|c| c.name))
            .collect();
        for name in &names {
            for (via, hole) in [(Size::Via, Size::Hole), (Size::LaserVia, Size::LaserHole)] {
                let (v, h) = (new.get(name, via), new.get(name, hole));
                let is_new = (v, h) != (self.get(name, via), self.get(name, hole));
                if is_new && v <= h {
                    let whose =
                        if name == ALL_NETS { String::new() } else { format!(" in {name}") };
                    return Err(format!(
                        "A via of {} has no copper around a hole of {}{whose}. Make the via wider or the hole smaller",
                        mm(v),
                        mm(h)
                    ));
                }
            }
        }
        let note = value.and_then(|v| new.lower_limits(class, size, v));
        *self = new;
        Ok(note)
    }

    /// A limit above a size that somebody chose would take that back in silence, so it goes down with it.
    fn lower_limits(&mut self, class: &str, size: Size, value: f64) -> Option<String> {
        let mut lower = Vec::new();
        let mut check = |sizes: &mut Sizes, of: Limit, value: f64| {
            if value < sizes.limit(of) - 1e-9 {
                sizes.put_limit(of, value);
                lower.push(format!("{} is now {}", of.name(), mm(value)));
            }
        };
        check(self, size.limit(), value);
        if matches!(size, Size::Via | Size::Hole) {
            let ring = (self.get(class, Size::Via) - self.get(class, Size::Hole)) / 2.0;
            check(self, Limit::Ring, short(ring));
        }
        (!lower.is_empty()).then(|| format!("The limit went down with it: {}", lower.join(", ")))
    }

    fn put_limit(&mut self, of: Limit, value: f64) {
        self.json["board"]["design_settings"]["rules"][of.key()] = short(value).into();
    }

    /// Lets a copy of a board that nobody keeps go by them.
    pub(crate) fn set_aside(&self, board: &mut Board) {
        board.beside.settings = Some(self.json.to_string().into());
    }

    /// Only the limits of a factory: no sizes of net classes, and nothing but these kinds of findings.
    pub(crate) fn only(mut self, limits: &[(Limit, f64)], kinds: &[ecad_drc::Kind]) -> Sizes {
        if let Some(all) = self.json["net_settings"]["classes"].as_array_mut() {
            all.iter_mut().for_each(|c| c["clearance"] = 0.0.into());
        }
        for of in Limit::ALL {
            let value = limits.iter().find(|l| l.0 == of).map_or(0.0, |l| l.1);
            self.put_limit(of, value);
        }
        let severity = |k: &ecad_drc::Kind| if kinds.contains(k) { "error" } else { "ignore" };
        let all = ecad_drc::Kind::ALL.iter().map(|k| (k.key().to_owned(), severity(k).into()));
        self.json["board"]["design_settings"]["rule_severities"] = Value::Object(all.collect());
        self
    }

    pub fn set_limit(&mut self, of: Limit, value: f64) -> Result<(), String> {
        in_range(of.name(), value, 0.0)?;
        self.put_limit(of, value);
        Ok(())
    }

    /// Makes what is smaller than this as large.
    pub(crate) fn grow(&mut self, track: f64, gap: f64, hole: f64, ring: f64) {
        let names: Vec<String> = self.classes().into_iter().map(|c| c.name).collect();
        for name in [ALL_NETS.to_owned()].into_iter().chain(names) {
            let (via, drill) = (self.get(&name, Size::Via), self.get(&name, Size::Hole).max(hole));
            let least = [
                (Size::Track, track),
                (Size::PairTrack, track),
                (Size::Gap, gap),
                (Size::PairGap, gap),
                (Size::Hole, hole),
                (Size::Via, via.max(drill + 2.0 * ring)),
            ];
            for (size, least) in least {
                let is_small = self.get(&name, size) < least - 1e-4;
                if is_small && let Ok(class) = self.class_mut(&name) {
                    class[size.key()] = short(least).into();
                }
            }
        }
    }

    /// The smallest of all that is set.
    pub(crate) fn used(&self) -> Used {
        let mut names = vec![ALL_NETS.to_owned()];
        names.extend(self.classes().into_iter().map(|c| c.name));
        let least = |sizes: &[Size]| {
            let all = names.iter().flat_map(|n| sizes.iter().map(|s| self.get(n, *s)));
            all.fold(f64::INFINITY, f64::min)
        };
        let vias: Vec<(f64, f64)> =
            names.iter().map(|n| (self.get(n, Size::Via), self.get(n, Size::Hole))).collect();
        Used {
            track: least(&[Size::Track, Size::PairTrack]).max(self.limit(Limit::Track)),
            gap: least(&[Size::Gap, Size::PairGap]).max(self.limit(Limit::Gap)),
            hole: least(&[Size::Hole]),
            ring: vias.iter().map(|v| (v.0 - v.1) / 2.0).fold(f64::INFINITY, f64::min),
            edge: self.limit(Limit::Edge),
            between_holes: self.limit(Limit::BetweenHoles),
            hole_to_copper: self.limit(Limit::HoleToCopper),
            vias,
        }
    }

    /// Makes a net class that goes before all others, and gives its name.
    pub fn add_class(&mut self, name: &str) -> Result<String, String> {
        let name = name.trim();
        check_name(name)?;
        if self.class_json(name).is_some() {
            return Err(format!("There is a net class {name} already"));
        }
        let Some(all) = self.json["net_settings"]["classes"].as_array_mut() else {
            return Err("The project has no list of net classes".to_owned());
        };
        for class in all.iter_mut().filter(|c| c["name"] != ALL_NETS) {
            if let Some(p) = class["priority"].as_i64().filter(|p| *p < i64::from(i32::MAX) - 1) {
                class["priority"] = (p + 1).into();
            }
        }
        all.push(json!({ "name": name, "priority": 0, "tuning_profile": "" }));
        Ok(name.to_owned())
    }

    /// A name for a new class that is still free.
    pub fn free_name(&self) -> String {
        let free = |n: &String| self.class_json(n).is_none();
        (1..).map(|i| format!("Class {i}")).find(free).unwrap_or_default()
    }

    pub fn rename_class(&mut self, old: &str, new: &str) -> Result<(), String> {
        let new = new.trim();
        if old == new {
            return Ok(());
        }
        check_name(new)?;
        if self.class_json(new).is_some() {
            return Err(format!("There is a net class {new} already"));
        }
        self.class_mut(old)?["name"] = new.into();
        for p in self.patterns().iter_mut().filter(|p| p["netclass"] == old) {
            p["netclass"] = new.into();
        }
        Ok(())
    }

    /// Its nets are as all others then.
    pub fn remove_class(&mut self, name: &str) {
        if let Some(all) = self.json["net_settings"]["classes"].as_array_mut() {
            all.retain(|c| c["name"] != name || c["name"] == ALL_NETS);
        }
        self.patterns().retain(|p| p["netclass"] != name);
    }

    fn patterns(&mut self) -> &mut Vec<Value> {
        let list = &mut self.json["net_settings"]["netclass_patterns"];
        if !list.is_array() {
            *list = json!([]);
        }
        list.as_array_mut().expect("just made")
    }

    /// Puts nets into a class, by their names or with `*`. They leave the classes where they were by name.
    pub fn add_nets(&mut self, class: &str, nets: &[String]) -> Result<(), String> {
        self.class_mut(class)?;
        self.patterns()
            .retain(|p| !p["pattern"].as_str().is_some_and(|p| nets.iter().any(|n| n == p)));
        if class != ALL_NETS {
            self.patterns().extend(nets.iter().map(|n| json!({ "netclass": class, "pattern": n })));
        }
        Ok(())
    }

    pub fn remove_nets(&mut self, class: &str, pattern: &str) {
        self.patterns().retain(|p| p["netclass"] != class || p["pattern"] != pattern);
    }
}

fn check_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("A net class needs a name".to_owned());
    }
    if name.contains([',', '\'', '"']) {
        return Err("The name of a net class can't have commas or quotes".to_owned());
    }
    if ecad_classes::is_ours(name) || ecad_isolation::is_ours(name) {
        return Err(format!("{name} is a name that the app gives to classes of its own"));
    }
    Ok(())
}

fn in_range(what: &str, value: f64, least: f64) -> Result<(), String> {
    match value.is_finite() && (least..=MOST).contains(&value) {
        true => Ok(()),
        false => Err(format!("{what}: this has to be from {least} to {MOST} mm")),
    }
}

/// How much current a track on the outside carries until it is 10 degrees warmer than the board, by the formula of
/// IPC-2221, with copper of 35 µm.
pub fn amps(width: f64) -> f64 {
    const MIL: f64 = 0.0254;
    0.048 * 10_f64.powf(0.44) * (width / MIL * 0.035 / MIL).powf(0.725)
}

/// Why a size is as it is, or what it is good for, in one sentence.
pub fn why(sizes: &Sizes, class: &str, size: Size) -> String {
    let value = sizes.get(class, size);
    let is_usual = (value - size.usual()).abs() < 1e-6;
    match size {
        Size::Track => {
            let amps = amps(value);
            let digits = if amps < 10.0 { 1 } else { 0 };
            format!(
                "Carries about {amps:.digits$} A. Wider for more current, thinner for less room."
            )
        }
        Size::Gap if is_usual => {
            "Every factory can make this. Smaller helps on tight boards.".to_owned()
        }
        Size::Gap => "Smaller helps on tight boards, larger is easier to make.".to_owned(),
        Size::Via => {
            let ring = (value - sizes.get(class, Size::Hole)) / 2.0;
            format!(
                "Leaves a ring of {} around the hole. In tight places the router may go down to the limits.",
                mm(ring)
            )
        }
        Size::Hole => "Under 0.2 mm some factories want more money.".to_owned(),
        Size::PairTrack | Size::PairGap => {
            let is_free = [Size::PairTrack, Size::PairGap]
                .iter()
                .all(|s| (sizes.get(class, *s) - s.usual()).abs() < 1e-6);
            match (is_free, size) {
                (true, Size::PairTrack) => {
                    "Left like this, the router works out what USB and others need.".to_owned()
                }
                (true, _) => "The same: worked out from the layers of the board.".to_owned(),
                (false, Size::PairTrack) => {
                    "Set by hand, so the router takes just this.".to_owned()
                }
                (false, _) => "Measured between the two tracks of a pair.".to_owned(),
            }
        }
        Size::LaserVia => {
            "Goes only from one layer to the next. Costs more, and the router doesn't use them yet."
                .to_owned()
        }
        Size::LaserHole => "0.1 mm is what most lasers drill.".to_owned(),
    }
}

/// The same for a limit.
pub fn why_limit(of: Limit) -> &'static str {
    match of {
        Limit::Edge => "0.5 mm is safe with any way of cutting. Milled boards need 0.2 to 0.4.",
        Limit::Track => "No track gets thinner than this, whatever its class says.",
        Limit::Gap => "No gap gets smaller than this. 0 leaves it to the classes.",
        Limit::Via | Limit::Hole => "Anything smaller is a mistake in the check.",
        Limit::Ring => "Drills are never quite in the middle, so some copper has to be left.",
        Limit::BetweenHoles => "A drill can break if holes are closer.",
        Limit::HoleToCopper => "For copper of other nets, on all layers.",
        Limit::LaserVia | Limit::LaserHole => "For vias that go only from one layer to the next.",
    }
}

/// Where the sizes don't fit the parts of a board, in words. Such a board can't be routed without mistakes.
pub fn too_large(board: &Board, roles: &Roles, sizes: &Sizes) -> Vec<String> {
    /// In tight places the autorouter takes vias down to the limits, but none smaller than this.
    const SMALLEST: (f64, f64) = (0.4, 0.2);
    let mut out = Vec::new();
    let track = sizes.get(ALL_NETS, Size::Track).max(sizes.limit(Limit::Track));
    let gap = sizes.get(ALL_NETS, Size::Gap).max(sizes.limit(Limit::Gap));
    let least = |size: Size, of: Limit, smallest: f64| {
        sizes.get(ALL_NETS, size).min(smallest).max(sizes.limit(of))
    };
    let via = least(Size::Via, Limit::Via, SMALLEST.0);
    let hole = least(Size::Hole, Limit::Hole, SMALLEST.1);
    if let Some(chip) = fields(board, roles).into_iter().min_by_key(|f| f.pitch) {
        let (pitch, pad) = (f64::from(chip.pitch) / 1e6, f64::from(chip.pad) / 1e6);
        if !fits(pitch, pad, (track, via, hole), gap) {
            let words = match STEPS.into_iter().find(|s| fits(pitch, pad, *s, s.0)) {
                Some((t, v, h)) => format!(
                    " It would take tracks and gaps of {t} mm, and vias of {v} mm with holes of {h} mm."
                ),
                None => " Its inner pins need vias in their pads.".to_owned(),
            };
            out.push(format!(
                "Too large for the pins of {}, which are {} apart.{words}",
                chip.reference,
                mm(pitch)
            ));
        }
    }
    if let Some((name, apart)) = closest_pads(board, gap) {
        out.push(format!("Two pads of {name} are only {} apart, less than the gap of {}. The check will call that a mistake.", mm(apart), mm(gap)));
    }
    out
}

/// The part with pads of different nets that are closest to each other, if that is closer than `gap`.
fn closest_pads(board: &Board, gap: f64) -> Option<(String, f64)> {
    const ERROR: i32 = 5_000;
    let gap = (gap * 1e6) as i32;
    let mut seen = HashSet::new();
    let mut closest: Option<(String, i32)> = None;
    for f in &board.footprints {
        // Equal parts have equal pads.
        if !f.lib_id.is_empty() && !seen.insert((&f.lib_id, f.pads.len())) {
            continue;
        }
        let copper = |l: LayerSet| l & LayerSet::ALL_COPPER;
        let pads: Vec<_> = f.pads.iter().filter(|p| !copper(p.layers).is_empty()).collect();
        let shapes: Vec<Shape> =
            pads.iter().map(|p| Shape::Group(pad_copper(p, p.stack.on(f.side), ERROR))).collect();
        let bounds: Vec<Rect> = shapes.iter().map(|s| s.bounds().grown(gap)).collect();
        for a in 0..pads.len() {
            for b in a + 1..pads.len() {
                let is_same = pads[a].number == pads[b].number
                    || pads[a].net == pads[b].net && pads[a].net != NetId::NONE;
                if is_same
                    || (copper(pads[a].layers) & copper(pads[b].layers)).is_empty()
                    || !bounds[a].touches(&shapes[b].bounds())
                {
                    continue;
                }
                let hit = shapes[a]
                    .hit(&shapes[b], gap)
                    .filter(|h| h.distance > 0 && h.distance < gap - 1_000);
                if let Some(hit) = hit.filter(|h| closest.as_ref().is_none_or(|c| h.distance < c.1))
                {
                    closest = Some((f.reference().to_owned(), hit.distance));
                }
            }
        }
    }
    closest.map(|(name, apart)| (name, f64::from(apart) / 1e6))
}
