//! Signatures of the real `ssh-keygen`. The ones of hardware keys were made with the stand-in for such a key that OpenSSH
//! tests itself with (`sk-dummy`). All these keys were thrown away.

use ecad_renew::Version;
use ecad_renew::signed::check;

macro_rules! file {
    ($name:literal) => {
        include_str!(concat!("signed/", $name))
    };
}

const LIST: &str = file!("signed.txt");
const FILE: &str = "app-linux.tar.xz";

fn try_it(signers: &[&str], list: &str, signature: &str) -> Result<String, String> {
    let version = Version::parse("0.2.0").unwrap();
    check(signers, (list, signature), ("us/app", version), FILE).map_err(|e| e.to_string())
}

#[test]
fn hardware_keys_and_others_are_good() {
    let all = [
        (file!("ed25519-sk.pub"), file!("ed25519-sk.sig")),
        (file!("ecdsa-sk.pub"), file!("ecdsa-sk.sig")),
        (file!("ed25519.pub"), file!("ed25519.sig")),
    ];
    let signers = all.map(|(key, _)| key);
    for (key, signature) in all {
        let sum = format!("{:064}", 7);
        assert_eq!(try_it(&[key], LIST, signature), Ok(sum.clone()));
        // any of them is enough, and so is any of several signatures
        assert_eq!(try_it(&signers, LIST, signature), Ok(sum.clone()));
        assert_eq!(try_it(&[key], LIST, &all.map(|(_, s)| s).concat()), Ok(sum));
        // that of somebody else is not
        let others: Vec<&str> = signers.into_iter().filter(|s| *s != key).collect();
        assert!(try_it(&others, LIST, signature).unwrap_err().contains("not Falkonda's"));
        // nor one for another list
        let other = LIST.replace("7  ", "8  ");
        assert!(try_it(&[key], &other, signature).unwrap_err().contains("not Falkonda's"));
    }
    for nothing in ["", "words", "-----BEGIN SSH SIGNATURE-----\n-----END SSH SIGNATURE-----"] {
        assert!(try_it(&signers, LIST, nothing).is_err());
    }
}

#[test]
fn a_hardware_key_has_to_be_touched() {
    let why = try_it(&[file!("untouched.pub")], LIST, file!("untouched.sig")).unwrap_err();
    assert!(why.contains("not Falkonda's"), "{why}");
}

#[test]
fn a_signature_is_good_for_one_version_of_one_program() {
    let (keys, signature) = ([file!("ed25519-sk.pub")], file!("ed25519-sk.sig"));
    let at = |repository, version, file| {
        let version = Version::parse(version).unwrap();
        check(&keys, (LIST, signature), (repository, version), file).map_err(|e| e.to_string())
    };
    assert!(at("us/app", "0.2.0", FILE).is_ok());
    assert!(at("us/app", "0.3.0", FILE).unwrap_err().contains("not for version 0.3.0"));
    assert!(at("us/other", "0.2.0", FILE).unwrap_err().contains("not for version"));
    assert!(at("us/app", "0.2.0", "App.exe").unwrap_err().contains("leaves out App.exe"));
}

#[test]
fn one_wrong_letter_is_too_much() {
    let all = [
        (file!("ed25519-sk.pub"), file!("ed25519-sk.sig")),
        (file!("ecdsa-sk.pub"), file!("ecdsa-sk.sig")),
        (file!("ed25519.pub"), file!("ed25519.sig")),
    ];
    for (key, good) in all {
        for (at, letter) in good.trim_end().char_indices() {
            let other = if letter == 'B' { "C" } else { "B" };
            let bad = [&good[..at], other, &good[at + 1..]].concat();
            assert!(try_it(&[key], LIST, &bad).is_err(), "letter {at} of {key}");
            assert!(try_it(&[key], LIST, &good[..at]).is_err());
        }
    }
}
