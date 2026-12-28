# Windows

- State 2026-12-27: built, installed, opened and tested on GitHub's Windows Server 2025 only (`windows.yml`). Not tried on
  a PC of a person: real graphics cards, sound, several screens, Windows on ARM.
- `cargo run -p xtask -- windows-download` makes `Falkonda-Setup.exe`, and `ecad-headless-windows.zip` with the command alone, on Windows with Inno Setup 6
  (`crates/app/windows/setup.iss`). For one user, no password: `%LOCALAPPDATA%\Programs\Falkonda`, start menu, "Open with"
  for KiCad files, `bin\ecad.exe` in the PATH. Silent: `/VERYSILENT`. Never change its `AppId`.
- Two programs, because Windows fixes in the file whether a program has a black window for text: `Falkonda.exe` (window)
  and `ecad.exe` (command). Both are linked with the C library inside, so nothing has to be installed first.
- What the app keeps is in `%APPDATA%\ecad`, models that were read in `%LOCALAPPDATA%\ecad`. `problem.txt` is there too.
- It draws with Vulkan or DirectX 12. `start.rs` watches it as on Linux, and shows a message if no way works.
- The icon: `cargo run -p xtask --features icon -- icon`, after a change of `crates/app/linux/ecad-app.svg`.
- `windows.yml` runs on main and on pull requests that touch what is only for Windows. Its job `try` installs the setup on
  a clean machine, makes a board with `ecad`, opens it and keeps a picture of the screen (artifact `picture`), and lets it
  renew itself ([renewing](renewing.md)).
- To see quickly whether code fits Windows, on Linux: `apt install gcc-mingw-w64-x86-64`, then
  `cargo check -p ecad-app -p ecad-cli --all-targets --target x86_64-pc-windows-gnu`.
- Traps: real paths come from `dunce::canonicalize`, as those of `std` begin with `\\?\`, which other programs don't take.
  A file must be open for writing before its time can be set. Tests must not expect `/` in shown paths. The kernel for
  STEP files calls `sincos`, which the C library of Windows lacks (`crates/solid/src/sincos.rs`).
- No signature yet: Windows warns about an unknown publisher. SignPath Foundation signs open source for free, asks for a
  published version, a page with the signing policy, and a person who approves each release.
