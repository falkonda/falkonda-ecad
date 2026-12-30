//! The side of the AI program: finds the doors that are open, and passes on what is asked.

use crate::door::line;
use crate::mcp::{Answer, Content, Tools, from_base64, serve, tool};
use crate::window;
use serde_json::{Value, json};
use std::io::{BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

const INSTRUCTIONS: &str = "Falkonda is a program for circuit boards and 3D parts. A person has a design \
open in its window and watches while you work on it. If they want something new, begin with `new`, and write no \
files for it elsewhere, as they want to watch it grow here. Else begin with `look`: it tells what is open, what \
the person looks at and what they selected. Read `guide` once for each kind of design before the first \
script. Work with `run` in small steps that each do one thing, as the person sees every step appear, and \
say with `says` in a few plain words what it does. The person can look around, change things by hand, take \
your steps back or stop you at any time: `look` tells you what changed. Look at the result with \
`picture`. Leave saving to the person unless they ask you to.";

/// The largest answer: a picture.
const LARGEST: u64 = 64 << 20;
const PATIENCE: Duration = Duration::from_secs(5);

const NOBODY: &str = "no design is open to you in Falkonda\n  fix: use `new` for something new, or `open` for a file. \
If their design is open already, ask the person to press the star at the top right there, then 'Let an AI in'";

/// A door as its file tells of it.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Known {
    file: PathBuf,
    port: u16,
    key: String,
    proof: String,
    title: String,
    kinds: Vec<String>,
    files: Vec<PathBuf>,
    opens: Vec<String>,
}

impl Known {
    fn read(file: PathBuf) -> Option<Known> {
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&file).ok()?).ok()?;
        let word = |k: &str| Some(v[k].as_str()?.to_owned());
        let words = |k: &str| -> Vec<String> {
            v[k].as_array().into_iter().flatten().filter_map(|w| Some(w.as_str()?.to_owned())).collect()
        };
        Some(Known {
            port: v["port"].as_u64()?.try_into().ok()?,
            key: word("key")?,
            proof: word("proof")?,
            title: word("title")?,
            kinds: words("kinds"),
            opens: words("opens"),
            files: words("files").into_iter().map(PathBuf::from).collect(),
            file,
        })
    }

    fn connect(&self, program: &str) -> std::io::Result<Way> {
        let at = SocketAddr::from((Ipv4Addr::LOCALHOST, self.port));
        let mut to = TcpStream::connect_timeout(&at, PATIENCE)?;
        to.set_nodelay(true)?;
        writeln!(to, "{}", json!({"key": self.key, "program": program}))?;
        // The limit belongs to the end that reads: on Windows each clone has its own.
        let mut from = BufReader::new(to.try_clone()?);
        from.get_ref().set_read_timeout(Some(PATIENCE))?;
        let first = line(&mut from, 4 << 10)?.unwrap_or_default();
        let first: Value = serde_json::from_str(&first).unwrap_or_default();
        // The window may have ended, and another program has its port now.
        if first["proof"].as_str() != Some(&self.proof) {
            return Err(std::io::ErrorKind::ConnectionRefused.into());
        }
        // From here on a person may have to answer first.
        from.get_ref().set_read_timeout(None)?;
        Ok(Way { from, to })
    }
}

/// A connection to a window.
struct Way {
    from: BufReader<TcpStream>,
    to: TcpStream,
}

impl Way {
    fn ask(&mut self, tool: &str, arguments: &Value) -> std::io::Result<Answer> {
        writeln!(self.to, "{}", json!({"tool": tool, "arguments": arguments}))?;
        let answer = line(&mut self.from, LARGEST)?.ok_or(std::io::ErrorKind::UnexpectedEof)?;
        let answer: Value = serde_json::from_str(&answer)?;
        let word = |k: &str| answer[k].as_str();
        Ok(match (word("text"), word("picture").and_then(from_base64)) {
            (Some(text), _) => Ok(Content::Text(text.to_owned())),
            (_, Some(png)) => Ok(Content::Picture(png)),
            _ => Err(word("error").unwrap_or("the window gave no answer").to_owned()),
        })
    }
}

/// All doors that seem to be open, the same order each time.
fn doors(folder: &Path) -> Vec<Known> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path());
    let files = files.filter(|f| f.extension().is_some_and(|e| e == "json"));
    let mut all: Vec<Known> = files.filter_map(Known::read).collect();
    all.sort_by(|a, b| (&a.title, &a.file).cmp(&(&b.title, &b.file)));
    all
}

/// Whether a window shows this file.
pub(crate) fn is_shown(folder: &Path, file: &Path) -> bool {
    doors(folder).iter().any(|d| d.files.iter().any(|f| f == file) && d.connect_test())
}

/// Whether a window lets an AI work on this file right now.
pub fn is_open(folder: &Path, file: &Path) -> bool {
    let Ok(file) = dunce::canonicalize(file) else { return false };
    doors(folder).iter().any(|d| d.opens.is_empty() && d.files.contains(&file) && d.connect_test())
}

impl Known {
    /// Whether somebody listens there. Nobody is asked anything by that.
    fn connect_test(&self) -> bool {
        let at = SocketAddr::from((Ipv4Addr::LOCALHOST, self.port));
        TcpStream::connect_timeout(&at, PATIENCE).is_ok()
    }
}

pub(crate) struct Bridge {
    folder: PathBuf,
    /// Only the design with this file.
    only: Option<PathBuf>,
    program: String,
    ways: Vec<(Known, Way)>,
    starts: Option<Starts>,
}

/// How something new begins.
pub struct Starts {
    /// What there can be: "board" or "part".
    pub kinds: &'static [&'static str],
    /// Makes one with this kind and name, and gives its file.
    pub make: fn(&str, &str) -> Result<PathBuf, String>,
}

impl Bridge {
    pub(crate) fn new(folder: PathBuf, only: Option<PathBuf>, program: String) -> Bridge {
        Bridge { folder, only, program, ways: Vec::new(), starts: None }
    }

    /// The doors of windows that can open this file.
    pub(crate) fn houses(&self, file: &Path) -> Vec<Known> {
        let end = file.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let mut all = self.open();
        all.retain(|d| d.opens.contains(&end));
        // The one that shows it already comes first.
        all.sort_by_key(|d| !d.files.iter().any(|f| f == file));
        all
    }

    /// Shows a file in a window, and says how to go on with it.
    fn show(&mut self, file: &Path, words: &str) -> Answer {
        window::show_to(&self.folder, file, window::program().as_deref(), true)?;
        let file = dunce::canonicalize(file).map_err(|e| e.to_string())?;
        let known = doors(&self.folder).into_iter().find(|d| d.opens.is_empty() && d.files.contains(&file));
        let known = known.ok_or("it is open in Falkonda, but no AI may come in there\n  fix: ask the person to press the star at the top right and then 'Let an AI in'")?;
        let kinds = known.kinds.join(" and ");
        Ok(Content::Text(format!("{words} The person sees it in Falkonda now. It has: {kinds}. Use design=\"{}\" from here on", file.display())))
    }

    fn begin(&mut self, arguments: &Value) -> Answer {
        let starts = self.starts.as_ref().ok_or("this program cannot begin anything new")?;
        let kind = arguments["kind"].as_str().unwrap_or_default();
        if !starts.kinds.contains(&kind) {
            return Err(format!("kind has to be one of: {}", starts.kinds.join(", ")));
        }
        let name = arguments["name"].as_str().unwrap_or_default().trim();
        if name.is_empty() || name.len() > 80 || name.starts_with('.') || name.contains(|c: char| c.is_control() || "/\\:*?\"<>|".contains(c)) {
            return Err("name has to be a short name that can also be one of a file".to_owned());
        }
        let file = (starts.make)(kind, name)?;
        self.show(&file, &format!("Made '{name}' in {}.", file.display()))
    }

    /// The doors to choose from, without those that nobody listens behind any more.
    fn open(&self) -> Vec<Known> {
        let mut all = doors(&self.folder);
        if let Some(only) = &self.only {
            all.retain(|d| d.files.contains(only));
        }
        let is_known = |d: &Known| self.ways.iter().any(|(k, _)| k.file == d.file && k.port == d.port);
        all.retain(|d| {
            let is_there = is_known(d) || d.connect_test();
            if !is_there {
                // Its window ended without tidying up.
                let _ = std::fs::remove_file(&d.file);
            }
            is_there
        });
        all
    }

    fn choose(&self, name: Option<&str>) -> Result<Known, String> {
        let mut all = self.open();
        all.retain(|d| d.opens.is_empty());
        if let Some(name) = name {
            let matches = |d: &Known| d.title == name || d.files.iter().any(|f| f.ends_with(name));
            if !all.iter().any(matches) {
                return Err(match all.is_empty() {
                    true => NOBODY.to_owned(),
                    false => format!("no design '{name}' is open to you\n  fix: {}", listed(&all)),
                });
            }
            all.retain(matches);
        }
        match all.len() {
            0 => Err(NOBODY.to_owned()),
            1 => Ok(all.remove(0)),
            _ => Err(format!("several designs are open\n  fix: name one of them with `design`. {}", listed(&all))),
        }
    }

    fn pass(&mut self, tool: &str, arguments: &Value) -> Answer {
        let door = self.choose(arguments["design"].as_str())?;
        self.pass_to(door, tool, arguments)
    }

    pub(crate) fn pass_to(&mut self, door: Known, tool: &str, arguments: &Value) -> Answer {
        let known = self.ways.iter().position(|(k, _)| k.file == door.file && k.port == door.port);
        if let Some(i) = known {
            if let Ok(answer) = self.ways[i].1.ask(tool, arguments) {
                return answer;
            }
            // Whether the window did it before it went is not known, so it is not asked twice.
            self.ways.remove(i);
            return Err("the window closed the connection\n  fix: call look to see how things are".to_owned());
        }
        let gone = |_| NOBODY.to_owned();
        let mut way = door.connect(&self.program).map_err(gone)?;
        let answer = way.ask(tool, arguments).map_err(gone)?;
        self.ways.push((door, way));
        answer
    }
}

fn listed(doors: &[Known]) -> String {
    let one = |d: &Known| format!("'{}' ({})", d.title, d.kinds.join(" and "));
    format!("Open are {}", doors.iter().map(one).collect::<Vec<_>>().join(", "))
}

impl Tools for Bridge {
    fn instructions(&self) -> String {
        INSTRUCTIONS.to_owned()
    }

    fn meet(&mut self, program: &str) {
        program.clone_into(&mut self.program);
    }

    fn list(&self) -> Vec<Value> {
        let string = |what: &str| json!({"type": "string", "description": what});
        let number = |what: &str| json!({"type": "number", "description": what});
        let on = json!({"type": "string", "enum": ["board", "schematic", "part"],
            "description": "which half of the design, as `look` tells: board or schematic, or part for a 3D part"});
        let design = string("the name of the design, only if several are open");
        let piece = json!({"type": "object", "required": ["old", "new"], "properties": {
            "old": string("text that occurs exactly once in the script"),
            "new": string("what replaces it"),
        }});
        let says = string("what this step does, in a few plain words for the person who watches, such as 'Move the USB plug to the edge'");
        let mut all = vec![
            tool(
                "look",
                "What is open in the window, what the person looks at, what they selected, and what they changed or took back since your last step.",
                json!({"design": design}),
                json!([]),
            ),
            tool("guide", "How to write the scripts for a board, a schematic or a part. Read it once before the first script.", json!({"on": on, "design": design}), json!(["on"])),
            tool(
                "run",
                "Runs a script on the open design. The person sees at once what it changed. Returns what it prints, or its mistakes with their lines and how to fix them; with a mistake nothing changes. Each script is one step that can be taken back.",
                json!({"on": on, "says": says, "script": string("the script"), "design": design}),
                json!(["on", "says", "script"]),
            ),
            tool(
                "edit",
                "Changes the script that you ran last and runs it again, in place of what it did before.",
                json!({"edits": {"type": "array", "items": piece}, "design": design}),
                json!(["edits"]),
            ),
            tool("undo", "Takes back your last step, if nobody changed the design since.", json!({"design": design}), json!([])),
            tool(
                "picture",
                "A picture of the design as it is now: all of it, or what lies around x and y. It does not move what the person sees.",
                json!({
                    "on": on,
                    "sheet": string("only for a schematic: the name of the sheet, the top one without it"),
                    "x": number("the middle, as in scripts"),
                    "y": number("the middle, as in scripts"),
                    "width": number("how much to show from left to right: mm on a board, steps of the grid on a schematic"),
                    "back": {"type": "boolean", "description": "only for a board: seen from the back"},
                    "from": {"type": "string", "enum": ["corner", "top", "bottom", "front", "back", "left", "right"],
                        "description": "only for a part, which is always shown whole: from where it is seen, from a corner without it"},
                    "design": design,
                }),
                json!(["on"]),
            ),
            tool("save", "Saves the design to its files. Only if the person asked for it.", json!({"design": design}), json!([])),
        ];
        if let Some(starts) = &self.starts {
            all.push(tool(
                "new",
                "Begins a new design and opens it in Falkonda, where the person watches it grow. Starts Falkonda if it is not open. A board begins with an empty schematic and an empty board.",
                json!({
                    "kind": {"type": "string", "enum": starts.kinds, "description": "board for a circuit with its board, part for a 3D part"},
                    "name": string("what it is called, in a few plain words, such as 'Garden light'"),
                }),
                json!(["kind", "name"]),
            ));
            all.push(tool(
                "open",
                "Opens a design in Falkonda that is a file on this computer already, so that the person sees it and you can work on it.",
                json!({"file": string("the whole path of the file")}),
                json!(["file"]),
            ));
        }
        // Programs ask the person less often about what changes nothing.
        for t in &mut all {
            let looks = ["look", "guide", "picture", "open"].contains(&t["name"].as_str().unwrap_or_default());
            t["annotations"] = json!({"readOnlyHint": looks, "destructiveHint": false, "openWorldHint": false});
        }
        all
    }

    fn call(&mut self, tool: &str, arguments: &Value) -> Option<Answer> {
        if self.starts.is_some() && tool == "new" {
            return Some(self.begin(arguments));
        }
        if self.starts.is_some() && tool == "open" {
            let file = PathBuf::from(arguments["file"].as_str().unwrap_or_default());
            return Some(self.show(&file, "It is open."));
        }
        let is_known = ["look", "guide", "run", "edit", "undo", "picture", "save"].contains(&tool);
        is_known.then(|| self.pass(tool, arguments))
    }
}

/// Speaks with an AI program over standard input and output until it ends. `only` is a file of the
/// design that it is to work on; without it, it may work on any that a person opens to it.
pub fn run(folder: &Path, only: Option<&Path>, starts: Option<Starts>) -> std::io::Result<()> {
    let only = only.map(dunce::canonicalize).transpose()?;
    // Who is there for one design has nothing to do with others.
    let starts = starts.filter(|_| only.is_none());
    let mut bridge = Bridge { starts, ..Bridge::new(folder.to_owned(), only, String::new()) };
    serve(&mut bridge, std::io::stdin().lock(), std::io::stdout().lock())
}

/// The same over any input and output, for tests.
pub fn run_over(
    folder: &Path,
    input: impl std::io::BufRead,
    output: impl Write,
) -> std::io::Result<()> {
    let mut bridge = Bridge::new(folder.to_owned(), None, String::new());
    serve(&mut bridge, input, output)
}
