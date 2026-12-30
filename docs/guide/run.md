# Run your board

![The weather station running](../pictures/station-runs.webp)

**Switch the board on and try it out** (`F11`). Press its buttons, turn its knobs, pull its plug, and watch its lamps
and displays. Sliders set what its sensors feel. There is nothing to set up.

## With your program

An ATmega328P, STM32F103, RP2040 or ESP32-C6 runs the file that you would flash: `.hex`, `.elf`, `.bin` or `.uf2`, and
`main.py` on an RP2040 or ESP32-C6. Falkonda takes the newest one near the board, or choose one under *Program*.

- What it prints stands below the program, and you can type to its serial port.
- **Wi-Fi** of the ESP32-C6 needs no setup: your program joins, and you open the web page of the board in your browser. The
  internet stays closed until you allow it.

Modules plugged onto your board run too: Raspberry Pi Pico, XIAO RP2040, Arduino Nano, Uno and Pro Mini, and Blue Pill.
If nothing else brings power, their own USB cable does. Pull it out and plug it in like any other.

Programs of other processors do not run yet. Those chips only draw their current.

## Without a window

Steps run one after the other:

```text
$ ecad live weather-station.kicad_pcb press SW1 wait 1
U1 (STM32F103C8T6) runs ./station.elf
After 1.2 s
  +3V3        3.3 V
  /SCL        17.5 mV to 3.3 V  260 kHz
...
Lights
  D1 (GREEN)  0 mA
  D2 (BLUE)   205 µA
```

It also lists all that you can press, plug in or set, such as `set U3.Temperature=30`.

## A circuit, before there is a board

![A filter, its circuit above and how it damps below](../pictures/circuit-plots.webp)

**The circuit, in plots** (`Shift F11`, on the schematic) shows its voltages at rest, over time, at each frequency, or while
one value changes. The voltages stand on the wires, too, and follow each change that you make.

- A supply called `+5V` has 5 V. Does the power come through a plug? Click a wire and feed it with a voltage.
- Click a wire and choose **Put a signal in** to try out a filter or an amplifier.
- **Values** tries several values of a part at once, **Tolerances** shows how far real parts move the result, and which one matters.
- Diodes, LEDs, transistors, operational amplifiers, comparators and simple regulators without a model get a usual one. The
  list at the left says which, and what is not simulated.

```text
$ ecad simulate amplifier.kicad_sch --signal /in=10m,1k
$ ecad simulate filter.kicad_sch --run ".ac dec 20 10 100k" --step C1=10n,22n,47n
$ ecad simulate supply.kicad_sch --supply /VIN=12
```

## Power and heat

![The board in the colours of its warmth](../pictures/power-and-heat.webp)

**Power and heat** (`F10`) shows how warm each chip gets, where voltage is lost, and what happens in the first
microseconds after you plug it in. As a command: `ecad simulate board.kicad_pcb`.

It also compares every part with what it is made for: a capacitor for 16 V at 24 V, a transistor with too much at its gate,
a thin contact with a large current. **Closest to what they are made for** lists them, and **Buy capacitors for this
voltage or more** tells what to order where the drawing says nothing. Write the voltage into the value, `10uF 50V`, and it is checked.

No part has exactly its value. **How far off they can be** tells what each supply can be on real boards, and which parts are
the cause. If a supply can get too high for a chip, it says so. Write `10k 0.1%` into a value for a better resistor.

### Is each supply quiet enough?

![The supply of a chip over frequency, with its limit](../pictures/supply-impedance.webp)

A chip takes its current in short bursts, and its supply must not shake. Click a supply in the list: the curve has to stay
below the line in the lit part. If it does not, Falkonda says which capacitor or which copper is the cause and what to
change. **Change this value** does it, on the board and in the schematic.

```text
$ ecad impedance board.kicad_pcb
VCC, 4.99 V
  U9  1.72 Ω at 28.7 MHz  should be 998 mΩ for steps of 250 mA  too high 17.8 MHz to 28.7 MHz
  U9: the way through C4 (32 %), the way through C6 (32 %), the way into U9 itself (30 %)
  To do: put 100 nF (0402) right beside U9. Then all is well.
```

How much its current changes at once is a guess. Your data sheet knows better: type it below the curve, or
`--step U9=100m`. `--spare` lists capacitors that no chip would miss, and `--to FILE.s1p` writes the curve for other programs.

It lists the values that nobody has checked against a data sheet. Give it the ones you know:
`--supply VIN=12`, `--load +3V3=0.5`.

## First switch-on

Your real board is here. **First switch-on** (`Shift F10`, or in the list of *Make*) takes you through it: what to look at, what to
measure without power, how to give it power with little current, then each voltage in the order in which it comes up.

![First switch-on: a wrong voltage and its likely causes](../pictures/first-switch-on.webp)

Both tips of your meter are marked on the board. Type what you read. If it is wrong, Falkonda names the parts that would
cause just that, the likeliest first, and where to measure next to tell them apart. A click on one shows where it is.

As a command, `ecad first board.kicad_pcb` prints all steps, and `ecad first board.kicad_pcb +5V=5.02 +3V3=0` names the causes.

It breaks each part once in the simulation and compares. So it knows single mistakes, not two at once, and it can be wrong. On a
board with mains it ends before the power: that is work for somebody who is trained.

## Antennas

The **network analyzer** (`F12`) measures antennas made of copper, coils for NFC and fast lines, and finds the small
parts that match them.
