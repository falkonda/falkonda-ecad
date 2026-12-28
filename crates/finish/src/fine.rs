//! Thinner tracks and smaller vias than usual, for smaller boards, in the settings of a project.

use ecad_board::Board;
use ecad_roles::Roles;
use ecad_stackup::fields;
use serde_json::{Value, json};
use std::f64::consts::SQRT_2;
use std::io;
use std::path::Path;

/// Thin tracks with their gaps, and small vias with their holes, in millimetres. All makers of cheap
/// boards can do these.
const FINE: (f64, f64, f64) = (0.12, 0.45, 0.2);
/// The same for the default net class, as the project file calls it.
const CLASS: [&str; 4] = ["track_width", "clearance", "via_diameter", "via_drill"];
/// And as limits, with what they are if nothing is said.
const LIMITS: [(&str, f64); 5] = [
    ("min_clearance", 0.0),
    ("min_track_width", 0.2),
    ("min_via_diameter", 0.5),
    ("min_through_hole_diameter", 0.3),
    ("min_via_annular_width", 0.1),
];

/// Whether [`make_fine`] would change anything for a project.
pub(crate) fn can_be_finer(project: &Path) -> bool {
    let now = ecad_project::settings_beside(project).unwrap_or_else(|| json!({}));
    let mut fine = now.clone();
    make_fine(&mut fine);
    fine != now
}

/// Lets tracks and vias be as small as [`FINE`] says. Classes that somebody made stay as they are.
pub(crate) fn make_fine(settings: &mut Value) {
    shrink_to(settings, FINE);
}

/// The same for any track with its gap, via and hole.
fn shrink_to(settings: &mut Value, (track, via, hole): (f64, f64, f64)) {
    let set = |to: &mut Value, key: &str, value: f64, is_limit: bool| {
        let now = to[key].as_f64();
        if now.is_some_and(|n| n > value) || now.is_none() && !is_limit {
            to[key] = json!(value);
        }
    };
    let classes = &mut settings["net_settings"]["classes"];
    if !classes.is_array() {
        *classes = json!([]);
    }
    if let Some(all) = classes.as_array_mut() {
        // A project that only has classes for its fast signals lacks it.
        if all.iter().all(|c| c["name"] != "Default") {
            all.push(json!({ "name": "Default" }));
        }
        for class in all.iter_mut().filter(|c| c["name"] == "Default") {
            CLASS.into_iter().zip([track, track, via, hole]).for_each(|(key, value)| set(class, key, value, false));
        }
    }
    let rules = &mut settings["board"]["design_settings"]["rules"];
    let limits = [track, track, via, hole, (via - hole) / 2.0];
    for ((key, usual), value) in LIMITS.into_iter().zip(limits) {
        if rules[key].as_f64().unwrap_or(usual) > value {
            rules[key] = json!(value);
        }
    }
}
/// Sizes from usual to fine: tracks with their gaps, vias, and their holes. What a chip needs decides which.
pub(crate) const STEPS: [(f64, f64, f64); 5] = [FINE, (0.1, 0.45, 0.2), (0.1, 0.4, 0.2), (0.1, 0.35, 0.15), (0.09, 0.35, 0.15)];
/// What KiCad gives a project where nobody chose anything: track, gap, via, hole.
const UNTOUCHED: [f64; 4] = [0.2, 0.2, 0.6, 0.3];

/// Whether vias fit between the pins of a field, and a track between those vias.
pub(crate) fn fits(pitch: f64, pad: f64, (track, via, _): (f64, f64, f64), gap: f64) -> bool {
    (pitch * SQRT_2 - pad - via) / 2.0 >= gap - 1e-6 && pitch - via >= track + 2.0 * gap - 1e-6
}

/// Makes tracks and vias as small as the chip with the closest field of pins needs, and says why. Sizes that
/// somebody chose stay; if they are too large, it says that instead.
pub(crate) fn fit_chips(board: &mut Board, roles: &Roles) -> Option<String> {
    let chip = fields(board, roles).into_iter().min_by_key(|f| f.pitch)?;
    let (name, pitch, pad) = (&chip.reference, f64::from(chip.pitch) / 1e6, f64::from(chip.pad) / 1e6);
    let mut settings: Value = serde_json::from_str(&sizes_beside(board)).ok()?;
    let class = settings["net_settings"]["classes"].as_array().and_then(|c| c.iter().find(|c| c["name"] == "Default"));
    let now = |i: usize| class.and_then(|c| c[CLASS[i]].as_f64()).unwrap_or(UNTOUCHED[i]);
    let now = [now(0), now(1), now(2), now(3)];
    if fits(pitch, pad, (now[0], now[2], now[3]), now[1]) {
        return None;
    }
    let step = STEPS.into_iter().find(|s| fits(pitch, pad, *s, s.0));
    let (track, via, hole) = step.unwrap_or(STEPS[STEPS.len() - 1]);
    let sizes = format!("tracks and gaps of {track} mm and vias of {via} mm with holes of {hole} mm");
    let close = format!("the pins of {name} are only {pitch:.2} mm apart");
    if now != UNTOUCHED {
        return Some(format!("The project's sizes are too large to lead all pins of {name} out, as {close}. It would take {sizes}"));
    }
    shrink_to(&mut settings, (track, via, hole));
    let text = match step {
        Some(_) => format!("The board has {sizes}, as {close}"),
        None => format!("The board has {sizes}, the finest that usual factories make. Some inner pins of {name} may still need vias in their pads, as {close}"),
    };
    board.beside.settings = Some(settings.to_string().into());
    Some(text)
}

/// How wide a via of the usual class is, in millimetres.
pub(crate) fn via_width(board: &Board) -> f64 {
    let settings: Value = serde_json::from_str(&sizes_beside(board)).unwrap_or_default();
    let classes = settings["net_settings"]["classes"].as_array();
    let class = classes.and_then(|c| c.iter().find(|c| c["name"] == "Default"));
    class.and_then(|c| c["via_diameter"].as_f64()).unwrap_or(UNTOUCHED[2])
}

/// The settings that a board goes by, as the text of a project file.
pub fn sizes_beside(board: &Board) -> String {
    if let Some(text) = &board.beside.settings {
        return text.to_string();
    }
    ecad_project::settings_beside(&board.path).unwrap_or_else(|| json!({})).to_string()
}

/// Writes the sizes that a board goes by to the project beside it. All else there stays as it is. To be
/// called when the board itself is saved.
pub fn keep_sizes(board: &Board, path: &Path) -> io::Result<()> {
    let Some(ours) = &board.beside.settings else { return Ok(()) };
    let ours: Value = serde_json::from_str(ours)?;
    let file = path.with_extension("kicad_pro");
    let now: Value = match std::fs::read(&file) {
        Ok(text) => serde_json::from_slice(&text)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            json!({ "meta": { "filename": name, "version": 3 } })
        }
        Err(e) => return Err(e),
    };
    let mut new = now.clone();
    let copy = |to: &mut Value, from: &Value, keys: &[&str]| {
        for key in keys {
            match (from.get(key), to.as_object_mut()) {
                (Some(v), _) => to[*key] = v.clone(),
                (None, Some(to)) => drop(to.remove(*key)),
                _ => {}
            }
        }
    };
    // All that a person set counts as a whole.
    if board.beside.is_set {
        if ours["net_settings"].is_object() {
            new["net_settings"] = ours["net_settings"].clone();
        }
        let from = &ours["board"]["design_settings"]["rules"];
        if from.is_object() {
            copy(&mut new["board"]["design_settings"]["rules"], from, &crate::sizes::limit_keys());
        }
        if ours["text_variables"].get(crate::sizes::OLD_SIZES).is_some() || new["text_variables"].is_object() {
            copy(&mut new["text_variables"], &ours["text_variables"], &[crate::sizes::OLD_SIZES]);
        }
    }
    let is_default = |c: &&Value| c["name"] == "Default";
    let classes = ours["net_settings"]["classes"].as_array();
    if let Some(from) = classes.and_then(|c| c.iter().find(is_default)) {
        if !new["net_settings"]["classes"].is_array() {
            new["net_settings"]["classes"] = json!([]);
        }
        let all = new["net_settings"]["classes"].as_array_mut().into_iter();
        for all in all {
            if !all.iter().any(|c| is_default(&c)) {
                all.push(json!({ "name": "Default" }));
            }
            for class in all.iter_mut().filter(|c| c["name"] == "Default") {
                copy(class, from, &CLASS);
            }
        }
    }
    let from = &ours["board"]["design_settings"]["rules"];
    if from.is_object() {
        copy(&mut new["board"]["design_settings"]["rules"], from, &LIMITS.map(|l| l.0));
    }
    if new == now {
        return Ok(());
    }
    // Never leaves half a file behind.
    let beside = file.with_extension("kicad_pro.new");
    std::fs::write(&beside, format!("{new:#}\n"))?;
    std::fs::rename(beside, file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ecad_board::BLANK;

    #[test]
    fn only_sizes_go_to_the_project() {
        let folder = std::env::temp_dir().join(format!("ecad-fine-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (path, file) = (folder.join("p.kicad_pcb"), folder.join("p.kicad_pro"));
        let read = || serde_json::from_slice::<Value>(&std::fs::read(&file).unwrap()).unwrap();
        let mut board = Board::open_as(&path, BLANK).unwrap();
        let usual = sizes_beside(&board);
        let mut fine = json!({ "other": 1 });
        make_fine(&mut fine);
        board.beside.settings = Some(fine.to_string().into());
        let theirs = json!({ "net_settings": { "classes": [{ "name": "Default", "track_width": 0.3, "color": "x" }, { "name": "Power", "track_width": 1.0 }] } });
        std::fs::write(&file, theirs.to_string()).unwrap();

        keep_sizes(&board, &path).unwrap();
        let now = read();
        let classes = &now["net_settings"]["classes"];
        assert_eq!((&classes[0]["track_width"], &classes[0]["color"]), (&json!(0.12), &json!("x")));
        assert_eq!(classes[1]["track_width"], 1.0);
        assert_eq!(now["board"]["design_settings"]["rules"]["min_via_diameter"], 0.45);
        assert!(now.get("other").is_none());

        // A board that goes by what was there before brings that back.
        board.beside.settings = Some(theirs.to_string().into());
        keep_sizes(&board, &path).unwrap();
        assert_eq!(read()["net_settings"], theirs["net_settings"]);
        assert_eq!(usual, "{}");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
