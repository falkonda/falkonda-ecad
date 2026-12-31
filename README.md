<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/pictures/falkonda-on-dark.webp">
    <img src="docs/pictures/falkonda-on-light.webp" alt="Falkonda. Draw the schematic. Falkonda makes the board. One board in four views: placed, routed, built in 3D, switched on">
  </picture>
</p>

<p align="center">
  <b>Circuit boards from the schematic to the factory, in one fast, native program written in Rust.</b><br>
  No cloud, no setup, no language model needed. Opens and saves KiCad's own files.
</p>

<p align="center">
  <a href="LICENSE"><img alt="License: GPL-3.0-or-later" src="https://img.shields.io/badge/license-GPL--3.0--or--later-F24A1D"></a>
  <img alt="Rust 1.95+" src="https://img.shields.io/badge/rust-1.95%2B-F24A1D">
  <img alt="Runs on Linux and Windows" src="https://img.shields.io/badge/runs%20on-Linux%20%7C%20Windows-F24A1D">
</p>

<p align="center">
  <a href="https://github.com/falkonda/falkonda-ecad/releases/latest"><b>Download</b></a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="#what-it-does">What it does</a> ·
  <a href="#measured-not-promised">Numbers</a> ·
  <a href="#what-is-missing">What is missing</a> ·
  <a href="#how-to-help">How to help</a>
</p>

![From the schematic of a weather station, Falkonda places the parts, makes the board smaller, lays its tracks, shows it in 3D and switches it on](docs/pictures/schematic-to-board.gif)

<p align="center"><i>A weather station with 35 parts: one click, and 66 seconds later it is placed, routed and checked.</i></p>

## What it does

### It draws what a chip needs

![One chip was placed on an empty page. Falkonda drew the capacitors, the reset, the crystal and the power connector around it](docs/pictures/chip-to-circuit.webp)

Place a chip and press <kbd>Shift</kbd> <kbd>A</kbd>: its capacitors, reset, crystal and supplies are drawn and wired.
One more click draws the connector for the power, and another marks the pins you don't need. Here only U1 was
placed by hand. A line at the bottom always says what is still open, why it matters, and offers to do it.

### It makes the board, and tells you why

<table>
<tr>
<td width="50%" valign="top"><img src="docs/pictures/pick-a-board.webp" alt="Finished boards side by side at the same scale, with what the smallest one costs more"><br>
<b>Placing.</b> Several finished boards to choose from, each at its true size: smallest, cheapest, coolest. In any shape, also from a drawing of your case.</td>
<td width="50%" valign="top"><img src="docs/pictures/tracks-around-a-chip.webp" alt="Tracks around a chip, laid by the autorouter"><br>
<b>Routing.</b> The whole board at once, or by hand with push and shove, pairs, buses, length tuning, and whole buses along a line you draw.</td>
</tr>
<tr>
<td valign="top"><img src="docs/pictures/why-it-is-there.webp" alt="A note at a chip says what it does here and why its capacitor is close enough"><br>
<b>"Why?"</b> Point at a part, a track or a via and press <kbd>?</kbd> to read why it is there and what would be better.</td>
<td valign="top"><img src="docs/pictures/power-and-heat.webp" alt="The board in the colours of its warmth, with the warmest chips listed"><br>
<b>Power and heat.</b> How warm each chip gets, and what happens in the first microseconds after you plug it in.</td>
</tr>
</table>

### It runs your board before you order it

![The weather station running in Falkonda: its display shows the time and the weather, a blue lamp glows, and sliders set what the sensors feel](docs/pictures/station-runs.webp)

This board has never been built. Here it runs its real STM32 program: the display shows what the sensors
measure, and the sliders are the weather. Press its buttons, pull its plug, change the program.
ATmega328P, STM32F103, RP2040 (Raspberry Pi Pico) and ESP32-C6 run the same file that you would flash.

### It shows what you will hold

![The finished board in 3D with all its parts](docs/pictures/station-in-3d.webp)

Real part shapes, in any colour of solder mask. Then one click makes the files for the factory, and says which factories can make the board and what makes it dearer.

**Everything it chose can be changed**, down to [each width, gap and via](docs/guide/routing-rules.md). Change the schematic later, and one key brings it to the board. What a
save replaces is kept, so you can go back. Everything the window does is also a command.
If you use an AI, [watch it work on your open board](docs/guide/work-with-an-ai.md), and stop it or take its steps back at any time. Falkonda also opens
designs from Altium, Eagle, EasyEDA, Allegro, OrCAD and PADS. [The whole list](docs/what-works.md).

> [!WARNING]
> A clean check is not a tested board. Look through every design before you order it. A board with mains
> voltage must be checked by someone qualified, whatever Falkonda says.

## Measured, not promised

We took the tracks off 44 boards from KiCad's demos and tests and let the autorouter lay them again: 12,065
connections, all boards together in about 21 minutes on three processor cores.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/pictures/router-on-dark.svg">
  <img src="docs/pictures/router-on-light.svg" alt="Connections left open: 388 as people laid them, 6 with Falkonda. Rule violations: 1,666 and 4. Track: 138.6 m and 111.1 m. Vias: 12,505 and 7,278.">
</picture>

Some of these boards were never finished, and people add ground vias and even out lengths on purpose, so fewer is
not always better. For 9 boards the rules were worked out from the old tracks. All 6 open connections are on one
board whose own pads break its rules. [How it was measured](docs/notes/autorouter-tests.md)

- **Another router on the same boards:** Freerouting 2.6, with up to 5 minutes for each board on one core, connected
  everything on 12 of the 44; Falkonda did on 43, with three cores and at most 4 min 9 s.
  [Details](docs/notes/autorouter-tests.md)
- **Ground beside fast signals:** 806 of 7,485 mm have no copper beside them for the current to come back; as people
  laid them, 1,314 of 9,271 mm.
- **Design check:** 77 of KiCad's 78 kinds; about 562,000 findings on 471 boards are the same as KiCad's.
  [More](docs/notes/design-checks.md)
- **Simulation:** 25 boards at rest within 0.14 % of ngspice. [More](docs/notes/board-simulation.md)
- **Library, built in:** 22,946 symbols, 15,476 footprints and 7,255 3D models by KiCad's library team, and 2,986
  parts of our own. [More](docs/notes/part-library.md)

## Quick start

> **Which one?** [Falkonda](https://github.com/falkonda/falkonda/releases/latest) is the main app: circuit boards and 3D parts, such as the case, in one
> window. This one has the same circuit boards alone, and is smaller. New things come to Falkonda first: the newest one here is
> 0.2.0 of 28 December 2026, so some of what stands above is not in it yet.

[**Download Falkonda for Linux**](https://github.com/falkonda/falkonda-ecad/releases/latest/download/ecad-linux.tar.xz)
(48 MB), unpack it, and double-click **Install Falkonda**. Or
[**download Falkonda for Windows**](https://github.com/falkonda/falkonda-ecad/releases/latest/download/Falkonda-Setup.exe) (56 MB) and open it.
Neither asks for a password. Windows warns about an unknown publisher: click *More info*, then *Run anyway*.
New versions [come by themselves](docs/guide/install.md#new-versions).
There is [the command alone](docs/guide/install.md#without-a-window) too, for servers.

The start screen has two courses that go from an empty page to a finished board: an LED (15 minutes) and a
lamp that blinks (45 minutes). Or open a KiCad project you already have. The [user guide](docs/README.md) shows the rest.

### Build it yourself

You need [Rust](https://rustup.rs) 1.95 or newer, and on Ubuntu or Debian these packages:

```sh
sudo apt install build-essential pkg-config libasound2-dev
```

Then, in about 10 minutes on 4 cores (the `export` line keeps it from taking much longer):

```sh
git clone https://github.com/falkonda/falkonda-ecad
cd falkonda-ecad
export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
cargo build --release -p ecad-app -p ecad-cli
target/release/ecad-app
```

### A board in ten seconds, without a window

Everything the window does is also a command. [examples/blinker.kern](examples/blinker.kern) draws the
schematic of a blinking lamp:

```sh
export PATH="$PWD/target/release:$PATH"
ecad new work/blink
ecad script work/blink/blink.kicad_sch examples/blinker.kern
ecad make work/blink/blink.kicad_sch         # from parts to factory files
ecad simulate work/blink/blink.kicad_pcb     # volts, amps, heat
ecad live work/blink/blink.kicad_pcb --watch OUT --table blink.csv wait 3
ecad-app work/blink/blink.kicad_pro             # look at it
```

`ecad help` lists all commands.

### Let an AI do it

Falkonda needs no AI, but any AI can use it: Claude Code, Codex, Gemini CLI, Cursor and others.

```sh
ecad skill --install
```

Start your AI again and write what you want: "Make me a night light with a coin cell and a switch." The skill teaches it the
commands, to look at its own board, and to say what it guessed. An AI that opens this repository finds
[the same skill](.agents/skills/ecad/SKILL.md) by itself.

## What is missing

- **Windows** was only tried on test machines so far, not on a real PC. **macOS** has never been tried.
- **Very large boards:** on a 12-layer board with 5,028 connections, with the parts where people placed them, the router
  leaves 1 open after 33 minutes, with laser vias. From the schematic alone, with parts that Falkonda placed itself, 79
  are open after 42 minutes, nearly all at one chip with 784 pins. That is not done yet. A dense Linux module with 12 layers and
  1,641 connections is complete after 16 minutes.
- **Processors:** STM32F4 and nRF52 don't run their programs yet; chips we don't know only draw current.
- **Blind, buried and laser vias:** the autorouter takes them where a connection has no room otherwise, and everywhere
  if the board is too full. It doesn't use them yet to make a board smaller or to save layers, and pairs of fast lines stay without.
- **Next:** buses laid as one, equal circuits laid alike, more import formats.
  [CLAUDE.md](CLAUDE.md#in-work-and-next) has the whole list.

## How to help

You don't need to know Rust. What helps most:

- **Open one of your boards** and [tell us](https://github.com/falkonda/falkonda-ecad/issues/new/choose) what is
  wrong, ugly or hard to find.
- **Compare with the real world:** you have a board on your desk that we can simulate? Measure it.
- **Try it on your Windows PC or on a Mac** and say what happens.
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
| [The user guide](docs/README.md) | From your first board to the files for the factory |
| [docs/what-works.md](docs/what-works.md) | Everything it can do today |
| [CONTRIBUTING.md](CONTRIBUTING.md) | Building, testing, sending a change |
| [docs/crates.md](docs/crates.md) | What each crate does |
| [docs/notes](docs/notes) | How each area works, its decisions, traps and numbers |
| Scripts | Guides for [boards](crates/script/GUIDE.md) and [schematics](crates/script/SHEET_GUIDE.md) |
| [crates/app/DESIGN.md](crates/app/DESIGN.md) | How the window looks, and why |

## License

Falkonda is free software under the [GNU GPL](LICENSE), version 3 or later, like KiCad. The parts of KiCad's
library, and their [3D models](crates/models/data/README.md), are by the KiCad library team, under
[CC-BY-SA 4.0 with an exception for designs](crates/library/data/README.md): what you design is yours.
[NOTICES.txt](NOTICES.txt) names everybody whose work is in it.

Falkonda began as a port of KiCad to Rust. It is a project of its own, not connected with the KiCad project
nor endorsed by it. KiCad and the other names here belong to their owners, and only say what Falkonda works with.
