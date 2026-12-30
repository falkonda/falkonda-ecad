//! A server for language models that speaks the Model Context Protocol over standard input and
//! output (`ecad_link::mcp`). It works on a file, or on a design that is open in a window.

use crate::{Outcome, draw};
use ecad_board::Board;
use ecad_geom::{MM, Nm, Pt, pt, round};
use ecad_link::bridge;
use ecad_link::mcp::{self, Answer, Content, Tools, tool};
use ecad_render::{View, look};
use ecad_scene::Scene;
use ecad_schematic::{Classes, Design, Nets};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const INSTRUCTIONS: &str = "Works on a KIND by short scripts. Call `guide` once \
before writing the first script. `run` runs a script; each is one step that `undo` takes back, and \
one with a mistake changes nothing. To correct or tune the last script, send only the changed pieces \
with `edit`. Look at the result with `picture`. Files change only with `save`.";

/// Pixels across a picture.
const WIDTH: u32 = 1400;

/// `ecad serve FILE`. If a window lets an AI work on this file, that one does the work, so that the
/// two don't write over each other.
pub fn run(file: &str) -> Outcome {
    let file = Path::new(file);
    if let Some(folder) = ecad_link::folder().filter(|f| bridge::is_open(f, file)) {
        bridge::run(&folder, Some(file), None)?;
        return Ok(ExitCode::SUCCESS);
    }
    let mut server = Server::open(file)?;
    mcp::serve(&mut server, std::io::stdin().lock(), std::io::stdout().lock())?;
    Ok(ExitCode::SUCCESS)
}

/// `ecad serve`: works on what is open in a window that lets an AI in.
pub fn run_in_window() -> Outcome {
    let folder = ecad_link::folder().ok_or("there is no home folder")?;
    bridge::run(&folder, None, Some(bridge::Starts { kinds: &["board"], make: begin }))?;
    Ok(ExitCode::SUCCESS)
}

/// A new project where the window puts its own.
pub fn begin(_kind: &str, name: &str) -> Result<PathBuf, String> {
    let folder = ecad_finish::home().ok_or("there is no home folder")?;
    ecad_finish::create(&folder.join(name))
}

/// `ecad show FILE`
pub fn show(file: &str) -> Outcome {
    let folder = ecad_link::folder().ok_or("there is no home folder")?;
    ecad_link::window::show(&folder, Path::new(file))?;
    println!("{file} is in the window. It shows each change that is written to the file");
    Ok(ExitCode::SUCCESS)
}

fn tools(work: &Work) -> Vec<Value> {
    let what = work.what();
    let string = |what: &str| json!({"type": "string", "description": what});
    let number = |what: &str| json!({"type": "number", "description": what});
    let piece = json!({"type": "object", "required": ["old", "new"], "properties": {
        "old": string("text that occurs exactly once in the script"),
        "new": string("what replaces it"),
    }});
    let (picture, view, save, target) = match work {
        Work::Board(_) => (
            "A picture of the board: all of it, or the part around x and y.",
            json!({
                "x": number("the middle, in mm as in scripts"),
                "y": number("the middle, in mm as in scripts"),
                "width": number("how many mm to show from left to right, 20 without it"),
                "back": {"type": "boolean", "description": "seen from the back"},
            }),
            "Writes the board to its file.",
            json!({"as": string("a new file name in the same folder, to leave the board's own file as it is")}),
        ),
        Work::Sheets(_) => (
            "A picture of a sheet: all of it, or the part around x and y.",
            json!({
                "sheet": string("its name, the top one without it"),
                "x": number("the middle, in grid steps as in scripts"),
                "y": number("the middle, in grid steps as in scripts"),
                "width": number("how many steps to show from left to right, 80 without it"),
            }),
            "Writes the sheets that changed to their files.",
            json!({}),
        ),
    };
    vec![
        tool("guide", "How to write the scripts. Read it once before the first script.", json!({}), json!([])),
        tool(
            "run",
            &format!("Runs a script on the {what} and returns what it prints, or its mistakes with their lines and how to fix them."),
            json!({"script": string("the script")}),
            json!(["script"]),
        ),
        tool(
            "edit",
            "Changes the script that was sent last and runs it again, in place of what it did before.",
            json!({"edits": {"type": "array", "items": piece}}),
            json!(["edits"]),
        ),
        tool("undo", &format!("Takes back the last script that changed the {what}."), json!({}), json!([])),
        tool("picture", picture, view, json!([])),
        tool("save", save, target, json!([])),
        tool("reload", "Reads the files again. Changes that were not saved are lost.", json!({}), json!([])),
    ]
}

/// What the scripts work on.
enum Work {
    Board(Box<Board>),
    Sheets(Box<Design>),
}

impl Work {
    fn what(&self) -> &'static str {
        match self {
            Work::Board(_) => "board",
            Work::Sheets(_) => "schematic",
        }
    }

    fn run(&mut self, script: &str) -> ecad_script::Answer {
        match self {
            Work::Board(b) => ecad_script::run(b, script, &[]),
            Work::Sheets(d) => ecad_script::run_on_sheets(d, script, 0, &[]),
        }
    }

    /// The name of the step that was taken back.
    fn undo(&mut self) -> Option<String> {
        match self {
            Work::Board(b) => b.undo(),
            Work::Sheets(d) => d.undo().map(|(_, label)| label),
        }
    }

    fn redo(&mut self) {
        match self {
            Work::Board(b) => drop(b.redo()),
            Work::Sheets(d) => drop(d.redo()),
        }
    }

    /// The files, with what they should hold.
    fn files(&self, file: &Path) -> Files {
        match self {
            Work::Board(b) => vec![(file.to_owned(), b.doc.write(Default::default()))],
            Work::Sheets(d) => {
                d.pages.iter().map(|(path, p)| (path.clone(), p.doc.write(Default::default()))).collect()
            }
        }
    }
}

/// The middle and width that a picture is asked for, as in scripts.
fn asked(arguments: &Value) -> Result<(Option<[f64; 2]>, Option<f64>), String> {
    let number = |k: &str| arguments[k].as_f64().filter(|v| v.is_finite());
    let middle = match (number("x"), number("y")) {
        (Some(x), Some(y)) => Some([x, y]),
        (None, None) => None,
        _ => return Err("picture needs both x and y, or neither".to_owned()),
    };
    Ok((middle, number("width")))
}

/// How many nanometres that is.
fn wide(width: Option<f64>, usual: f64, unit: Nm) -> f64 {
    width.unwrap_or(usual).clamp(0.1, 2000.0) * f64::from(unit)
}

/// A PNG of a board, as the tool `picture` describes it: `x`, `y`, `width` and `back`.
pub fn picture_of_board(board: &Board, arguments: &Value) -> Answer {
    let (middle, width) = asked(arguments)?;
    let at = middle.map(|[x, y]| (in_file(ecad_script::origin(board), x, y), wide(width, 20.0, MM)));
    let scene = ecad_scene::build(board);
    let flipped = arguments["back"].as_bool().unwrap_or(false);
    let paints = look::layers(&scene, flipped);
    picture(&scene, at, flipped, look::BACKGROUND, &paints)
}

/// The same of a sheet: `sheet`, `x`, `y` and `width`.
pub fn picture_of_sheet(design: &Design, arguments: &Value) -> Answer {
    let (middle, width) = asked(arguments)?;
    let sheet = arguments["sheet"].as_str().map_or(Ok(0), |s| ecad_script::sheet_named(design, s))?;
    let at = middle.map(|m| ecad_script::place_on_sheet(design, sheet, m)).transpose()?;
    let at = at.map(|p| (p, wide(width, 80.0, ecad_script::STEP)));
    let classes = Classes::new(design, &Nets::new(design));
    let scene = ecad_scene::build_page(design, &classes, sheet);
    picture(&scene, at, false, look::PAPER, &look::inks(&scene))
}

fn picture(
    scene: &Scene,
    part: Option<(Pt, f64)>,
    flipped: bool,
    paper: [f32; 4],
    paints: &[ecad_render::Paint],
) -> Answer {
    let mut view = match part {
        Some((center, width)) => View {
            center,
            scale: f64::from(WIDTH) / width,
            flipped: false,
            width: WIDTH,
            height: WIDTH * 5 / 8,
            thinnest: 1.0,
        },
        None => {
            let (w, h) = scene.bounds.size();
            let height = f64::from(WIDTH) * h.max(1) as f64 / w.max(1) as f64;
            let mut view = View::fit(scene.bounds, WIDTH, (height as u32).clamp(200, WIDTH));
            view.thinnest = 1.0;
            view
        }
    };
    view.flipped = flipped;
    let pixels = ecad_render::image(scene, &view, paper, paints);
    let png = draw::png(&pixels, view.width, view.height).map_err(|e| format!("cannot draw here: {e}"))?;
    Ok(Content::Picture(png))
}

/// A script with pieces of it replaced, as the tool `edit` describes it.
pub fn edited(script: &str, edits: &Value) -> Result<String, String> {
    let Some(edits) = edits.as_array().filter(|e| !e.is_empty()) else {
        return Err("edits must be a list of {old,new}".to_owned());
    };
    let mut script = script.to_owned();
    for (i, e) in edits.iter().enumerate() {
        let n = i + 1;
        let (Some(old), Some(new)) = (e["old"].as_str(), e["new"].as_str()) else {
            return Err(format!("edit {n} needs old and new"));
        };
        match script.matches(old).count() {
            1 if !old.is_empty() => script = script.replacen(old, new, 1),
            0 => return Err(format!("edit {n}: the last script does not have this text\n  fix: copy it exactly, or send the script again with run")),
            _ => return Err(format!("edit {n}: the text occurs more than once\n  fix: give more of the text around it")),
        }
    }
    Ok(script)
}

/// The script that was sent last.
struct Last {
    text: String,
    /// The board or schematic has what it did, or what an earlier wording of it did.
    done: bool,
}

/// A file when it was read or written.
struct Held {
    file: PathBuf,
    text: String,
    /// How we would write it, which may be laid out in another way.
    ours: String,
}

struct Server {
    file: PathBuf,
    on_disk: Vec<Held>,
    work: Work,
    last: Option<Last>,
}

impl Tools for Server {
    fn instructions(&self) -> String {
        let (kind, what) = match self.work {
            Work::Board(_) => ("printed circuit board", "board"),
            Work::Sheets(_) => ("schematic, all its sheets together,", "schematic"),
        };
        format!("{} The {what} is {}.", INSTRUCTIONS.replace("KIND", kind), name(&self.file))
    }

    fn list(&self) -> Vec<Value> {
        tools(&self.work)
    }

    fn call(&mut self, tool: &str, arguments: &Value) -> Option<Answer> {
        Some(match tool {
            "guide" => Ok(text(match self.work {
                Work::Board(_) => ecad_script::GUIDE,
                Work::Sheets(_) => ecad_script::SHEET_GUIDE,
            })),
            "run" => match arguments["script"].as_str() {
                Some(s) => {
                    self.last = Some(Last { text: s.to_owned(), done: false });
                    self.run_last()
                }
                None => Err("run needs the script".to_owned()),
            },
            "edit" => self.edit(&arguments["edits"]),
            "undo" => self.undo(),
            "picture" => self.picture(arguments),
            "save" => self.save(&arguments["as"]),
            "reload" => self.reload(),
            _ => return None,
        })
    }
}

impl Server {
    fn open(file: &Path) -> Result<Server, String> {
        let (work, on_disk) = read(file)?;
        Ok(Server { file: file.to_owned(), on_disk, work, last: None })
    }

    fn run_last(&mut self) -> Answer {
        let Some(last) = &mut self.last else { return Err("there is no script yet".to_owned()) };
        let took_back = last.done && self.work.undo().is_some();
        let answer = self.work.run(&last.text);
        if !answer.ok {
            // A script with a mistake changes nothing, so what its earlier wording did comes back.
            if took_back {
                self.work.redo();
                return Err(format!(
                    "{}the {} has what the script did before this edit",
                    answer.text,
                    self.work.what()
                ));
            }
            return Err(answer.text);
        }
        last.done = answer.changed;
        let note = if answer.changed { "changed, not saved yet" } else { "" };
        Ok(text(&format!("{}{note}", answer.text)))
    }

    fn edit(&mut self, edits: &Value) -> Answer {
        let Some(last) = &mut self.last else {
            return Err("there is no script to edit\n  fix: send one with run".to_owned());
        };
        last.text = edited(&last.text, edits)?;
        self.run_last()
    }

    fn undo(&mut self) -> Answer {
        let label = self.work.undo().ok_or("there is nothing to undo")?;
        if let Some(last) = &mut self.last {
            last.done = false;
        }
        Ok(text(&format!("took back: {label}")))
    }

    fn picture(&self, arguments: &Value) -> Answer {
        match &self.work {
            Work::Board(b) => picture_of_board(b, arguments),
            Work::Sheets(d) => picture_of_sheet(d, arguments),
        }
    }

    fn save(&mut self, other: &Value) -> Answer {
        let new = self.work.files(&self.file);
        if let Some(other) = other.as_str() {
            let (Work::Board(_), [(_, new)]) = (&self.work, new.as_slice()) else {
                return Err("a schematic can have several files, so it is saved without as".to_owned());
            };
            return self.save_as(other, new);
        }
        let held = |file: &Path| self.on_disk.iter().find(|h| h.file == file);
        let changed: Files =
            new.into_iter().filter(|(file, new)| held(file).is_none_or(|h| h.ours != *new)).collect();
        // Somebody else, such as KiCad, may have saved a file in the meantime.
        for Held { file, text, .. } in &self.on_disk {
            if std::fs::read_to_string(file).is_ok_and(|now| now != *text) {
                let other_way = if self.work.what() == "board" { "save as another file, or " } else { "" };
                return Err(format!(
                    "{} was changed by another program since it was read here\n  fix: {other_way}reload and run the scripts again",
                    name(file)
                ));
            }
        }
        if changed.is_empty() {
            return Ok(text("nothing changed"));
        }
        let names: Vec<String> = changed.iter().map(|(file, _)| name(file)).collect();
        let all: Vec<PathBuf> = self.on_disk.iter().map(|h| h.file.clone()).collect();
        crate::files::keep(&self.file, &all);
        for (file, new) in changed {
            write(&file, &new).map_err(|e| format!("cannot write {}: {e}", name(&file)))?;
            self.on_disk.retain(|h| h.file != file);
            self.on_disk.push(Held { file, text: new.clone(), ours: new });
        }
        Ok(text(&format!("saved {}", names.join(", "))))
    }

    fn save_as(&self, other: &str, new: &str) -> Answer {
        let is_plain = Path::new(other).file_name().is_some_and(|n| n == other)
            && !other.contains(['/', '\\', ':'])
            && other.ends_with(".kicad_pcb");
        if !is_plain {
            return Err("as must be a plain file name that ends in .kicad_pcb".to_owned());
        }
        let file = self.file.with_file_name(other);
        if file.exists() {
            return Err(format!("{other} exists already\n  fix: use another name"));
        }
        write(&file, new).map_err(|e| format!("cannot write {other}: {e}"))?;
        Ok(text(&format!("saved {other}")))
    }

    fn reload(&mut self) -> Answer {
        (self.work, self.on_disk) = read(&self.file)?;
        self.last = None;
        Ok(text(&format!("read {} again", name(&self.file))))
    }
}

type Files = Vec<(PathBuf, String)>;

fn read(file: &Path) -> Result<(Work, Vec<Held>), String> {
    let cannot = |e: &dyn std::fmt::Display| format!("{}: {e}", file.display());
    let work = if file.extension().is_some_and(|e| e == "kicad_sch") {
        Work::Sheets(Box::new(Design::load(file).map_err(|e| cannot(&e))?))
    } else {
        Work::Board(Box::new(Board::open(file).map_err(|e| cannot(&e))?))
    };
    let held = work.files(file).into_iter().map(|(file, ours)| {
        let text = std::fs::read_to_string(&file).map_err(|e| cannot(&e))?;
        Ok(Held { file, text, ours })
    });
    let held = held.collect::<Result<_, String>>()?;
    Ok((work, held))
}

/// Replaces a file in one step, so that a failure half way leaves the old one.
fn write(file: &Path, text: &str) -> std::io::Result<()> {
    let new = file.with_file_name(format!(".{}.{}.new", name(file), std::process::id()));
    let put = || {
        std::fs::write(&new, text)?;
        if let Ok(m) = std::fs::metadata(file) {
            std::fs::set_permissions(&new, m.permissions())?;
        }
        std::fs::rename(&new, file)
    };
    let done = put();
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    done
}

fn name(file: &Path) -> String {
    file.file_name().unwrap_or(file.as_os_str()).to_string_lossy().into_owned()
}

/// From the millimetres of scripts, with y up, to the place in the file.
fn in_file(origin: Pt, x: f64, y: f64) -> Pt {
    let nm = |mm: f64| round(mm.clamp(-2000.0, 2000.0) * MM as f64);
    pt(origin.x.saturating_add(nm(x)), origin.y.saturating_sub(nm(y)))
}

fn text(t: &str) -> Content {
    Content::Text(t.to_owned())
}
