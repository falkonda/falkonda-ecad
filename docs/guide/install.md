# Install

Falkonda runs on Linux. Windows and macOS have never been tried.

## Build it yourself

There is no ready download yet.

You need [Rust](https://rustup.rs) 1.92 or newer, and on Ubuntu or Debian these packages:

```sh
sudo apt install build-essential pkg-config libasound2-dev
```

Then, in about 10 minutes on 4 cores:

```sh
git clone https://github.com/roskuttan/kicad-rust
cd kicad-rust
export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
cargo build --release -p ecad-app -p ecad-cli
target/release/ecad-app
```

Without the `export` line the build takes much longer. For the command `ecad` in this terminal:

```sh
export PATH="$PWD/target/release:$PATH"
```

## If it does not start

It says why, and keeps that in `~/.local/state/ecad/problem.txt`.
[Send it to us](https://github.com/roskuttan/kicad-rust/issues/new/choose) with a word on what you did.

If it names `libxkbcommon-x11.so`, that library is missing. On Ubuntu or Debian:
`sudo apt install libxkbcommon-x11-0`.
