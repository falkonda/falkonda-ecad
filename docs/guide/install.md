# Install

Falkonda runs on Linux and Windows. On Windows it is new, and was only tried on test machines so far. macOS has never
been tried.

## Windows

[**Download Falkonda for Windows**](https://github.com/falkonda/falkonda-ecad/releases/latest/download/Falkonda-Setup.exe)
(about 54 MB, for 64-bit PCs with Windows 10 or 11)

1. Open the file. Windows may say that it protected your PC, because we don't have a signature yet. Click *More info*,
   then *Run anyway*.
2. Click through the installer. It asks for no password.
3. Falkonda is in the start menu from now on.

The command `ecad` comes with it: type `ecad help` in a new terminal. For a newer version, do the same again. Your
designs and settings stay. To take it away, open *Settings*, *Apps*, and remove Falkonda there.

## Linux

[**Download Falkonda for Linux**](https://github.com/falkonda/falkonda-ecad/releases/latest/download/ecad-linux.tar.xz)
(about 47 MB, for 64-bit PCs with a system from 2018 or newer)

1. Unpack the file.
2. Open the folder and double-click **Install Falkonda**. It asks for no password.
3. Falkonda opens, and is in the app menu from now on.

If nothing happens, right-click it and choose *Run as a program*. The command `ecad` comes with it: type `ecad help`
in a new terminal. If it is not found, log out and in once.

For a newer version, do the same again. Your designs and settings stay. To take it away, right-click Falkonda in the
app menu and choose *Remove Falkonda*.

## Without a window

For servers and computers without a screen there is the command `ecad` alone. It needs no graphics card and no
installation: unpack it and type `./ecad help` (on Windows `.\ecad.exe help`).

- [**For Linux**](https://github.com/falkonda/falkonda-ecad/releases/latest/download/ecad-headless-linux.tar.xz)
- [**For Windows**](https://github.com/falkonda/falkonda-ecad/releases/latest/download/ecad-headless-windows.zip)

## Build it yourself

You need [Rust](https://rustup.rs) 1.95 or newer. On Windows, let it install Microsoft's build tools when it asks, and
type the lines below in Git Bash. On Ubuntu or Debian you need these packages too:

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

It says why, and keeps that in a file: `~/.local/state/ecad/problem.txt` on Linux, `%APPDATA%\ecad\problem.txt` on
Windows.
[Send it to us](https://github.com/falkonda/falkonda-ecad/issues/new/choose) with a word on what you did.

If it names `libxkbcommon-x11.so`, that library is missing. On Ubuntu or Debian:
`sudo apt install libxkbcommon-x11-0`.
