//! Releases that carry a signature of our own.
//!
//! A checksum of GitHub finds a damaged file, but not a stolen GitHub account. So a person signs a list of the files of
//! a release, with a key that never was on GitHub, best on a hardware key. The list names the
//! program and the version too: an old file cannot be sold as a new one.
//!
//! The signature is one of OpenSSH, as `ssh-keygen -Y sign` makes it, because that works with
//! hardware keys as it is.
//!
//! **Switched off as long as [`SIGNERS`] is empty.**

use crate::{Result, Version};
use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED, ED25519, UnparsedPublicKey};
use base64::{Engine, prelude::BASE64_STANDARD};
use sha2::{Digest, Sha256, Sha512};
use std::fmt::Write;
use std::path::Path;

/// The public keys whose signature a new version needs, as they stand in a `.pub` file. One of them is enough. While there
/// is none, no signature is asked for. How to switch it on: docs/notes/renewing.md.
pub const SIGNERS: &[&str] = &[];

/// The files of a release that hold the list and its signatures.
pub const LIST: &str = "signed.txt";
pub const SIGNATURE: &str = "signed.txt.sig";
/// What the signatures are for, so that one made for something else is worth nothing here.
pub const PURPOSE: &str = "falkonda-release";

const MAGIC: &[u8] = b"SSHSIG";
const BEGIN: &str = "-----BEGIN SSH SIGNATURE-----";
const END: &str = "-----END SSH SIGNATURE-----";

/// The list to be signed.
pub fn list(repository: &str, version: Version, files: &[&Path]) -> Result<String> {
    let mut out = head(repository, version);
    for file in files {
        let name = file.file_name().and_then(|n| n.to_str()).ok_or("a file without a name")?;
        if name.contains(['\n', '\r']) {
            return Err(format!("{name:?} cannot stand in a list").into());
        }
        let mut hash = Sha256::new();
        std::io::copy(&mut std::fs::File::open(file)?, &mut hash)?;
        let _ = writeln!(out, "{}  {name}", hex(&hash.finalize()));
    }
    Ok(out)
}

fn head(repository: &str, version: Version) -> String {
    format!("{repository} {version}\n")
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The checksum of this file, if one of the signers has signed the list for this version.
pub fn check(
    signers: &[&str],
    (list, signatures): (&str, &str),
    (repository, version): (&str, Version),
    file: &str,
) -> Result<String> {
    if !signatures.split_inclusive(END).any(|one| is_signed(signers, list, one)) {
        return Err(format!("The signature of version {version} is not Falkonda's, so it is not used").into());
    }
    let files = list
        .strip_prefix(&head(repository, version))
        .ok_or(format!("The signature is not for version {version}, so it is not used"))?;
    let sum = files.lines().filter_map(|l| l.split_once("  ")).find(|(_, name)| *name == file);
    let (sum, _) = sum.ok_or(format!("The signature of version {version} leaves out {file}, so it is not used"))?;
    Ok(sum.to_owned())
}

fn is_signed(signers: &[&str], list: &str, signature: &str) -> bool {
    signers.iter().any(|s| public(s).is_some_and(|key| fits(&key, list, signature).is_some()))
}

/// The key in a line such as `sk-ssh-ed25519@openssh.com AAAA... words`.
fn public(line: &str) -> Option<Vec<u8>> {
    BASE64_STANDARD.decode(line.split_whitespace().nth(1)?).ok()
}

/// Something if this key signed the list. The format is described in OpenSSH's `PROTOCOL.sshsig` and `PROTOCOL.u2f`.
fn fits(key: &[u8], list: &str, signature: &str) -> Option<()> {
    let inner = signature.trim().strip_prefix(BEGIN)?.strip_suffix(END)?;
    let all = BASE64_STANDARD.decode(inner.split_whitespace().collect::<String>()).ok()?;
    let mut from = Reader(all.strip_prefix(MAGIC)?.strip_prefix(&[0, 0, 0, 1])?);
    let (its_key, purpose, reserved) = (from.next()?, from.next()?, from.next()?);
    let (hash, mut signature) = (from.next()?, Reader(from.next()?));
    if its_key != key || purpose != PURPOSE.as_bytes() || !from.0.is_empty() {
        return None;
    }
    let sum = match hash {
        b"sha512" => Sha512::digest(list).to_vec(),
        b"sha256" => Sha256::digest(list).to_vec(),
        _ => return None,
    };
    let mut signed = MAGIC.to_vec();
    for part in [purpose, reserved, hash, &sum] {
        signed.extend((part.len() as u32).to_be_bytes());
        signed.extend(part);
    }

    let mut key = Reader(key);
    let kind = key.next()?;
    if signature.next()? != kind {
        return None;
    }
    let bytes = signature.next()?;
    match kind {
        b"ssh-ed25519" => UnparsedPublicKey::new(&ED25519, key.next()?).verify(&signed, bytes),
        b"sk-ssh-ed25519@openssh.com" => {
            let point = key.next()?;
            let signed = by_hardware(key.next()?, signature.0, &signed)?;
            UnparsedPublicKey::new(&ED25519, point).verify(&signed, bytes)
        }
        b"sk-ecdsa-sha2-nistp256@openssh.com" if key.next()? == b"nistp256" => {
            let point = key.next()?;
            let signed = by_hardware(key.next()?, signature.0, &signed)?;
            let mut two = Reader(bytes);
            let both = [two.number()?, two.number()?].concat();
            UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, point).verify(&signed, &both)
        }
        _ => return None,
    }
    .ok()
}

/// What a hardware key signs instead of the text. It says whether somebody touched it: without that, a
/// program on the computer it is plugged into could have had anything signed.
fn by_hardware(application: &[u8], flags_and_counter: &[u8], text: &[u8]) -> Option<Vec<u8>> {
    if flags_and_counter.len() != 5 || flags_and_counter[0] & 1 == 0 {
        return None;
    }
    Some([&Sha256::digest(application)[..], flags_and_counter, &Sha256::digest(text)].concat())
}

/// Pieces that each begin with their length, as OpenSSH writes them.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn next(&mut self) -> Option<&'a [u8]> {
        let (length, rest) = self.0.split_first_chunk()?;
        let (piece, rest) = rest.split_at_checked(u32::from_be_bytes(*length) as usize)?;
        self.0 = rest;
        Some(piece)
    }

    /// A number, which has no zeros in front or one too many, in 32 bytes.
    fn number(&mut self) -> Option<[u8; 32]> {
        let piece = self.next()?;
        let piece = &piece[piece.iter().position(|b| *b != 0)?..];
        let mut out = [0; 32];
        out[32usize.checked_sub(piece.len())?..].copy_from_slice(piece);
        Some(out)
    }
}

#[test]
fn our_own_keys_can_be_read() {
    for key in SIGNERS {
        let bytes = public(key).unwrap();
        assert!(Reader(&bytes).next().unwrap().starts_with(b"sk-"), "not on a hardware key: {key}");
    }
}
