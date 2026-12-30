# New versions of the app

- State 2026-12-28: `ecad-renew` does the work, for the window (`newer.rs` in `ecad-app`), for `ecad upgrade`, and for any
  other program that brings its own `Source` and `Place`. The first version with it can only be installed by hand.
- **What happens:** 8 seconds after the start, and then every 4 hours (`PAUSE`, remembered across starts), it asks GitHub for the newest release, which is never a
  draft. A newer one is fetched, compared with GitHub's size and SHA-256, and unpacked into `next/` beside the program. The bar shows *New version 0.4.0*, and nothing else changes until a person clicks *Restart and update*. `versions by hand` in the preferences switches all of it off.
- **How far it is:** `Step::Coming` with a share of 1 means that all of it is here and is being checked and unpacked. That has words
  of its own and a line that moves, as a full line means finished.
- **The sign in the bar** (`ready.rs`): stands beside the tools, takes its room from the search, and comes only while nobody points at the bar, types or has a
  list open. It keeps its place and size while somebody points at the bar, whatever the next step beside it does. A click opens a small panel with a few points of what is new (`ecad_renew::points`: those under a heading that begins with "New" or "What", so the
  notes of a release need one). It never opens by itself. *Later* leaves only the icon until the next start. While something is at work that a restart
  would end (`App::at_work`), the panel says so. It is not called an update on the sign, as that word means the board from the schematic here. The CAD app has the same
  (`view/bar.rs`, `sheets.rs` there), and shows it for a board in a tab.
- **Where:** in the folder the program is installed in (`~/.local/share/ecad`, `%LOCALAPPDATA%\Programs\Falkonda`): `next/`
  (the new one), `before/` (the one before), `news.json` (what was new in this one), `renewal` (what is remembered) and
  `renewal.lock` (one window at a time). A program that was not installed never renews itself.
- **Who may see it:** it asks without showing who it is. Only if GitHub refuses that, as it does for a private repository, a `Source` with a
  `key` asks once more with it (the combined app: the sign-in of `gh`).
- **Linux:** the new program puts itself in place (`--install`), so each version decides itself how it is installed. If it does
  not even run here, it says so, and the old one stays.
- **Windows:** a program that runs can't be replaced there. The setup is started silently, waits up to 30 seconds for the end of the
  window (`/RENEW=`), and opens it again (`/REOPEN=1 /OPEN=<design>`). If it fails it opens the old one. Its log is `next\setup.log`.
- **Going back by itself:** a new version is "proving" until its window has been open for a minute or was closed properly. If it
  never shows a window, `newer::settle` in the watching process puts `before/` in place and opens that. A version that failed is not
  offered again by itself: the page says so, and *Look now* gets it.
- **How safe it is:** as safe as a download by hand. The checksum comes from GitHub over HTTPS, as the file does, so it finds damaged files, not a stolen
  GitHub account. Signatures do that, see below. They are built in and **switched off**.
- **Trying it without a release:** `cargo run -p ecad-renew --example pretend -- 9.9.9 FILE` plays GitHub and prints an address; start
  the installed program with `ECAD_RENEW_FROM=<address>`. Give it a home of its own (`HOME`, `XDG_DATA_HOME`). For pictures: `ECAD_RENEW_HOME` of the example `shot`.
- `windows.yml` renews the installed program on a real Windows, by the command and with the window open.
- **Two programs:** the combined Falkonda (`falkonda/falkonda`) renews itself from its own repository, with a `Source` of its own. On Windows both
  have the same `AppId` and folder. So `Renewal::new` offers nothing that was fetched from another repository, and the setup of this one asks before it takes the
  place of the combined one, which it knows by `cad-exchange.exe`. Silently it refuses, unless `/ALONE=1` says so. On Linux they have folders of their own.
  Until a combined version after 0.3.0 is out, this one stays below 0.3.0: the 0.3.0 on Windows would still offer a higher one that lay there.
- **Traps:** the names of the files in a release (`ecad-linux.tar.xz`, `Falkonda-Setup.exe`) and what `--install` and the switches of the setup mean
  must stay, as old versions rely on them. Linux adds " (deleted)" to the path of a program that was replaced while it runs. A process
  that is just being started holds the lock for a moment, too.

## Signatures (switched off, waiting for the owner's hardware keys)

- **What is signed:** `signed.txt` in the release, a list with the program's repository, the version and the SHA-256 of each file.
  `signed.txt.sig` holds one or more signatures of OpenSSH (`ssh-keygen -Y sign -n falkonda-release`), which hardware keys
  (FIDO2, such as a YubiKey) can make as they are. A key has to be touched for each signature, and the app checks that it was.
- **Off** means: `SIGNERS` in `crates/renew/src/signed.rs` is empty, so nobody asks for signatures. A signed release works all the same.
- **On** means: a newer version is not even fetched unless one of the `SIGNERS` signed the list, for this version of this program. So
  neither a changed file nor an old version under a new number gets in, even with the GitHub account.
- **Switching it on:**
  1. Have **two** hardware keys, one of them kept somewhere else. On each: `ssh-keygen -t ed25519-sk -O verify-required -C "Falkonda releases 1" -f ~/.ssh/falkonda-release-1`
     (`-t ecdsa-sk` if the key is too old for that). The secret never leaves the key; the file is only a pointer to it, but keep a copy.
  2. Put the lines of both `.pub` files into `SIGNERS`, and publish that version.
  3. Sign every release from that one on, between the draft and publishing: `cargo run -p xtask -- sign v1.2.3 ~/.ssh/falkonda-release-1`.
     It fetches the draft, checks where the files were built, asks for the touch and adds both files. The combined app: `--of falkonda/falkonda`,
     and `--built-by-hand` where GitHub did not build it.
- **Installed apps move over by themselves:** those of before don't ask for a signature, take the version with the keys in it, and ask from then on.
  That one step is as safe as all the steps before it. It does not matter how many versions somebody skipped.
- **Another key later:** the apps know only the keys they were built with. So sign with an old and the new key (`sign v1.2.3 OLD NEW`)
  as long as there are apps that don't know the new one. If all keys of `SIGNERS` are lost, no installed app renews itself any more, and
  everybody has to download once by hand. This is what the second key is for.
- **What it does not do:** it does not help if the source itself or the building on GitHub was changed before the owner signs, and it cannot show that
  someone holds a new version back.
- **Trying it:** put `signed.txt` and `signed.txt.sig` beside the file that `pretend` serves, and start the program with
  `ECAD_RENEW_SIGNER="$(cat KEY.pub)"` as well as `ECAD_RENEW_FROM`. `windows.yml` does it with a key that it throws away.
  The keys in `crates/renew/tests/signed` came from OpenSSH's stand-in for a hardware key. A real one was never tried.
