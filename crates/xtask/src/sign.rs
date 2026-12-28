//! Signs a release before it is published:
//!
//!     cargo run -p xtask -- sign v0.3.0 ~/.ssh/falkonda-release
//!     cargo run -p xtask -- sign v0.3.0 KEY [KEY...] --of falkonda/falkonda --built-by-hand
//!
//! It fetches the files of the draft, has GitHub prove that they were built from the source of this tag, writes the list of them, lets
//! `ssh-keygen` sign it (a hardware key wants to be touched now), and adds list and signature to the draft. `KEY` is
//! what `ssh-keygen` made; for a hardware key that file is only a pointer to it. Needs `gh`, signed in.

use ecad_renew::signed::{LIST, PURPOSE, SIGNATURE, SIGNERS, check, list};
use ecad_renew::{FALKONDA, Result, Version};
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn run(root: &Path, args: &[&str]) -> Result<()> {
    let (mut words, mut repository, mut by_hand) = (Vec::new(), FALKONDA.repository, false);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match *arg {
            "--of" => repository = args.next().ok_or("--of needs a repository")?,
            "--built-by-hand" => by_hand = true,
            word => words.push(word),
        }
    }
    let [tag, keys @ ..] = &words[..] else { return Err("usage: xtask sign TAG KEY...".into()) };
    let version = Version::parse(tag).ok_or(format!("{tag} is no version"))?;
    if keys.is_empty() {
        return Err("which key? Give the file that ssh-keygen made".into());
    }
    let folder = dunce::canonicalize(root)?.join("target/signing").join(version.to_string());
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder)?;
    call(Command::new("gh").args(["release", "download", tag, "-R", repository, "-D"]).arg(&folder))?;

    let mut files: Vec<PathBuf> = std::fs::read_dir(&folder)?.flatten().map(|f| f.path()).collect();
    files.retain(|f| !f.ends_with(LIST) && !f.ends_with(SIGNATURE));
    files.sort();
    if files.is_empty() {
        return Err(format!("{tag} of {repository} has no files").into());
    }
    // The list of checksums is made from the others and has no proof of its own.
    let from = format!("refs/tags/{tag}");
    for file in files.iter().filter(|f| !by_hand && !f.ends_with("SHA256SUMS")) {
        call(Command::new("gh").args(["attestation", "verify"]).arg(file).args(["-R", repository, "--source-ref", &from]))
            .map_err(|e| format!("{e}\nNobody can say where this file comes from, so nothing was signed"))?;
    }
    let files: Vec<&Path> = files.iter().map(PathBuf::as_path).collect();
    let text = list(repository, version, &files)?;
    let to = folder.join(LIST);
    std::fs::write(&to, &text)?;
    println!("\n{text}");

    let signature = folder.join(SIGNATURE);
    let mut all = String::new();
    let mut public = Vec::new();
    for key in keys {
        println!("signing with {key}. A hardware key blinks now: touch it.");
        let _ = std::fs::remove_file(&signature);
        call(Command::new("ssh-keygen").args(["-Y", "sign", "-n", PURPOSE, "-f", key]).arg(&to))?;
        all += &std::fs::read_to_string(&signature)?;
        let key = key.strip_suffix(".pub").unwrap_or(key);
        public.push(std::fs::read_to_string(format!("{key}.pub"))?);
    }
    std::fs::write(&signature, &all)?;
    // What the installed programs will do with it.
    let own: Vec<&str> = public.iter().map(String::as_str).collect();
    let signers = if SIGNERS.is_empty() { &own[..] } else { SIGNERS };
    for file in &files {
        let name = file.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        check(signers, (&text, &all), (repository, version), name)?;
    }
    call(
        Command::new("gh").args(["release", "upload", tag, "-R", repository, "--clobber"]).args([&to, &signature]),
    )?;
    println!("{tag} of {repository} is signed. It can be published now.");
    if SIGNERS.is_empty() {
        println!("The programs do not ask for signatures yet, see docs/notes/renewing.md");
    }
    Ok(())
}

fn call(command: &mut Command) -> Result<()> {
    super::run(command).map_err(|e| e.to_string().into())
}
