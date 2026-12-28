//! What GitHub knows about the newest version, and how its file gets here.

use crate::signed::{self, LIST, SIGNATURE, hex};
use crate::{Error, Result, Version};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;
use ureq::tls::{RootCerts, TlsConfig};

/// Where the versions are asked for.
pub const GITHUB: &str = "https://api.github.com";

/// Where a program gets its new versions from.
#[derive(Clone, Copy, Debug)]
pub struct Source {
    /// [`GITHUB`], but for tests.
    pub server: &'static str,
    /// Such as `falkonda/falkonda-ecad`.
    pub repository: &'static str,
    /// How the name of the file for this computer begins and ends.
    pub file: (&'static str, &'static str),
    /// What shows GitHub who asks, for a repository that not everybody may read. It is used only
    /// when GitHub refuses without it, and never kept.
    pub key: Option<fn() -> Option<String>>,
    /// Whose signature a new version needs, see [`signed`]. With none, none is needed.
    pub signers: &'static [&'static str],
}

#[derive(Clone, PartialEq, Debug)]
pub struct Release {
    pub version: Version,
    /// What is new, as it was written on GitHub.
    pub notes: String,
    pub bytes: u64,
    pub(crate) name: String,
    address: String,
    sha256: String,
    /// Where the signed list and its signatures are, if there are any.
    signed: Option<[String; 2]>,
}

/// For trying it out with a server of one's own.
const ELSEWHERE: &str = "ECAD_RENEW_FROM";
/// Along with it: a public key that is good, too, so that signatures can be tried without the real key.
const SIGNER: &str = "ECAD_RENEW_SIGNER";
/// No program of ours is as large.
const MOST: u64 = 2_000_000_000;

impl Source {
    fn server(&self) -> String {
        elsewhere().unwrap_or_else(|| self.server.to_owned())
    }

    fn signers(&self) -> Vec<String> {
        let more = std::env::var(SIGNER).ok().filter(|_| elsewhere().is_some());
        self.signers.iter().map(|s| (*s).to_owned()).chain(more).collect()
    }
}

fn elsewhere() -> Option<String> {
    std::env::var(ELSEWHERE).ok()
}

fn ask(address: &str, source: &Source, accept: &str) -> Result<ureq::http::Response<ureq::Body>> {
    static AGENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
        let tls = TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build();
        let seconds = |s| Some(Duration::from_secs(s));
        let agent = ureq::Agent::config_builder().tls_config(tls).user_agent("falkonda");
        agent
            .timeout_connect(seconds(10))
            .timeout_recv_response(seconds(30))
            .timeout_recv_body(seconds(3600))
            .build()
            .into()
    });
    let call = |key: Option<String>| {
        let mut call = AGENT.get(address).header("Accept", accept);
        if let Some(key) = key {
            // It is not passed on to the server that a file comes from.
            call = call.header("Authorization", format!("Bearer {key}"));
        }
        call.call()
    };
    let mut answer = call(None);
    // What is public needs no key. GitHub says "not found" for what is private, and lets those
    // who show who they are ask more often. The key is for GitHub alone.
    let refused = matches!(answer, Err(ureq::Error::StatusCode(401 | 403 | 404 | 429)));
    let key = source.key.filter(|_| refused && elsewhere().is_none()).and_then(|key| key());
    let signed_in = key.is_some();
    if signed_in {
        answer = call(key);
    }
    answer.map_err(|e| -> Error {
        match e {
            ureq::Error::StatusCode(404) if signed_in => {
                "This account on GitHub may not see the versions, or there is none yet".into()
            }
            ureq::Error::StatusCode(404) if source.key.is_some() => {
                "There is no version that everybody may fetch. For others, sign in with `gh auth login`".into()
            }
            ureq::Error::StatusCode(404) => "There is no version to fetch".into(),
            ureq::Error::StatusCode(401) => "GitHub refuses the sign-in of this computer".into(),
            ureq::Error::StatusCode(403 | 429) => {
                "GitHub was asked too often from this network. Try again in an hour".into()
            }
            ureq::Error::StatusCode(code) => format!("GitHub refuses it (code {code})").into(),
            ureq::Error::Tls(_) | ureq::Error::Rustls(_) => {
                format!("The connection to GitHub cannot be trusted ({e})").into()
            }
            _ => "GitHub cannot be reached. Are you online?".into(),
        }
    })
}

/// A short text.
fn short(address: &str, source: &Source, accept: &str) -> Result<String> {
    let mut text = String::new();
    ask(address, source, accept)?.body_mut().as_reader().take(4_000_000).read_to_string(&mut text)?;
    Ok(text)
}

/// The newest version there is, which may be the one of `now` or an older one. A newer one is given only
/// if it is signed, where that is asked for.
pub fn newest(source: &Source, now: Version) -> Result<Release> {
    let address = format!("{}/repos/{}/releases/latest", source.server(), source.repository);
    let text = short(&address, source, "application/vnd.github+json")?;
    let about: Value = serde_json::from_str(&text).map_err(|_| "GitHub gave a strange answer")?;
    let release = Release::of(&about, source)?;
    if release.version > now { release.proven(source) } else { Ok(release) }
}

impl Release {
    fn of(about: &Value, source: &Source) -> Result<Release> {
        let word = |v: &Value, name: &str| v[name].as_str().unwrap_or_default().to_owned();
        let tag = word(about, "tag_name");
        let version = Version::parse(&tag).ok_or(format!("“{tag}” is no version"))?;
        let (start, end) = source.file;
        let fits = |n: &str| n.len() >= start.len() + end.len() && n.starts_with(start) && n.ends_with(end);
        let files = about["assets"].as_array().map_or(&[][..], Vec::as_slice);
        let file = files
            .iter()
            .find(|f| f["name"].as_str().is_some_and(fits))
            .ok_or(format!("Version {version} has no file for this computer yet"))?;
        let at = |file: &Value| {
            let id = file["id"].as_u64()?;
            Some(format!("{}/repos/{}/releases/assets/{id}", source.server(), source.repository))
        };
        let named = |name: &str| at(files.iter().find(|f| f["name"] == name)?);
        let sha256 = word(file, "digest").strip_prefix("sha256:").unwrap_or_default().to_owned();
        if sha256.len() != 64 {
            return Err(format!("Version {version} has no checksum, so it cannot be trusted").into());
        }
        Ok(Release {
            version,
            notes: word(about, "body"),
            bytes: file["size"].as_u64().filter(|s| *s <= MOST).ok_or("This file is far too large")?,
            name: word(file, "name"),
            address: at(file).ok_or("GitHub gave a strange answer")?,
            sha256,
            signed: named(LIST).zip(named(SIGNATURE)).map(|(list, signature)| [list, signature]),
        })
    }

    /// Itself, if it is signed as this source wants it. From then on the checksum is the signed one.
    fn proven(mut self, source: &Source) -> Result<Release> {
        let signers = source.signers();
        if signers.is_empty() {
            return Ok(self);
        }
        let signers: Vec<&str> = signers.iter().map(String::as_str).collect();
        let none = format!("Version {} is not signed by Falkonda, so it is not used", self.version);
        let [list, signature] = self.signed.as_ref().ok_or(none)?;
        let get = |address| short(address, source, "application/octet-stream");
        let texts = (get(list)?, get(signature)?);
        let about = (source.repository, self.version);
        self.sha256 = signed::check(&signers, (&texts.0, &texts.1), about, &self.name)?;
        Ok(self)
    }

    /// Whether it is a version of the program that has its versions there.
    pub(crate) fn is_of(&self, source: &Source) -> bool {
        self.address.contains(&format!("/repos/{}/releases/", source.repository))
    }

    /// Gets the file. `step` is told how much is here, and stops it by saying `false`.
    pub(crate) fn fetch(
        &self,
        source: &Source,
        to: &Path,
        mut step: impl FnMut(u64) -> bool,
    ) -> Result<()> {
        let mut answer = ask(&self.address, source, "application/octet-stream")?;
        // One more than there should be, to see that it is too long.
        let mut from = answer.body_mut().as_reader().take(self.bytes + 1);
        let mut file = File::create(to)?;
        let (mut hash, mut piece, mut here) = (Sha256::new(), vec![0; 1 << 16], 0);
        loop {
            let n = from
                .read(&mut piece)
                .map_err(|_| "The connection broke off while the new version was on its way")?;
            if n == 0 {
                break;
            }
            hash.update(&piece[..n]);
            file.write_all(&piece[..n])?;
            here += n as u64;
            if !step(here) {
                return Err("stopped".into());
            }
        }
        file.sync_all()?;
        let is = hex(&hash.finalize());
        if here != self.bytes || !is.eq_ignore_ascii_case(&self.sha256) {
            return Err("What arrived is not what was published, so it was thrown away".into());
        }
        Ok(())
    }

    pub(crate) fn write(&self) -> String {
        json!({
            "version": self.version.to_string(), "notes": self.notes, "bytes": self.bytes,
            "name": self.name, "address": self.address, "sha256": self.sha256, "signed": self.signed,
        })
        .to_string()
    }

    pub(crate) fn read(text: &str) -> Option<Release> {
        let v: Value = serde_json::from_str(text).ok()?;
        let word = |name: &str| v[name].as_str().map(str::to_owned);
        Some(Release {
            version: Version::parse(&word("version")?)?,
            notes: word("notes")?,
            bytes: v["bytes"].as_u64()?,
            name: word("name")?,
            address: word("address")?,
            sha256: word("sha256")?,
            signed: serde_json::from_value(v["signed"].clone()).unwrap_or_default(),
        })
    }
}

/// The notes of a release as lines to read. What GitHub writes by itself loses its links and names.
pub fn plain(notes: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in notes.lines().map(str::trim) {
        if line.starts_with("<!--") || line.starts_with("**Full Changelog**")
            || line == "## What's Changed"
        {
            continue;
        }
        let point = line.strip_prefix("* ").or_else(|| line.strip_prefix("- "));
        let mut words = point.unwrap_or(line).trim_start_matches('#').trim().replace(['`'], "");
        words = words.replace("**", "");
        if let Some(at) = words.rfind(" by @").filter(|at| words[*at..].contains(" in https://")) {
            words.truncate(at);
        }
        let words = unlinked(&words);
        let line = if point.is_some() { format!("• {words}") } else { words };
        // Never two empty lines, and none at the start.
        if !line.is_empty() || out.last().is_some_and(|l| !l.is_empty()) {
            out.push(line);
        }
    }
    while out.last().is_some_and(String::is_empty) {
        out.pop();
    }
    out
}

/// The points under "New since ..." or "What is new", out of the lines of [`plain`]. Notes also say how to install and what
/// does not work yet, which is not what somebody asks who has the program already.
pub fn points(lines: &[String]) -> Vec<String> {
    let is_point = |l: &String| l.starts_with('•');
    let is_head = |l: &String| {
        let l = l.to_lowercase();
        !l.starts_with('•') && (l.starts_with("new") || l.starts_with("what"))
    };
    let from = match lines.iter().position(is_head) {
        Some(i) => i + 1,
        None if lines.first().is_some_and(is_point) => 0,
        None => return Vec::new(),
    };
    let own = lines[from..].iter().filter(|l| !l.is_empty()).skip_while(|l| !is_point(l));
    own.take_while(|l| is_point(l)).cloned().collect()
}

/// `[words](address)` becomes the words.
fn unlinked(text: &str) -> String {
    let (mut out, mut rest) = (String::new(), text);
    while let Some((before, after)) = rest.split_once('[') {
        out += before;
        let link = after.split_once("](").and_then(|(w, a)| Some((w, a.split_once(')')?.1)));
        match link.filter(|(words, _)| !words.contains('[')) {
            Some((words, after)) => {
                out += words;
                rest = after;
            }
            None => {
                out.push('[');
                rest = after;
            }
        }
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: Source = Source { server: GITHUB, repository: "a/b", file: ("falkonda-", "-linux.tar.xz"), key: None, signers: &[] };

    fn about(tag: &str, digest: &str) -> Value {
        json!({ "tag_name": tag, "body": "News", "assets": [
            { "name": "SHA256SUMS", "id": 1, "size": 3, "digest": digest },
            { "name": "falkonda-0.3.0-linux.tar.xz", "id": 2, "size": 5, "digest": digest },
        ]})
    }

    #[test]
    fn the_file_for_this_computer_is_found() {
        let good = format!("sha256:{}", "a1".repeat(32));
        let r = Release::of(&about("v0.3.0", &good), &SOURCE).unwrap();
        assert_eq!((r.version.to_string(), r.bytes), ("0.3.0".to_owned(), 5));
        assert!(r.address.ends_with("/repos/a/b/releases/assets/2"), "{}", r.address);
        assert_eq!(Release::read(&r.write()), Some(r));
        let why = |v: Value, s: &Source| Release::of(&v, s).unwrap_err().to_string();
        assert!(why(about("v0.3.0", ""), &SOURCE).contains("no checksum"));
        assert!(why(about("nightly", &good), &SOURCE).contains("no version"));
        let other = Source { file: ("Falkonda-Setup", ".exe"), ..SOURCE };
        assert!(why(about("v0.3.0", &good), &other).contains("no file for this computer"));
    }

    #[test]
    fn notes_of_github_are_easy_to_read() {
        let notes = "<!-- made by GitHub -->\n\n## What's Changed\r\n* Faster `router` by @someone in https://github.com/a/b/pull/1\n\n\n\
            - See [the guide](https://x.y/z) and [1]\n\n**Full Changelog**: https://github.com/a/b\n";
        assert_eq!(plain(notes), ["• Faster router", "", "• See the guide and [1]"]);
    }

    #[test]
    fn only_what_is_new_is_told_in_short() {
        let notes = "**An early version.**\n\n## Get it\n\n- **Windows:** start it\n\n## New since 0.2.9\n\n- Guides\n- Faster\n\n\
            ## Known mistakes\n\n- One\n";
        assert_eq!(points(&plain(notes)), ["• Guides", "• Faster"]);
        assert_eq!(points(&plain("## What's Changed\n* Faster by @x in https://github.com/a/b/pull/1\n")), ["• Faster"]);
        assert!(points(&plain("Only words\n\n- Windows")).is_empty() && points(&[]).is_empty());
    }
}
