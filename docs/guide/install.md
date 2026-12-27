# Install

Falkonda runs on Linux. Windows and macOS have never been tried.

## Download

[**Download Falkonda for Linux**](https://github.com/falkonda/falkonda-ecad/releases/latest/download/ecad-linux.tar.xz)
(about 47 MB, for 64-bit PCs with a system from 2018 or newer)

1. Unpack the file.
2. Open the folder and double-click **Install Falkonda**. It asks for no password.
3. Falkonda opens, and is in the app menu from now on.

If nothing happens, right-click it and choose *Run as a program*. The command `ecad` comes with it: type `ecad help`
in a new terminal. If it is not found, log out and in once.

For a newer version, do the same again. Your designs and settings stay. To take it away, right-click Falkonda in the
app menu and choose *Remove Falkonda*.

## Build it yourself

You need [Rust](https://rustup.rs) 1.95 or newer, and on Ubuntu or Debian these packages:

```sh
sudo apt install build-essential pkg-config libasound2-dev
```

Then, in about 10 minutes on 4 cores:

```sh
git clone https://github.com/falkonda/falkonda-ecad
cd falkonda-ecad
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
[Send it to us](https://github.com/falkonda/falkonda-ecad/issues/new/choose) with a word on what you did.

If it names `libxkbcommon-x11.so`, that library is missing. On Ubuntu or Debian:
`sudo apt install libxkbcommon-x11-0`.
