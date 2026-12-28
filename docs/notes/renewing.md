# New versions of the app

- State 2026-12-28: `ecad-renew` does the work, for the window (`newer.rs` in `ecad-app`), for `ecad upgrade`, and for any
  other program that brings its own `Source` and `Place`. The first version with it can only be installed by hand.
- **What happens:** 8 seconds after the start, and then once a day, it asks GitHub for the newest release, which is never a
  draft. A newer one is fetched, compared with GitHub's size and SHA-256, and unpacked into `next/` beside the program. The window shows a button at its
  foot, and nothing else changes until a person clicks *Restart*. `versions by hand` in the preferences switches all of it off.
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
  GitHub account. A signature of our own would, and needs a key that lies outside of GitHub. Not done.
- **Trying it without a release:** `cargo run -p ecad-renew --example pretend -- 9.9.9 FILE` plays GitHub and prints an address; start
  the installed program with `ECAD_RENEW_FROM=<address>`. Give it a home of its own (`HOME`, `XDG_DATA_HOME`). For pictures: `ECAD_RENEW_HOME` of the example `shot`.
- `windows.yml` renews the installed program on a real Windows, by the command and with the window open.
- **Traps:** the names of the files in a release (`ecad-linux.tar.xz`, `Falkonda-Setup.exe`) and what `--install` and the switches of the setup mean
  must stay, as old versions rely on them. Linux adds " (deleted)" to the path of a program that was replaced while it runs. A process
  that is just being started holds the lock for a moment, too.
