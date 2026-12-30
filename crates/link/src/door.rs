//! The side of the window. A door is open for one design. Who knocks has to know the key, which lies
//! in a file that only the owner of the computer's account can read. Whether that program may come in
//! is then for the person to say: the door only passes on who asks.
//!
//! It listens on this computer alone (127.0.0.1).

use crate::mcp::{Answer, Content, base64};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

/// So many programs at once. More is a mistake of one of them.
const MOST: usize = 8;
/// The longest thing that can be asked, in bytes.
const LONGEST: u64 = 4 << 20;
/// The same for the first line, which holds only the key and a name.
const FIRST: u64 = 4 << 10;
/// Who has the key shows it at once.
const PATIENCE: Duration = Duration::from_secs(5);
/// The longest name of a program that is shown.
const NAME: usize = 40;

/// What is behind a door, for programs that look for one.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Design {
    /// What people call it.
    pub title: String,
    /// "board", "part" or the like: what can be named in `on`.
    pub kinds: Vec<String>,
    /// All its files, so that it is found by any of them.
    pub files: Vec<PathBuf>,
    /// Only for the door of a window itself, see [`crate::window`]: the endings of files that it opens.
    pub opens: Vec<String>,
}

/// Something that comes through the door.
pub struct Ask {
    /// The same for all that comes over one connection.
    pub guest: u64,
    pub what: What,
}

pub enum What {
    /// A program that knows the key, by the name that it gives itself. Such a name proves nothing.
    Came(String),
    Call(Call),
    /// It is gone, and what it still waited for is for nobody.
    Left,
}

pub struct Call {
    pub tool: String,
    pub arguments: Value,
    pub reply: Reply,
}

/// The way back to who asked. If it is dropped, they hear that the design was closed.
pub struct Reply(Option<Sender<Answer>>);

impl Reply {
    pub fn send(mut self, answer: Answer) {
        if let Some(way) = self.0.take() {
            let _ = way.send(answer);
        }
    }

    /// For tests of what is behind a door.
    pub fn new() -> (Reply, Receiver<Answer>) {
        let (send, answer) = channel();
        (Reply(Some(send)), answer)
    }
}

impl Drop for Reply {
    fn drop(&mut self) {
        if let Some(way) = self.0.take() {
            let _ = way.send(Err("the design was closed, or the person no longer lets an AI in".to_owned()));
        }
    }
}

/// Closes when it is dropped. Programs that are still there find out with their next question.
pub struct Door {
    asks: Receiver<Ask>,
    file: PathBuf,
    at: SocketAddr,
    secrets: Arc<Secrets>,
    design: Design,
    closed: Arc<AtomicBool>,
    listens: Option<std::thread::JoinHandle<()>>,
}

struct Secrets {
    /// Shows that a program can read the file.
    key: String,
    /// Shows the program that it speaks to the window that wrote the file.
    proof: String,
}

/// Without a way for others to learn how much of it is right.
fn is_same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |d, (a, b)| d | (a ^ b)) == 0
}

/// A name as it can be shown: one short line.
fn plain(name: &str) -> String {
    let name: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).take(NAME).collect();
    match name.trim() {
        "" => "An AI program".to_owned(),
        name => name.to_owned(),
    }
}

impl Door {
    /// Opens one, and leaves a file about it in `folder`. `wake` is called from another thread when
    /// there is something to [`Door::hear`].
    pub fn open(folder: &Path, design: Design, wake: Arc<dyn Fn() + Send + Sync>) -> std::io::Result<Door> {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        make_private(folder)?;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let at = listener.local_addr()?;
        let secret = || uuid::Uuid::new_v4().simple().to_string();
        let secrets = Arc::new(Secrets { key: secret(), proof: secret() });
        let name = format!("{}-{}.json", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
        let (send, asks) = channel();
        let closed = Arc::new(AtomicBool::new(false));
        let mut door =
            Door { asks, file: folder.join(name), at, secrets, design, closed, listens: None };
        door.write()?;
        let (secrets, closed) = (door.secrets.clone(), door.closed.clone());
        let listens = std::thread::Builder::new().name("door".into()).spawn(move || {
            static GUESTS: AtomicU64 = AtomicU64::new(1);
            let inside = Arc::new(AtomicUsize::new(0));
            for stream in listener.incoming() {
                if closed.load(Ordering::Acquire) {
                    return;
                }
                let Ok(stream) = stream else {
                    // Such as too many open files: that passes.
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                };
                if inside.fetch_add(1, Ordering::AcqRel) >= MOST {
                    inside.fetch_sub(1, Ordering::AcqRel);
                    continue;
                }
                let guest = GUESTS.fetch_add(1, Ordering::Relaxed);
                let (secrets, inside, closed) = (secrets.clone(), inside.clone(), closed.clone());
                let (send, wake) = (send.clone(), wake.clone());
                std::thread::spawn(move || {
                    let tell = |what| {
                        let heard = send.send(Ask { guest, what }).is_ok();
                        wake();
                        heard
                    };
                    // It is gone, or never knew the key: nothing to tell anyone.
                    let _ = receive(stream, &secrets, &closed, &tell);
                    inside.fetch_sub(1, Ordering::AcqRel);
                });
            }
        })?;
        door.listens = Some(listens);
        Ok(door)
    }

    pub fn design(&self) -> &Design {
        &self.design
    }

    /// Tells that something else is behind it now.
    pub fn is_for(&mut self, design: Design) -> std::io::Result<()> {
        if design == self.design {
            return Ok(());
        }
        self.design = design;
        self.write()
    }

    /// The next thing that was asked, if there is one.
    pub fn hear(&self) -> Option<Ask> {
        self.asks.try_recv().ok()
    }

    fn write(&self) -> std::io::Result<()> {
        let files: Vec<_> = self.design.files.iter().map(|f| f.to_string_lossy()).collect();
        let text = json!({
            "port": self.at.port(),
            "key": self.secrets.key,
            "proof": self.secrets.proof,
            "title": self.design.title,
            "kinds": self.design.kinds,
            "files": files,
            "opens": self.design.opens,
        });
        let new = self.file.with_extension("new");
        let _ = std::fs::remove_file(&new);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(&new)?.write_all(text.to_string().as_bytes())?;
        std::fs::rename(&new, &self.file)
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Release);
        let _ = std::fs::remove_file(&self.file);
        // Wakes the thread that waits for somebody to come.
        let is_woken = TcpStream::connect_timeout(&self.at, Duration::from_millis(200)).is_ok();
        if let Some(listens) = self.listens.take().filter(|_| is_woken) {
            let _ = listens.join();
        }
    }
}

/// Makes a folder that nobody else can look into. On Windows it is in the user's own data anyway.
fn make_private(folder: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    #[cfg(unix)]
    std::fs::set_permissions(folder, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    Ok(())
}

/// A line of at most `most` bytes. Nothing at the end, and an error if it is longer.
pub(crate) fn line(from: &mut impl BufRead, most: u64) -> std::io::Result<Option<String>> {
    let mut line = Vec::new();
    from.take(most).read_until(b'\n', &mut line)?;
    match line.last() {
        None => Ok(None),
        Some(b'\n') => String::from_utf8(line).map(Some).map_err(|_| ErrorKind::InvalidData.into()),
        Some(_) => Err(ErrorKind::InvalidData.into()),
    }
}

fn receive(
    mut stream: TcpStream,
    secrets: &Secrets,
    closed: &AtomicBool,
    tell: &dyn Fn(What) -> bool,
) -> std::io::Result<()> {
    stream.set_nodelay(true)?;
    // The limit belongs to the end that reads: on Windows each clone has its own.
    let mut from = BufReader::new(stream.try_clone()?);
    from.get_ref().set_read_timeout(Some(PATIENCE))?;
    let Some(first) = line(&mut from, FIRST)? else { return Ok(()) };
    let first: Value = serde_json::from_str(&first).unwrap_or_default();
    if !is_same(first["key"].as_str().unwrap_or_default(), &secrets.key) {
        return Ok(());
    }
    writeln!(stream, "{}", json!({"proof": secrets.proof}))?;
    from.get_ref().set_read_timeout(None)?;
    if !tell(What::Came(plain(first["program"].as_str().unwrap_or_default()))) {
        return Ok(());
    }
    let result = answer(&mut from, &mut stream, closed, tell);
    tell(What::Left);
    result
}

fn answer(
    from: &mut impl BufRead,
    to: &mut impl Write,
    closed: &AtomicBool,
    tell: &dyn Fn(What) -> bool,
) -> std::io::Result<()> {
    while let Some(asked) = line(from, LONGEST)? {
        let asked: Value = serde_json::from_str(&asked)?;
        if closed.load(Ordering::Acquire) {
            return Ok(());
        }
        let (reply, answer) = Reply::new();
        let tool = asked["tool"].as_str().unwrap_or_default().to_owned();
        if !tell(What::Call(Call { tool, arguments: asked["arguments"].clone(), reply })) {
            return Ok(());
        }
        let answer = match answer.recv() {
            Ok(Ok(Content::Text(text))) => json!({"text": text}),
            Ok(Ok(Content::Picture(png))) => json!({"picture": base64(&png)}),
            Ok(Err(why)) => json!({"error": why}),
            Err(_) => return Ok(()),
        };
        writeln!(to, "{answer}")?;
    }
    Ok(())
}
