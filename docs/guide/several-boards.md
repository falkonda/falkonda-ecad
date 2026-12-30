# Several boards in one product

A robot has a main board, a sensor and two motor drivers. Each of them is a project of its own, and each can be right by
itself while the product still doesn't work: the sensor has its pins in another order, or nobody gave it a ground.
Falkonda looks at all of them together.

## Join them

1. Open one of the boards. Click **Check** at the top, then **Several boards in one product**.
2. Under **Add the other boards** are the projects beside this one. Click one, or take **Choose a file…**
3. Plugs that clearly belong together are joined at once. Pairs that only seem to are listed with a button to join them.
4. For the others, click a plug on its board, then the plug it goes to. Falkonda chooses whether one sits in the other or
   a cable joins them. Click the line between them to change that, the length of the cable, or which pins it joins.

Every change is saved at once in a small file above your boards that ends in `.ecad_product`. **Undo** or Ctrl Z takes it
back. Your boards are never changed from here.

## Begin a new board from a plug

Click a plug that is still free and choose **Begin a new board…**. Give it a name and click **Begin the board**. Falkonda
makes a project beside the others and joins it at once:

- Its schematic has the plug that fits: a socket for pins, the other half for a small plug between boards, or the same plug
  again with a cable. Every pin has the net it has on the first board, with TX and RX swapped.
- On its board the plugs lie exactly where they meet the other ones, and are locked there. Other plugs of the first board
  that the new one sits on too have a tick.
- **Fitting** makes it as large as the first board, with the same screw holes, if the plugs reach over most of it, or else just
  as large as they need. **Same size** and **Small** decide that yourself.

What you should look at is said when it is done, such as a header that has to be soldered to the other side.

## What is checked

| | Example |
| --- | --- |
| Supplies | +5V of one board on GND or on 3.3 V of the other, a board that nothing feeds, two regulators on one line |
| Ground | two boards that talk and have none in common |
| Signals | SDA on SCL, TX on TX, two outputs on one line, 5 V into a chip that runs from 3.3 V |
| I2C | no resistor to the supply on any board, or too many of them together |
| Plugs | pins that don't lie alike, two headers that would swap their rows, a header that also goes in the wrong way round |
| Cables | wires or contacts that are too thin for what flows |

Each finding says what to do. Where the cable can put it right, **Cross the wires** does it. **Show in** and the name of
a board opens that board at the place, and **This is fine** puts away what you want to be so.

Falkonda goes by the names of the nets and the kinds of the pins. What nobody has named it can't judge: name the nets at
your plugs, and it finds more. How much a contact carries is a usual value for its kind. Look in the data sheet of the
maker before a cable carries as much as it can.

## Look at it in 3D

Choose **In 3D** at the top of the page. All boards stand there as they will in the case: those that are plugged together
lie over each other as far apart as their plugs hold them, and cables go from plug to plug.

- Drag to turn the view, scroll to come closer. Hold Shift or the right button to shift it.
- Click a board, then drag it to put it elsewhere. At the right you can set its height, turn it, or turn it over.
  **Find its place again** undoes all that.
- Parts of one board that are in the way of another board are told at the right, also while you look at the plugs.
- For boards that are plugged together, click their connection to see the distance **Between the boards**. Without 3D models it
  is the usual one for such plugs. Look it up in their data sheets and set it there.
- **Save as STEP** writes all of it into one file for whoever draws the case.

## Make everything

**Make all files** writes one folder for the whole product: the files for the factory of each board, `parts.csv` with the
parts of all boards in one list, `cables.csv` with each wire of each cable, and `cable-parts.csv` with the housings,
contacts and wire to order.

## As a command

```sh
ecad product robot.ecad_product new main/main.kicad_pro eye/eye.kicad_pro
ecad product robot.ecad_product                       # what is joined, and what is wrong
ecad product robot.ecad_product join main.J3 eye.J1 --cable 300
ecad product robot.ecad_product fix                   # cross wires where that helps
ecad product robot.ecad_product pins main.J3          # what each pin meets, and what to order
ecad product robot.ecad_product begin hat main.J1 main.J2   # a new board that sits on both
ecad product robot.ecad_product together              # where each board stands, and what is in the way
ecad product robot.ecad_product gap main.J5 11        # millimetres between two boards that are plugged together
ecad product robot.ecad_product put eye 40,0,12 --turn 90
ecad product robot.ecad_product step robot.step       # all of it for the case
ecad product robot.ecad_product make factory
```

It ends with an error as long as something is wrong, so it can stand in a check that runs by itself.
