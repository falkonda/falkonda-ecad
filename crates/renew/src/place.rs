//! The installed program on the disk: the version of now, the one before, and the next one.

use crate::{Memory, Release, Result, Version};
use std::fs;
use std::io::{self, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// How a version is installed.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Way {
    /// The download is a folder in a `.tar.xz`. The program in it that begins with "Install" puts
    /// itself in place when it is started with `--install`, and so does an installed one.
    Folder,
    /// The download is an installer of Inno Setup. It has to wait until the program has ended.
    Setup,
}

/// What comes after installing.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Then<'a> {
    Nothing,
    /// The new version opens, with this file.
    Open(Option<&'a Path>),
}

#[derive(Clone, Debug)]
pub struct Place {
    /// The folder that belongs to this program alone.
    pub home: PathBuf,
    /// What is started, in `home`.
    pub program: &'static str,
    /// Files and folders in `home` that make up a version, the program among them.
    pub parts: &'static [&'static str],
    pub now: Version,
    pub way: Way,
}

const NEXT: &str = "next";
const BEFORE: &str = "before";
const ABOUT: &str = "about.json";
const UNPACKED: &str = "unpacked";
/// What is new in the version of now.
const NEWS: &str = "news.json";
const VERSION: &str = "version";

/// Copies a file or a folder. A second name for the same file takes no room, and it is safe where
/// files are replaced and never written over.
fn copy(from: &Path, to: &Path) -> io::Result<()> {
    if from.is_dir() {
        fs::create_dir_all(to)?;
        for file in fs::read_dir(from)? {
            let file = file?;
            copy(&file.path(), &to.join(file.file_name()))?;
        }
        return Ok(());
    }
    if let Some(folder) = to.parent() {
        fs::create_dir_all(folder)?;
    }
    if cfg!(unix) && fs::hard_link(from, to).is_ok() {
        return Ok(());
    }
    fs::copy(from, to).map(drop)
}

fn away(path: &Path) -> io::Result<()> {
    let done = if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) };
    match done {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

impl Place {
    pub fn program(&self) -> PathBuf {
        self.home.join(self.program)
    }

    /// Whether this process is the installed program. A copy that lies elsewhere is left alone.
    pub fn is_here(&self) -> bool {
        let Ok(own) = std::env::current_exe() else { return false };
        // Linux says so after another window has put a new version in its place.
        let own = own.to_string_lossy().trim_end_matches(" (deleted)").to_owned();
        match (fs::canonicalize(&own), fs::canonicalize(self.program())) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        }
    }

    pub fn memory(&self) -> Memory {
        Memory::read(&self.home)
    }

    /// Only one window at a time fetches or installs. In the background the others wait.
    pub(crate) fn lock(&self) -> io::Result<fs::File> {
        let file = self.lock_file()?;
        file.lock()?;
        Ok(file)
    }

    /// The same for a window that must not stand still.
    fn lock_now(&self) -> Result<fs::File> {
        let file = self.lock_file()?;
        for _ in 0..50 {
            // A program that is just being started may hold it for a moment, too.
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(20)),
            }
        }
        Err("Another window is just fetching a new version. Try again in a moment".into())
    }

    fn lock_file(&self) -> io::Result<fs::File> {
        fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.home.join("renewal.lock"))
    }

    /// The new version that lies here ready, if it is newer than the one of now.
    pub fn ready(&self) -> Option<Release> {
        let about = fs::read_to_string(self.home.join(NEXT).join(ABOUT)).ok()?;
        Release::read(&about).filter(|r| r.version > self.now && self.installer(r).is_some())
    }

    /// The version that can be gone back to.
    pub fn before(&self) -> Option<Version> {
        let folder = self.home.join(BEFORE);
        let version = Version::parse(&fs::read_to_string(folder.join(VERSION)).ok()?)?;
        (version < self.now && folder.join(self.program).is_file()).then_some(version)
    }

    /// What was new in the version of now.
    pub fn news(&self) -> Option<Release> {
        let about = fs::read_to_string(self.home.join(NEWS)).ok()?;
        Release::read(&about).filter(|r| r.version == self.now)
    }

    /// A place for a file that is on its way. What was there is gone.
    pub(crate) fn room_for(&self, release: &Release) -> Result<PathBuf> {
        let next = self.home.join(NEXT);
        away(&next)?;
        fs::create_dir_all(&next)?;
        // Never a path, whatever the name says.
        let name = Path::new(&release.name).file_name().ok_or("this file has no name")?;
        Ok(next.join(name))
    }

    /// Makes a file that has arrived ready to be installed.
    pub(crate) fn unpack(&self, release: &Release, file: &Path) -> Result<()> {
        let next = self.home.join(NEXT);
        if self.way == Way::Folder {
            let packed = BufReader::new(fs::File::open(file)?);
            let mut all = tar::Archive::new(lzma_rust2::XzReader::new(packed, true));
            all.unpack(next.join(UNPACKED))
                .map_err(|e| format!("The new version could not be unpacked: {e}"))?;
            fs::remove_file(file)?;
            self.installer(release).ok_or("The new version lacks its program")?;
        }
        // Last of all, so that it is only ready when it is whole.
        fs::write(next.join(ABOUT), release.write())?;
        Ok(())
    }

    /// What of the next version is to be started.
    fn installer(&self, release: &Release) -> Option<PathBuf> {
        let next = self.home.join(NEXT);
        if self.way == Way::Setup {
            let name = Path::new(&release.name).file_name()?;
            return Some(next.join(name)).filter(|p| p.is_file());
        }
        let fits = |p: &PathBuf| {
            p.is_file() && p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("Install"))
        };
        // All of it is in one folder.
        let folders = fs::read_dir(next.join(UNPACKED)).ok()?.flatten();
        folders.filter_map(|f| fs::read_dir(f.path()).ok()).flatten().flatten().map(|f| f.path()).find(fits)
    }

    /// Keeps the version of now, and puts the next one in its place. With [`Way::Setup`] that has only
    /// begun, and this program has to end: the installer does `then`. Else that is left to the caller.
    pub fn install(&self, release: &Release, then: Then) -> Result<()> {
        let _lock = self.lock_now()?;
        if self.ready().as_ref() != Some(release) {
            return match self.memory().installed {
                // Another window was faster.
                Some(v) if v == release.version => Ok(()),
                _ => Err("The new version is not here any more. Look for it again".into()),
            };
        }
        let installer = self.installer(release).ok_or("The new version is not here any more")?;
        self.keep()?;
        fs::write(self.home.join(NEWS), release.write())?;
        Memory::change(&self.home, |m| {
            (m.installed, m.proving, m.failed) = (Some(release.version), Some(release.version), None);
        })?;
        let done = match self.way {
            Way::Folder => run(&installer),
            Way::Setup => {
                let mut call = Command::new(&installer);
                call.args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"]);
                call.arg(format!("/RENEW={}", self.program().display()));
                if then != Then::Nothing {
                    call.arg("/REOPEN=1");
                }
                if let Then::Open(Some(file)) = then {
                    call.arg(format!("/OPEN={}", file.display()));
                }
                let log = self.home.join(NEXT).join("setup.log");
                call.arg(format!("/LOG={}", log.display())).spawn()?;
                // The installer still needs `next`. The new version takes it away.
                return Ok(());
            }
        };
        if let Err(e) = done {
            // Whatever it has done is undone.
            self.restore()?;
            for path in [NEXT, NEWS] {
                let _ = away(&self.home.join(path));
            }
            Memory::change(&self.home, |m| {
                (m.installed, m.proving) = (None, None);
                m.failed = Some(release.version);
                m.told = true;
            })?;
            let (new, now) = (release.version, self.now);
            return Err(format!("Version {new} does not run here, so {now} stays: {e}").into());
        }
        away(&self.home.join(NEXT))?;
        Ok(())
    }

    /// Puts a file in the place of one that may be running.
    fn replace(&self, from: &Path, to: &Path) -> io::Result<()> {
        let end = |e: &str| {
            let mut name = to.as_os_str().to_owned();
            name.push(e);
            PathBuf::from(name)
        };
        let (new, old) = (end(".new"), end(".old"));
        away(&new)?;
        fs::copy(from, &new)?;
        if cfg!(windows) {
            // A running program cannot be written over there, but it can get another name.
            away(&old)?;
            fs::rename(to, &old)?;
        }
        fs::rename(&new, to).inspect_err(|_| {
            if cfg!(windows) {
                let _ = fs::rename(&old, to);
            }
        })
    }

    /// Keeps the version of now in `before`.
    fn keep(&self) -> Result<()> {
        let (new, before) = (self.home.join("before.new"), self.home.join(BEFORE));
        away(&new)?;
        fs::create_dir_all(&new)?;
        for part in self.parts {
            let from = self.home.join(part);
            if from.exists() {
                copy(&from, &new.join(part))?;
            }
        }
        fs::write(new.join(VERSION), self.now.to_string())?;
        away(&before)?;
        fs::rename(new, before)?;
        Ok(())
    }

    /// Puts what is in `before` in place again.
    fn restore(&self) -> Result<()> {
        let before = self.home.join(BEFORE);
        if self.way == Way::Folder {
            run(&before.join(self.program))?;
        } else {
            for part in self.parts.iter().filter(|p| before.join(p).is_file()) {
                self.replace(&before.join(part), &self.home.join(part))?;
            }
        }
        // It is in place already, so that a mistake here does no harm.
        let _ = away(&before);
        Ok(())
    }

    /// Goes back to the version before. The one of now is not offered again by itself. Unless it was
    /// `by_hand`, the next window says why.
    pub fn go_back(&self, by_hand: bool) -> Result<Version> {
        let _lock = self.lock_now()?;
        let before = self.before().ok_or("The version before was not kept")?;
        self.restore()?;
        for path in [NEXT, NEWS] {
            let _ = away(&self.home.join(path));
        }
        Memory::change(&self.home, |m| {
            (m.installed, m.failed) = (Some(before), Some(self.now));
            (m.told, m.proving) = (by_hand, None);
        })?;
        Ok(before)
    }

    /// Whether the version of now was just installed, and nothing shows yet that it works.
    pub fn is_proving(&self) -> bool {
        self.memory().proving == Some(self.now)
    }

    /// The version of now works. What is left of installing it goes.
    pub fn is_proven(&self) {
        if !self.is_proving() {
            return;
        }
        let _ = Memory::change(&self.home, |m| m.proving = None);
        let next = fs::read_to_string(self.home.join(NEXT).join(ABOUT)).ok();
        if next.and_then(|t| Release::read(&t)).is_some_and(|r| r.version <= self.now) {
            let _ = away(&self.home.join(NEXT));
        }
    }

    /// Takes away what older versions left when they were replaced while they ran.
    pub(crate) fn tidy(&self) {
        for part in self.parts.iter().filter(|_| cfg!(windows)) {
            let _ = away(&self.home.join(format!("{part}.old")));
        }
    }

    /// Opens the installed program in a process of its own, with a file.
    pub fn open(&self, args: &[&std::ffi::OsStr]) -> io::Result<()> {
        let mut call = quiet(&self.program());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut call, 0);
        call.args(args).spawn().map(drop)
    }

    /// Takes away everything that was kept here. The program itself stays.
    pub fn forget(home: &Path) -> io::Result<()> {
        [NEXT, BEFORE, "before.new", NEWS, "renewal", "renewal.lock"]
            .iter()
            .try_for_each(|f| away(&home.join(f)))
    }
}

/// A program that says nothing in the terminal this one was started from.
fn quiet(program: &Path) -> Command {
    let mut call = Command::new(program);
    call.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // The window of now is watched, a new one is not yet.
    call.env_remove("ECAD_SHOWN");
    call
}

/// Lets a program install itself.
fn run(program: &Path) -> Result<()> {
    ends_well(program, "--install")
}

/// Runs a program to its end. Says what it said if it fails.
fn ends_well(program: &Path, what: &str) -> Result<()> {
    let mut tries = 0;
    let out = loop {
        // As for a window that is watched: it only says what is wrong, and shows no dialog.
        let mut call = quiet(program);
        call.env("ECAD_SHOWN", "nowhere").arg(what).stderr(Stdio::piped());
        match call.output() {
            // For a moment another process may still hold a file that was just written.
            Err(e) if e.kind() == io::ErrorKind::ExecutableFileBusy && tries < 100 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            out => break out?,
        }
    };
    if out.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&out.stderr);
    let said = said.lines().rfind(|l| !l.trim().is_empty()).unwrap_or("it said nothing");
    Err(format!("{said} ({})", out.status).into())
}
