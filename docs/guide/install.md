# Install

Falkonda runs on Linux and Windows. On Windows it is new, and was only tried on test machines so far. macOS has never
been tried.

This is the Falkonda for circuit boards alone. [The main app](https://github.com/falkonda/falkonda/releases/latest) has the same circuit
boards and 3D parts in one window. Each of the two gets its own new versions. On Windows you can have one of them at a
time: the installer asks before this one takes the place of the main app. Your designs stay either way.

## Windows

[**Download Falkonda for Windows**](https://github.com/falkonda/falkonda-ecad/releases/latest/download/Falkonda-Setup.exe)
(about 56 MB, for 64-bit PCs with Windows 10 or 11)

1. Open the file. Windows may say that it protected your PC, because we don't have a signature yet. Click *More info*,
   then *Run anyway*.
2. Click through the installer. It asks for no password.
3. Falkonda is in the start menu from now on.

The command `ecad` comes with it: type `ecad help` in a new terminal. New versions come
[by themselves](#new-versions). To take it away, open *Settings*, *Apps*, and remove Falkonda there.

## Linux

[**Download Falkonda for Linux**](https://github.com/falkonda/falkonda-ecad/releases/latest/download/ecad-linux.tar.xz)
(about 48 MB, for 64-bit PCs with a system from 2018 or newer)

1. Unpack the file.
2. Open the folder and double-click **Install Falkonda**. It asks for no password.
3. Falkonda opens, and is in the app menu from now on.

If nothing happens, right-click it and choose *Run as a program*. The command `ecad` comes with it: type `ecad help`
in a new terminal. If it is not found, log out and in once.

New versions come [by themselves](#new-versions). To take it away, right-click Falkonda in the app menu and choose
*Remove Falkonda*.

## New versions

Falkonda fetches a new version while you work. When it is ready, a small sign in the top bar says *New version …*. Click it
to see what is new, then *Restart and update*. Your design opens again, and you are asked first about anything that is not
saved. *Later* makes the sign small until the next start.

- **Look for one now:** *New versions* on the start screen, or press Ctrl K and type *new version*. In a terminal:
  `ecad upgrade`.
- **Go back:** the same page has *Go back to* the version before, and so has `ecad upgrade --back`. If a new version does
  not open at all, the one before comes back by itself.
- **Switch it off:** untick *Get new versions automatically* on that page. Then it asks nobody until you look yourself.

Every few hours it asks GitHub for the newest version. It sends nothing about you or your designs.

Version 0.1.1 and older can't do this yet: download Falkonda once more and install it over the old one. Your designs and
settings stay. The command [without a window](#without-a-window) is always renewed that way.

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
