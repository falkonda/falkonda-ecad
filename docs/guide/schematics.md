# Schematics

| To | Press |
| --- | --- |
| place a part | `A`, then search for a name, a value or what it does |
| draw a wire | `W`, then click one pin and the other; it keeps off other parts and wires |
| place ground or a supply | `P` |
| name a net | `L`; wires with the same name belong together |
| set a value | `V`; a resistor without one is asked for before the board is made |
| mark a pin as unused | `X` |
| number all parts | `Shift N` |

## Let Falkonda draw the boring parts

**Draw what a chip needs** (`Shift A`) adds the capacitors and resistors that belong around a chip, already
wired. It says why, and how sure it is:

```text
$ ecad around weather-station.kicad_sch
U5 pin 2 VCC: capacitor 100nF to ground
  feeds the short bursts of current that the chip takes; put it right at the pin
  72% sure: 51 of 75 open designs with a pin of this name have it
```

`ecad around FILE --add` draws them.

**Connect the power** is offered when a chip takes power but nothing feeds it. It draws one connector for all
such supplies, the ground symbols and all wires. `ecad feed FILE --add` does the same.

**A regulator feeds what fits.** Put an AMS1117-3.3 and an ATtiny85 on a page and draw what each of them needs:
the chip gets +3V3 from the regulator, and a line says so: "U2 runs from U1 (3.3 V)". An ESP32 beside a 5 V
regulator is not joined, as it takes 3 to 3.6 V, and Falkonda says that too. It knows the common chips from
their datasheets. For others it asks you to look, and never guesses.

**Add its memory** is offered for an RP2040 or RP2350, which starts from a flash chip beside it. One click draws
that chip with all its lines and parts.

**Mark all** says of all other open pins of a chip that they stay unused.

## Order

- **Tidy up the page** (`Shift T`) puts parts and wires in good order. What is connected stays the same.
- **Blocks** (`Shift B`) are circuits to use again, also in other projects and
  [with their finished layout](place-and-route.md#use-a-finished-layout-again). A USB-C input and supplies are ready-made.
- **Follow a signal** (`S`) shows its way through all sheets.
- **Open the file of any sheet** and the whole design opens, at that sheet.
- **Variants** (`Shift V`) are the same board with other parts on it.

## Find and replace

`Ctrl H` finds words on all sheets and on the board: names of nets, values, names of parts, footprints, and texts.

1. Type what you look for, press `Tab`, and type what to put there.
2. Each line shows a place, before and after. Take the tick away where it has to stay. **Show** goes there.
3. Click the button at the bottom right. It says how many places change.

A net is renamed on all sheets at once and stays one net. Where the new name is that of another net or part, the line
says so and has no tick, because the two nets would be joined. Afterwards `F8` brings the new names to the board.

As a command: `ecad replace my-board.kicad_sch SDA I2C_SDA` shows it, and `--write` does it.

## Change many parts at once

Select a part and click **Select all that are alike** (`Ctrl Shift A`), for example all with the same value. What you change at the right then
changes for all of them. On the board this works for tracks, vias and texts too.

## All parts in a table

**Table of all parts, to change many at once** in the list of all commands shows every part of every sheet, with its value, footprint and all its fields.

1. Parts that are alike share a line. Take the tick away at **One line for all that are alike** to see each part.
2. Click a cell and type. `Enter` goes down, `Tab` to the right. Drag over several cells first, and all of them change.
3. **New column…** adds a field of your own, such as an order number. The tick under *Fitted* says whether a part is put on the board.
4. `Ctrl Z` takes a change back.

A click on the name of a column sorts by it, and the field at the top left shows only parts with these words. Cells can be copied
to a spreadsheet and back. For more work there, click **Save as CSV…**, change the file, and take it back with **Open a CSV…**.

As commands: `ecad table my-board.kicad_sch parts.csv` writes the table. After you changed it,
`ecad table my-board.kicad_sch --from parts.csv` shows what is new, and `--write` puts it into the schematic.

## Mistakes

```sh
ecad erc my-board.kicad_sch        # electrical check
ecad mistakes my-board.kicad_sch   # swapped lines, missing pull-ups, levels that are too high, battery plugs that can be swapped
```
