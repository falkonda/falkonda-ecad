# Parts

KiCad's whole library is built in: 22,946 symbols, 15,476 footprints and 7,255 3D models, and 2,986 parts of our
own. Press `A` and search for a name, a value or what it does. A plain word is
enough: "button", "usb c" or "terminal block" shows the part that most people take first. The same as a command:

```text
$ ecad parts find BME280
Sensor:BME280	3-in-1 sensor, humidity, pressure, temperature, I2C and SPI interface, 1.71-3.6V, LGA-8
```

## A part that is missing

- **From its data sheet:** *Schematic → Make a part from its datasheet* reads the pins and the size from the PDF
  and makes the symbol, the footprint and a 3D body. As a command: `ecad parts read SHEET.pdf`.
- **From an order number:** `ecad parts get TPS54331DR` opens the page with its data sheet in your browser. Save
  the PDF, and the part is made.
- **From a part site:** *Schematic → Add downloaded parts*, or `ecad parts add FILE.zip`. It also takes libraries
  of KiCad, Altium, Eagle and EasyEDA.

Compare a new part with its data sheet before you order. `ecad parts read SHEET.pdf --look` lists what to look at.

## Share your own

*Schematic → Your parts and packs* loads packs of others and makes one of yours. Your projects keep a copy of the
parts they use, so they open anywhere, also in KiCad.
