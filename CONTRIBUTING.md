# Contributing to Falkonda

Thank you for helping. From the quickest to the longest:

- **Report what is wrong.** [Open an issue](https://github.com/falkonda/falkonda/issues/new/choose) with what
  you did, what you expected and what happened. That is the place for all of Falkonda, whatever it is about.
  A small board that shows it is worth more than a long text.
  Issues are public, so only attach designs that may be seen.
- **Say what was hard to find or to understand.** That counts as a bug here.
- **Send a change.** For more than a small fix, open an issue first, so that two people don't do the same work.

## Build

You need [Rust](https://rustup.rs) 1.95 or newer. For the window on Ubuntu or Debian also:

```sh
sudo apt install build-essential pkg-config libasound2-dev
```

```sh
export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16   # or builds take very long
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0                          # or target/ grows to 36 GB
cargo run --release -p ecad-app -- project.kicad_pro    # the window
cargo run --release -p ecad-cli -- help                 # the command `ecad`
```

## Find your way

- [docs/crates.md](docs/crates.md): what each crate does.
- [docs/notes](docs/notes): one note for each area, with its decisions and traps. Read it before you change the area.
- [CLAUDE.md](CLAUDE.md): the goals, the rules, and what is in work and next.

## Rules

- **Rust for everything**, scripts included.
- **The file is the source of truth.** What we don't understand in it is kept and written back.
- **Check against the real thing.** KiCad 11, ngspice, a data sheet, a formula or a measurement. Report numbers as
  they are, also bad ones. [How to get a KiCad 11](docs/notes/build-kicad-11.md).
- **A feature counts once a beginner finds it on the screen.** Read [DESIGN.md](crates/app/DESIGN.md) before you
  draw anything in the window.
- **Everything works in the window and as a command**, on the same engine.
- **No copied data.** Only add symbols, models or test boards whose licence allows it, and say where they are from.
  New packages, too: `cargo run -p xtask -- notices` puts their licences into [NOTICES.txt](NOTICES.txt).

## Test

```sh
cargo test -p ecad-board     # one crate at a time
```

GitHub runs clippy and all tests on each pull request.
A change should bring a test that would have caught the bug, or that shows the feature works.

Don't run `cargo fmt` on the whole repository: some files are laid out by hand. Format one crate, and only where its
note says so.

## Send a pull request

1. Make a branch from `main`.
2. Keep to one subject, and look at `git diff origin/main --stat` before you send it.
3. Bring the note of the area up to date in the same pull request.
4. Say what changes for the user, and how you tested it. For the window, add a picture.

Your work is published under the [GNU GPL](LICENSE), version 3 or later, like the rest.
