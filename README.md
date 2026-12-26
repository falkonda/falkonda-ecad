<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/logo/falkonda-logo-on-dark.svg">
    <img src="docs/logo/falkonda-logo-on-light.svg" alt="Falkonda" height="64">
  </picture>
</p>

<p align="center">
  <b>Circuit boards from the schematic to the factory, in one program.</b><br>
  It places the parts, lays the tracks, checks the board, and switches it on before you order it.<br>
  Native, fast, open source, written in Rust. Opens and saves KiCad's own files.
</p>

<p align="center">
  <a href="LICENSE"><img alt="License: GPL-3.0-or-later" src="https://img.shields.io/badge/license-GPL--3.0--or--later-F24A1D"></a>
  <img alt="Rust 1.92+" src="https://img.shields.io/badge/rust-1.92%2B-F24A1D">
  <img alt="Runs on Linux" src="https://img.shields.io/badge/runs%20on-Linux-F24A1D">
</p>

![A weather station running in Falkonda: its display shows the time and the weather, a blue lamp glows on the board, and sliders set what the sensors feel](docs/pictures/running-board.webp)

<p align="center"><i>This board has never been built. Falkonda placed and routed it, and here it runs its real STM32
program: the display shows what the sensors measure, and the sliders are the weather.</i></p>

## What is Falkonda?

You draw a schematic. Falkonda does the rest, or as much of it as you want:

- **It makes the board.** It picks the number of layers, finds a place for each part, lays all tracks and
  pours the copper. No setup, no cloud, no language model. Everything it chose can be changed.
- **It tries the board out.** Press its buttons, turn its knobs, watch its lamps and displays. An
  ATmega328P, STM32F103 or ESP32-C6 runs the same program that you would flash.
- **It says why.** Point at a part, a track or a via, press `?`, and it tells you why it is there, why this
  wide, and what would be better.
- **It keeps your files.** Designs are KiCad files. What Falkonda doesn't understand, it keeps and writes back.

Falkonda is young. It works from an empty page to factory files today, and there is much left to do: see
[what is missing](#what-is-missing).

## From parts to a running board

![Falkonda places the parts of the weather station, makes the board smaller, lays its tracks, shows it in 3D and switches it on](docs/pictures/from-parts-to-board.gif)

| | |
| --- | --- |
| ![The board in 3D with all its parts](docs/pictures/board-3d.webp) | ![The warmth of the board in colours, with the warmest chips listed](docs/pictures/warmth.webp) |
| **In 3D**, with the real shapes of its parts | **Under power**: how warm it gets, and what happens when you plug it in |
| ![The finished tracks on two layers](docs/pictures/tracks.webp) | ![A note at a chip that says what it does here and why its capacitor is close enough](docs/pictures/why.webp) |
| **Placed and routed** by itself, 42 × 30 mm on two layers | **"Why?"** on any part, track or via |

## Measured

We hold every part against the real KiCad 11 and report the numbers as they are, also the bad ones.

**The autorouter**, on 41 finished boards from KiCad's demos and tests. Their tracks were taken off and laid
again; 12,088 connections, all boards together in 19 minutes:

| | As people laid them | Falkonda |
| --- | --- | --- |
| Connections still open | 381 | **6** |
| Rule violations, found by KiCad | 1,650 | **4** |
| Track | 138.0 m | **110.5 m** |
| Vias | 12,524 | **7,244** |

Some of these boards were never finished, and people add ground vias and even out lengths on purpose, so
fewer is not always better. All 6 open connections are on one board whose own pads break its rules.

**The rest:**

| | |
| --- | --- |
| Design check | 77 of KiCad's 78 kinds; about 562,000 findings on 471 boards are the same as KiCad's |
| Nets | all 230 test schematics connect as in KiCad |
| Simulation at rest | 25 boards within 0.14 % of ngspice |
| Library, inside the program | 22,946 symbols, 15,476 footprints and 7,255 3D models by KiCad's library team, and 2,986 parts of our own |

How each was measured is in the notes: [autorouter](docs/notes/autorouter-tests.md),
[design check](docs/notes/design-checks.md), [nets](docs/notes/port-architecture.md),
[simulation](docs/notes/board-simulation.md), [library](docs/notes/part-library.md),
and [whole boards against those of professionals](docs/notes/whole-boards.md).

## Quick start

There is no ready download yet, so you build it. You need [Rust](https://rustup.rs) 1.92 or newer, and on
Ubuntu or Debian these packages:

```sh
sudo apt install build-essential pkg-config libasound2-dev
```

Then, in about 10 minutes on 4 cores:

```sh
git clone https://github.com/roskuttan/kicad-rust
cd kicad-rust
export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16   # or it takes much longer
cargo build --release -p ecad-app -p ecad-cli
target/release/ecad-app
```

The start screen has two courses that go from an empty page to a finished board: an LED (15 minutes) and a
lamp that blinks (45 minutes). Or open a KiCad project you already have:

```sh
target/release/ecad-app my-board.kicad_pro
```

### A board in ten seconds, without a window

Everything the window does is also a command. [examples/blinker.kern](examples/blinker.kern) draws the
schematic of a blinking lamp:

```sh
export PATH="$PWD/target/release:$PATH"
ecad new work/blink
ecad script work/blink/blink.kicad_sch examples/blinker.kern
ecad make work/blink/blink.kicad_sch                 # places, routes, checks, writes the factory files
ecad simulate work/blink/blink.kicad_pcb             # volts, amps, heat, and the jump at plugging in
ecad live work/blink/blink.kicad_pcb --watch OUT --table blink.csv wait 3    # lets it blink
ecad-app work/blink/blink.kicad_pro                  # look at it
```

`ecad help` lists all commands.

## What works today

| | |
| --- | --- |
| **Schematics** | Several sheets, blocks to use again, variants, electrical check, the parts a chip needs around it drawn for you, tidying up |
| **Parts** | KiCad's whole library built in; search by value or order number; parts made from a data sheet (PDF); downloads from part sites |
| **Placing** | All parts at once, with a reason for each; any board shape, also from a DXF of the case; several finished boards to choose from: smallest, cheapest, coolest |
| **Routing** | Whole boards by themselves; by hand with push and shove, pairs, buses, length tuning, and all pads of a chip led out at once |
| **Fast signals** | Layer stack chosen with its reason; widths for each impedance; eye diagrams; a network analyzer for antennas; an estimate of radio noise against FCC and CE limits (never a pass) |
| **Checks** | KiCad's design rules and more, repairs with a preview, gaps for mains voltage |
| **Simulation** | Whole boards without setup: supplies, heat, start-up, buttons, lamps, displays, sensors, motors and sound; programs for ATmega328P, STM32F103 and ESP32-C6, with MicroPython and Wi-Fi on the last one; SPICE |
| **3D** | Real bodies with colours, in any colour of solder mask |
| **Import** | Altium, Eagle, EasyEDA (Standard and Pro), Allegro, OrCAD, PADS boards, and KiCad back to version 4 |
| **Factory** | Gerbers, drill files, part positions, parts list, electrical test, PDF |
| **Automation** | Scripts in [PartScript](https://github.com/roskuttan/PartScript), and a server (MCP) and a [skill](.claude/skills/ecad/SKILL.md) for language models |

> [!WARNING]
> A clean check is not a tested board. Look through every design before you order it. A board with mains
> voltage must be checked by someone qualified, whatever Falkonda says.

## What is missing

- **Windows and macOS** have never been tried.
- **Very large boards:** on a 12-layer board with 5,028 connections the router left 832 open after 42 minutes.
- **Processors:** STM32F4, RP2040 and nRF52 don't run their programs yet; chips we don't know only draw current.
- **Factory files:** no IPC-2581 and no ODB++ yet.
- **Next:** blind and buried vias, tolerances in the simulation, more import formats.
  [CLAUDE.md](CLAUDE.md#in-work-and-next) has the whole list.

## How to help

You don't need to know Rust. What helps most:

- **Open one of your boards** and [tell us](https://github.com/roskuttan/kicad-rust/issues/new/choose) what is
  wrong, ugly or hard to find.
- **Compare with the real world:** you have a board on your desk that we can simulate? Measure it.
- **Try it on Windows or macOS** and say what happens.
- **Write code:** [CONTRIBUTING.md](CONTRIBUTING.md) says how to build, test and send a change.

## Support Falkonda

Falkonda is free and stays open source. A star helps other people find it, and a good bug report helps as much
as code.

<!-- Once the page is online:
If it helps you, you can support its development on [GitHub Sponsors](https://github.com/sponsors/roskuttan).
-->

## Documentation

| | |
| --- | --- |
| [CONTRIBUTING.md](CONTRIBUTING.md) | Building, testing, sending a change |
| [docs/crates.md](docs/crates.md) | What each crate does |
| [docs/notes](docs/notes) | How each area works, its decisions, traps and numbers |
| Scripts | Guides for [boards](crates/script/GUIDE.md) and [schematics](crates/script/SHEET_GUIDE.md) |
| [crates/app/DESIGN.md](crates/app/DESIGN.md) | How the window looks, and why |

## License

Falkonda is free software under the [GNU GPL](LICENSE), version 3 or later, like KiCad. The parts of KiCad's
library, and their [3D models](crates/models/data/README.md), are by the KiCad library team, under
[CC-BY-SA 4.0 with an exception for designs](crates/library/data/README.md): what you design is yours.

Falkonda began as a port of KiCad to Rust. It is a project of its own, not connected with the KiCad project
nor endorsed by it. KiCad and the other names here belong to their owners, and only say what Falkonda works with.
