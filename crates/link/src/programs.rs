//! The AI programs of this computer, and how each one gets to know us. Nothing is changed in any of
//! them unless a person presses its button.

use serde_json::{Value, json};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// What we are called in their lists.
pub const NAME: &str = "falkonda";

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Program {
    pub name: &'static str,
    /// It has to be started again to know us.
    pub restarts: bool,
    how: How,
    /// Where it lists its servers.
    list: PathBuf,
}

#[derive(Clone, PartialEq, Eq, Debug)]
enum How {
    /// Its own command adds us. The words before ours, and those that take us away.
    Command { program: PathBuf, add: &'static [&'static str], remove: &'static [&'static str] },
    /// We write ourselves into its list, which is JSON.
    List,
}

/// The programs that are installed. `home` is the folder of the person.
pub fn found(home: &Path) -> Vec<Program> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let roaming = std::env::var_os("APPDATA").map(PathBuf::from);
    found_in(home, &path, roaming.as_deref())
}

fn found_in(home: &Path, path: &OsString, roaming: Option<&Path>) -> Vec<Program> {
    // A window that was started from a menu often knows fewer folders than a terminal.
    let usual = [".local/bin", ".claude/local", ".npm-global/bin", ".bun/bin", ".volta/bin"];
    let mut folders: Vec<PathBuf> = std::env::split_paths(path).collect();
    folders.extend(usual.iter().map(|f| home.join(f)));
    folders.extend(["/usr/local/bin", "/opt/homebrew/bin"].map(PathBuf::from));
    folders.extend(roaming.map(|r| r.join("npm")));
    let endings: &[&str] = if cfg!(windows) { &[".exe", ".cmd"] } else { &[""] };
    let command = |name: &str| {
        let files = folders.iter().flat_map(|f| endings.iter().map(move |e| f.join(format!("{name}{e}"))));
        files.into_iter().find(|f| f.is_file())
    };
    let own = |name, program: &str, add, remove, list: &str| {
        let program = command(program)?;
        Some(Program { name, restarts: true, how: How::Command { program, add, remove }, list: home.join(list) })
    };
    let desktop = if cfg!(windows) {
        roaming.map(|r| r.join("Claude"))
    } else if cfg!(target_os = "macos") {
        Some(home.join("Library/Application Support/Claude"))
    } else {
        Some(home.join(".config/Claude"))
    };
    let listed = |name, folder: Option<PathBuf>, file: &str| {
        let folder = folder.filter(|f| f.is_dir())?;
        Some(Program { name, restarts: true, how: How::List, list: folder.join(file) })
    };
    [
        own(
            "Claude Code",
            "claude",
            &["mcp", "add", "--scope", "user", NAME, "--"],
            &["mcp", "remove", "--scope", "user", NAME],
            ".claude.json",
        ),
        listed("Claude Desktop", desktop, "claude_desktop_config.json"),
        own("Codex", "codex", &["mcp", "add", NAME, "--"], &["mcp", "remove", NAME], ".codex/config.toml"),
        own(
            "Gemini CLI",
            "gemini",
            &["mcp", "add", "--scope", "user", NAME],
            &["mcp", "remove", "--scope", "user", NAME],
            ".gemini/settings.json",
        ),
        listed("Cursor", Some(home.join(".cursor")), "mcp.json"),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// What people call a program that gives itself such a name.
pub fn known_as(name: &str) -> &str {
    let all = [
        ("claude-code", "Claude Code"),
        ("claude-ai", "Claude Desktop"),
        ("codex", "Codex"),
        ("gemini-cli", "Gemini CLI"),
        ("cursor", "Cursor"),
    ];
    all.iter().find(|(start, _)| name.starts_with(start)).map_or(name, |known| known.1)
}

/// What to enter by hand in any other program.
pub fn by_hand(server: &[String]) -> String {
    let whole = json!({"mcpServers": {NAME: entry(server)}});
    serde_json::to_string_pretty(&whole).unwrap_or_default()
}

fn entry(server: &[String]) -> Value {
    let (command, args) = server.split_first().map_or((String::new(), &[][..]), |(c, a)| (c.clone(), a));
    json!({"command": command, "args": args})
}

/// What went wrong, in words for a person.
type Trouble = String;

impl Program {
    /// Whether it lists us, started as `server`.
    pub fn knows(&self, server: &[String]) -> bool {
        let text = std::fs::read_to_string(&self.list).unwrap_or_default();
        if self.list.extension().is_some_and(|e| e == "toml") {
            return toml_entry(&text).is_some_and(|e| server.first().is_some_and(|c| e.contains(&quoted(c))));
        }
        let list: Value = serde_json::from_str(&text).unwrap_or_default();
        let ours = &list["mcpServers"][NAME];
        let wanted = entry(server);
        ours["command"] == wanted["command"] && ours["args"] == wanted["args"]
    }

    /// Makes it know us, started as `server`. May take some seconds.
    pub fn connect(&self, server: &[String]) -> Result<(), Trouble> {
        if self.knows(server) {
            return Ok(());
        }
        match &self.how {
            How::List => write_entry(&self.list, server)?,
            How::Command { program, add, remove } => {
                // It refuses a name that it has already, such as that of an older place of ours.
                let _ = run(program, remove, &[]);
                run(program, add, server)?;
            }
        }
        match self.knows(server) {
            true => Ok(()),
            false => Err(format!("{} did not keep it", self.name)),
        }
    }
}

fn quoted(word: &str) -> String {
    Value::from(word).to_string()
}

/// The lines about us in a list of Codex. A path of Windows may stand in it between single quotes.
fn toml_entry(text: &str) -> Option<String> {
    let head = format!("[mcp_servers.{NAME}]");
    let mut lines = text.lines().skip_while(|l| l.trim() != head);
    lines.next()?;
    let own: Vec<String> = lines.take_while(|l| !l.trim_start().starts_with('[')).map(|l| {
        // As between double quotes.
        let mut parts = l.splitn(3, '\'');
        match (parts.next(), parts.next(), parts.next()) {
            (Some(a), Some(word), Some(rest)) => format!("{a}{}{rest}", quoted(word)),
            _ => l.to_owned(),
        }
    }).collect();
    Some(own.join("\n"))
}

fn run(program: &Path, words: &[&str], server: &[String]) -> Result<(), Trouble> {
    let mut command = Command::new(program);
    command.args(words).args(server).stdin(Stdio::null());
    #[cfg(windows)]
    // Else a black window flashes up.
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    // Its own list is meant, not that of a project we may stand in.
    command.current_dir(std::env::temp_dir());
    let done = command.output().map_err(|e| format!("it could not be started: {e}"))?;
    if done.status.success() {
        return Ok(());
    }
    let said = [done.stderr, done.stdout].map(|t| String::from_utf8_lossy(&t).trim().to_owned());
    let line = said.iter().flat_map(|t| t.lines()).find(|l| !l.trim().is_empty());
    Err(line.unwrap_or("it gave no reason").chars().take(160).collect())
}

/// Puts us into a list. All else in it stays as it is, letter by letter if that is possible.
fn write_entry(list: &Path, server: &[String]) -> Result<(), Trouble> {
    let old = match std::fs::read_to_string(list) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("its list cannot be read: {e}")),
    };
    let new = with_entry(&old, server).ok_or("its list has a form that we don't know, so nothing was changed")?;
    // A link stays a link.
    let list = dunce::canonicalize(list).unwrap_or_else(|_| list.to_owned());
    let beside = list.with_extension(format!("{}.new", std::process::id()));
    let put = || {
        std::fs::write(&beside, &new)?;
        if let Ok(m) = std::fs::metadata(&list) {
            std::fs::set_permissions(&beside, m.permissions())?;
        }
        std::fs::rename(&beside, &list)
    };
    put().map_err(|e| {
        let _ = std::fs::remove_file(&beside);
        format!("its list cannot be written: {e}")
    })
}

fn with_entry(old: &str, server: &[String]) -> Option<String> {
    let old = if old.trim().is_empty() { "{}" } else { old };
    let before: Value = serde_json::from_str(old).ok()?;
    let mut wanted = before.clone();
    let all = wanted.as_object_mut()?;
    let servers = all.entry("mcpServers").or_insert_with(|| json!({})).as_object_mut()?;
    let had = servers.insert(NAME.to_owned(), entry(server)).is_some();
    if !had {
        // Right after the brace that it belongs behind.
        let own = format!("{}: {}", quoted(NAME), entry(server));
        let after = |at: usize, words: &str, is_last: bool| {
            let comma = if is_last { "" } else { "," };
            format!("{}\n  {words}{comma}{}", &old[..at], &old[at..])
        };
        let found = old.match_indices("\"mcpServers\"").filter_map(|(at, name)| {
            let rest = &old[at + name.len()..];
            let brace = rest.trim_start().strip_prefix(':')?.trim_start().strip_prefix('{')?;
            Some(old.len() - brace.len())
        });
        let servers = before["mcpServers"].as_object();
        let top = before.as_object()?.is_empty();
        let whole = |at| after(at, &format!("\"mcpServers\": {{{own}}}"), top);
        let first = old.find('{').map(|at| whole(at + 1)).filter(|_| servers.is_none());
        let mut ways = found.map(|at| after(at, &own, servers.is_none_or(|s| s.is_empty()))).chain(first);
        let is_right = |t: &String| serde_json::from_str::<Value>(t).is_ok_and(|v| v == wanted);
        if let Some(new) = ways.find(is_right) {
            return Some(new);
        }
    }
    serde_json::to_string_pretty(&wanted).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server() -> Vec<String> {
        vec!["/opt/a \"b\"/ecad".to_owned(), "serve".to_owned()]
    }

    #[test]
    fn a_list_keeps_all_that_is_in_it() {
        let read = |t: &str| serde_json::from_str::<Value>(t).unwrap();
        for old in ["", "{}", "{ }\n"] {
            let new = with_entry(old, &server()).unwrap();
            assert_eq!(read(&new), json!({"mcpServers": {NAME: entry(&server())}}), "{new}");
        }
        // The order and the layout stay.
        let old = "{\n\t\"z\": [1,  2],\n\t\"mcpServers\": {\n\t\t\"other\": {\"command\": \"x\"}\n\t},\n\t\"a\": 1\n}\n";
        let new = with_entry(old, &server()).unwrap();
        let (head, tail) = old.split_at(old.find("\n\t\t\"other\"").unwrap());
        assert!(new.starts_with(head) && new.ends_with(tail), "{new}");
        assert_eq!(read(&new)["mcpServers"][NAME], entry(&server()));
        // Text that only looks like the list is left alone.
        let old = r#"{"note": "\"mcpServers\": {", "projects": {"p": {"mcpServers": {}}}}"#;
        let new = read(&with_entry(old, &server()).unwrap());
        assert_eq!(new["projects"], json!({"p": {"mcpServers": {}}}));
        assert_eq!(new["mcpServers"][NAME], entry(&server()));
        // An older place of ours is replaced.
        let old = r#"{"mcpServers": {"falkonda": {"command": "/old", "args": []}, "b": {}}}"#;
        let new = read(&with_entry(old, &server()).unwrap());
        assert_eq!(new["mcpServers"], json!({NAME: entry(&server()), "b": {}}));
        // What is no such list stays.
        for old in ["[]", "{ // words\n}", r#"{"mcpServers": []}"#] {
            assert_eq!(with_entry(old, &server()), None, "{old}");
        }
    }

    #[test]
    fn programs_with_a_list_get_to_know_us() {
        let home = std::env::temp_dir().join(format!("ecad-programs-{}", std::process::id()));
        std::fs::create_dir_all(home.join(".cursor")).unwrap();
        let all = found_in(&home, &OsString::new(), None);
        let cursor = all.iter().find(|p| p.name == "Cursor").unwrap();
        assert!(!cursor.knows(&server()));
        cursor.connect(&server()).unwrap();
        assert!(cursor.knows(&server()));
        assert!(!cursor.knows(&["/elsewhere".to_owned(), "serve".to_owned()]));
        std::fs::remove_dir_all(home).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn programs_with_a_command_are_asked_to_add_us() {
        use std::os::unix::fs::PermissionsExt;
        let home = std::env::temp_dir().join(format!("ecad-commands-{}", std::process::id()));
        let bin = home.join(".local/bin");
        std::fs::create_dir_all(&bin).unwrap();
        // Writes down what it was asked, and keeps it as the real one does.
        let script = format!(
            "#!/bin/sh\necho \"$@\" >> {0}/asked\n[ \"$2\" = add ] || exit 1\n\
             echo '{{\"mcpServers\":{{\"falkonda\":{{\"command\":\"/opt/ecad\",\"args\":[\"serve\"]}}}}}}' > {0}/.claude.json\n",
            home.display()
        );
        std::fs::write(bin.join("claude"), script).unwrap();
        std::fs::set_permissions(bin.join("claude"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let all = found_in(&home, &OsString::new(), None);
        let claude = all.iter().find(|p| p.name == "Claude Code").unwrap();
        claude.connect(&["/opt/ecad".to_owned(), "serve".to_owned()]).unwrap();
        let asked = std::fs::read_to_string(home.join("asked")).unwrap();
        assert!(asked.ends_with("mcp add --scope user falkonda -- /opt/ecad serve\n"), "{asked}");
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_list_of_codex_is_read() {
        let text = "[mcp_servers.a]\ncommand = \"/x\"\n[mcp_servers.falkonda]\ncommand = 'C:\\F\\ecad.exe'\nargs = [\"serve\"]\n[b]\n";
        assert!(toml_entry(text).unwrap().contains(&quoted("C:\\F\\ecad.exe")));
        assert_eq!(toml_entry("[mcp_servers.a]\n"), None);
    }
}
