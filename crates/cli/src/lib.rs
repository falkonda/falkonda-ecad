//! The command `ecad`: everything that the window can do, without one.

mod advice;
mod along;
mod around;
mod block;
mod buy;
mod cases;
mod draw_pads;
mod draw_part;
mod instead;
mod arrange;
mod convert;
mod coil;
mod drag;
mod drawing;
mod exchange;
mod diff;
mod draw;
mod earlier;
mod drc;
mod erc;
mod edge;
mod eye;
mod noise;
mod vna;
mod fab;
mod fanout;
mod feed;
mod files;
mod fill;
mod first;
mod flex;
mod fix;
mod import;
mod info;
mod intent;
mod make;
mod mask;
mod repair;
mod repeat;
mod names;
mod print;
mod join;
mod judge;
mod keep_out;
mod layers;
mod layouts;
mod measure;
mod merge;
mod mistakes;
mod netlist;
mod new;
mod number;
mod parts;
mod line_up;
mod pins;
mod place;
mod product;
mod replace;
mod table;
mod roles;
mod route;
mod rules;
mod roundtrip;
mod script;
pub mod serve;
mod bench;
mod impedance;
mod live;
mod shift;
mod signals;
mod simulate;
pub mod skill;
mod step;
mod panel;
mod suits;
mod tidy;
mod trace;
mod track;
mod tune;
mod update;
pub mod upgrade;
mod variants;
mod vias;
mod shape;
mod why;
mod widths;

use std::process::ExitCode;

const HELP: &str = "\
ecad: tools for KiCad boards and schematics

  ecad roundtrip [-v] PATH...   read and write files, and check that nothing changes
  ecad new FOLDER/NAME          a new project: an empty schematic, and an empty board beside it
  ecad info PATH...             what is on a board, or what we cannot read on many
  ecad import FILE [FOLDER]     make a project of a design from another program: Altium, Eagle,
                                Allegro, OrCAD, PADS (.asc), or EasyEDA (.epro, .epro2, or
                                the .json files that EasyEDA Standard exports, or a zip of them)
  ecad import OLD [FOLDER]      a folder or a zip: all designs in it and below become projects, and
                                its libraries become your own, for every project
      --no-parts                only the designs
      --parts-to FOLDER         keep the libraries there
  ecad convert FILE...          make files of today from .sch and .lib files of KiCad 5 and older
      --replace                 even if there are such files already
  ecad draw FILE PICTURE.png    draw a board or a page of a schematic
      --back  --page NUMBER  --width PIXELS  --at X Y WIDTH_IN_MM
      --colors NAME             dark, light, contrast or kicad, or a colour file of KiCad (.json)
  ecad print FILE OUT.pdf       all pages of a schematic, or all layers of a board in true size
      or OUT.svg                a file for each page or layer
      --page N                  only this page of a schematic
      --layers F.Cu,Edge.Cuts   these layers on one page, the last on top; --back: from behind
      --black  --scale NUMBER   without colours; larger or smaller
      --no-frame                boards without the page frame and title block
  ecad drawing BOARD OUT.pdf    drawings for the board house and for assembly: sizes, layers, holes, notes, and
                                where each part goes; OUT.svg makes a file for each sheet
  ecad factory BOARD [NAME]     which factory can make what is on the board, what is outside its limits, and what
                                costs extra
  ecad ipc2581 BOARD OUT.xml    the whole board in one file for a factory (IPC-2581 C): copper, holes, layers,
                                nets and parts
  ecad odb BOARD OUT.tgz        the same in the format ODB++
  ecad step BOARD OUT.step      the board with its parts for mechanical programs, holes and round edges exact
      --no-parts  --vias        the bare board; also the holes of vias
      --all-parts               also parts that are not fitted
      --flat  --fold 50         a board with bends flat, or half folded, instead of folded as its bends say
  ecad netlist SCHEMATIC        what connects to what, under KiCad's net names
  ecad simulate SCHEMATIC       simulate what the schematic or its workbook asks for
      --run \".tran 1u 10m\"     or an analysis of your own: .op, .dc, .ac or .tran
      --show \"V(/out)\"         signals to show, such as I(R1), P(U1) or db(V(/out)/V(/in))
      --measure \"RMS V(/out)\"  also MIN, MAX, AVG, PP, INTEG, FIND, WHEN and TRIG
      --step R1=1k,2k,5k       again with other values of a part, or temp=-40,25,85; 1k..10k*5 for five
      --spread 200  --worst    so many times with each part somewhere within its tolerance: how far the
                               numbers go, and which part it comes from; and the worst that can be
      --tolerance R1=0.1%      or R=5% C=20%. Else the field Tolerance counts, or 1 % for resistors,
                               10 % for capacitors and 20 % for coils
      --input V1               for .ac: where a signal of 1 V comes in, if no source says it
      --supply /VIN=12         feed a net with a steady voltage, as through a plug; repeat it for more
      --signal /in=0.1,1k      put a sine in at a net: volts from the middle to the top, and hertz
      --table FILE.csv          save all values
      --signals                 list the signals that there are
      --netlist                 write the netlist for SPICE instead
  ecad simulate FILE.cir        the same for a netlist for SPICE (.cir .ckt .sp .spi .spice .net)
  ecad simulate BOARD           power up a whole board: voltages, currents and heat. Parts without
                                a model get one that is common for their kind
      --supply VIN=12           a voltage that you know better
      --load +3V3=0.5           a current that something outside takes, or a part: U1=80m
                                Q1=2.6W is the heat of a part that takes nothing by itself
                                (a field Load of the part keeps it: 2A, 5W, 1A 3A or +1V0=3A +1V8=1A)
      --around 40  --wind 1     the temperature around the board, and moving air in m/s
      --picture WARM.png        a picture of how warm both sides get
      --table FILE.csv          save how all supplies come up when the board is plugged in, and what
                                happens to them when all chips take their most at once
      --all  --netlist          list every part and its model; write the netlist for SPICE
  ecad first BOARD              the first switch-on of the real board: what to look at, where to measure, what
                                it should be, and what is probably broken if it is not
      +5V=5.02 +3V3=1.1         what your meter showed: names the likely causes, and where to measure next
      --supply VIN=12           a voltage that you know better
      --netlist --over-time     that of the board when it is plugged in
  ecad live BOARD STEP...       run the board as if it lay on the table: which lights shine, what swings
      press SW1  release SW1    a button; on SW2 and off SW2 for a switch
      set RV1=0.3               a knob, from 0 to 1
      set U1.PB0=high           a pin that a program would move: high, low, free, 5Hz, or 1kHz@20
                                for one that is high for 20 % of the time
      pull J1  plug J1          a cable or battery
      say \"text\\n\"           type something to the serial port of the processor
      wait 0.2                  so many seconds between the steps
      serve                     let it run at its real pace until Ctrl+C, so that a browser can open
                                its web page; serve 60 for a minute
      join                      join the Wi-Fi network that the board opens itself
      --wifi NAME  --password TEXT  another router than the one that the program looks for
      --internet                let the program reach the internet
      --program [U1=]FILE.hex   the program of a processor (ATmega328P, STM32F103, RP2040,
                                ESP32-C6), also .elf, .bin, .uf2 or, for the last two, main.py.
                                Without it, the newest one near the board is taken
      --watch A,B               only these nets; --table FILE.csv: save what they do
      --netlist                 write the netlist for SPICE
  ecad erc SCHEMATIC            find electrical mistakes
      --errors                  leave out warnings
      --all  --json             add what the project excluded; print for programs
  ecad number SCHEMATIC         give a number to the parts that have none
      --all  --regroup          to all parts, and also decide again which units go together
      --by-rows  --by-columns  --hundreds  --thousands  --after NUMBER  --try
  ecad tidy SCHEMATIC           make all pages easier to read; what is connected stays the same
      --try                     only tell what would change
  ecad around SCHEMATIC [CHIP...]
                            what is missing around chips, why, and how sure that is
      --add                     also draw it and connect it
  ecad feed SCHEMATIC           which supplies nothing feeds
      --add                     also draw a connector for them
  ecad join SCHEMATIC CHIP CHIP [INTERFACE]
                            which pins of two chips belong together, such as I2C or USB
      --add                     also connect them
  ecad mistakes SCHEMATIC       swapped lines, missing pull-ups, too high levels, battery plugs
  ecad block SCHEMATIC make NAME PART...
                            give parts a page of their own, with a box and pins in their place
  ecad block SCHEMATIC again NAME
                            use a block once more
  ecad block SCHEMATIC keep NAME [--replace]
                            keep a block for other projects, with its finished layout if the board
                            beside the schematic has one
  ecad block SCHEMATIC put NAME
                            add a block that was kept; `ecad block list` shows them
  ecad block SCHEMATIC ready usb-c [--power-only]
                            add a USB-C input with all that belongs to it
  ecad block SCHEMATIC ready supply --in LOW[-HIGH] --out VOLTS --current AMPS [--air DEGREES]
                            work out a supply from the datasheets, say why, and add it
      --try                     only show it
  ecad trace SCHEMATIC NET PAGE.kicad_sch
                            draw one signal through all sheets on a page of its own
  ecad place SCHEMATIC LIBRARY:NAME [X Y]
                            put a symbol on the first page, or all with LIBRARY:*
  ecad parts find WORDS...      look for a part in all libraries, also those inside the program
      --footprints  --project FOLDER
  ecad parts add FILE...        add parts from zips of part sites, and libraries of KiCad, Altium,
                                Eagle and EasyEDA
      --replace                 instead of parts with the same name
      --to FOLDER               and not to the library of your own
  ecad parts read SHEET.pdf...  make parts from data sheets alone: symbol, footprint, 3D body
      --look                    only show what was read, and what to look at
      --small-pads  --large-pads  --replace  --to FOLDER
  ecad parts get NUMBER         open the page with the data sheet of an order number, and make the
                                part as soon as you have saved the PDF
      --from FOLDER             where the browser saves, if not in the usual folder
      --link                    only show the address
      --replace  --to FOLDER
  ecad parts make NAME          make a part from its datasheet
      --pins TABLE.txt          the pin table, as copied; \"-\" reads it from the input
      --column NUMBER           which of the columns with pin numbers, if there are several
      --package TSSOP pitch=0.65 ...
                            its dimensions; ecad parts packages lists what each needs
      --footprint LIBRARY:NAME  instead of a package
      --small-pads  --large-pads  --description TEXT  --keywords WORDS  --datasheet LINK
      --reference LETTER  --replace  --to FOLDER
  ecad parts packs              packs of parts outside of the program. The search finds their parts,
                                and only what you take of them is loaded
      add ADDRESS...            https://... or a file; again for a newer one
      load NAME...              all of a pack, to work without a network
      remove NAME...
  ecad parts share FILE.pack --licence CC0-1.0
                                make a pack of your own parts for others, 3D files included
      --name TEXT  --credits TEXT  --library NAME ...  --from FOLDER
  ecad parts edit NAME          shows the pins of a symbol, and changes it. One of another library is
                            copied into your own parts first
      --pin 3 [--name EN] [--number 4] [--kind input] [--look inverted] [--side left]
              [--at X Y] [--length MM] [--hidden yes]
      --add-pin [the same]  --remove-pin 3  --swap 3 4  --arrange
      --field Datasheet https://…  --rename NAME  --try
  ecad parts pads NAME          shows the pads of a footprint, and changes it; with --new it begins an empty
                            one. One of another library is copied into your own parts first
      --pad 3 [--size W H] [--at X Y] [--angle DEG] [--number 4] [--shape oval] [--round 25]
              [--kind smd|through|hole|edge] [--hole D] [--slot W H] [--back yes] [--paste no]
              [--open no] [--mask MM] [--paste-margin MM] [--clearance MM] [--join solid]
      --add-pad [the same]  --remove-pad 3  --swap 3 4  --pad all changes every one
      --copies 7 0 1.27 [--step 1]  copies what was named last, with numbers that go on
      --count-around 1  --count-rows A1   numbers in the order of a chip, or row by row
      --line LAYER X Y X Y  --box LAYER X Y X Y  --circle LAYER X Y R  --arc LAYER X Y X Y X Y
      --area LAYER X Y X Y X Y...  --text LAYER X Y WORDS   layers: print, body, room, copper,
              mask, paste, edge or a name such as B.SilkS; --pen MM before it sets the line
      --room [MM]               draws the free room around it; --middle puts the origin in the middle
      --mount surface|through|other  --description TEXT  --keywords WORDS  --model FILE
      --rename NAME  --try
  ecad parts give NAME --maker WHO   checks an own part and packs it for everyone, for falkonda/parts
      [--datasheet ADDRESS] [--description TEXT] [--to FILE.zip]
  ecad parts follow             looks for new parts in that collection now
  ecad parts keep SCHEMATIC     copy the parts it uses into the project, so that it opens anywhere,
                                also in KiCad. The window does it when it saves
  ecad parts buy DESIGN         what its parts cost, who has them, and what is missing
      --boards NUMBER           for so many boards
      --fill                    give plain resistors and capacitors an order number, in the schematic
      --list FILE.csv           a list to upload at a shop
      --prices FILE ...         read what the shop made of it: CSV, XLS, XLSX or ODS
      --ask                     ask the shops you have a free key for. Only order numbers are sent
      --only SHOP               all from one shop, instead of the cheapest for each part
      --variant NAME
  ecad parts instead PART       other parts with the same pins, package and function, and what is worse
      SCHEMATIC REFERENCE       for a part of a design
      --take NAME               put that one into the schematic
      --package FOOTPRINT  --all
  ecad parts check FOLDER       looks for mistakes in a collection of parts, such as falkonda/parts
      --card FILE...            shows these parts, to compare them with their data sheets
  ecad parts collect FILE... --to FOLDER --maker NAME   adds parts to a collection
  ecad parts have [PART COUNT]  what you have at home, which needs not be bought
  ecad parts have used SCHEMATIC --boards NUMBER
                                take what these boards needed out of it
  ecad parts shops              the shops that can be asked, and how to get a free key
      farnell COUNTRY | tme COUNTRY | remove SHOP
  ecad make SCHEMATIC           the whole way: a board with all parts placed and connected, checked,
                                and the files for the factory
      -o BOARD  --to FOLDER     other places for them
      --layers NUMBER           so many copper layers, whatever would be best
      --shape SHAPE|DRAWING     of this shape, with the options of `ecad shape`
      --seconds NUMBER          stop placing and connecting then
      --anyway                  write the files even if something is not finished
  ecad layouts SCHEMATIC        finished boards to choose from: the usual one, the smallest, the cheapest
                                to make and the coolest, each in a folder of its own
      --to FOLDER  --seconds NUMBER
      --round                   circles instead of rectangles
      --keep WHAT               what not to give up for a small board: packages, one-side, tracks,
                                layers, or all
  ecad shape BOARD [SHAPE]      the shape of the board and its sizes, or another one for it:
                                40x30, 40x30 r3, circle 50, ring 60/20, L 60x40/30x20 bottom left
                                or from a drawing of its case, a DXF file
      -o FILE                   into another file
      --line NUMBER             which closed line of the drawing is the board
      --gap MM                  how much smaller the board is than that line
      --unit NAME               what the drawing is in, if it says it wrongly: mm, cm, m, in, mil
  ecad shape DRAWING            the closed lines of a drawing, and which are the board and its holes
  ecad fix FILE [PART WHERE...]  where you want a part, on every board made from this schematic, or on a BOARD:
                                left, right, top or bottom edge, with the millimetres from its end if
                                you like; middle; at X Y; front, back; turned ANGLE; or free
                                (X Y from the upper left corner, y down, to the origin of the footprint).
                                For two rows of pins that hold one module: 25.4 from U1A, or alone
  ecad heights FILE [front MM] [back MM]
                                how tall parts may be on a side, and how tall they are. A rule area
                                named \"max 5 mm\" says it for a place
  ecad layers SCHEMATIC [NUMBER]
                                which copper layers the board should have, why, how a maker builds
                                them, and what gets worse with fewer; also of a BOARD
  ecad signals BOARD            how wide the tracks of fast signals have to be on each layer and why,
                                and which lines have to be equally long
      --set                     write it as net classes, tuning profiles and rules
      --all                     also signals that somebody chose a net class for
  ecad edge BOARD [NET...]      how clocks and other plain logic arrive: how late, how much they ring, and which
                                resistor calms them
      --rise NS --ohms OHMS     how steep and how strong the chip that sends is, if known
  ecad eye BOARD [NET...]       what each receiver sees of the fast signals, whether that is enough,
                                and what would make it better
      --speed GBIT              other than the usual speed of each kind, in Gbit/s
      --all                     each way, not only those that are too bad
  ecad noise BOARD [NET=MHZ...] which signals and regulators a test house would hear, with which cable, against
                                FCC and CE limits, and what makes them quieter. An estimate, never a pass
      --all                     each of them, not only the ten loudest
  ecad impedance BOARD [NET|PART...]
                                whether each chip gets its current without its supply shaking: the
                                impedance of the supply from 10 kHz to 1 GHz with all capacitors and
                                copper areas, the most it should be, why it is higher, and which
                                capacitors to change or add
      --allow PERCENT           by how much supplies may shake; else 5
      --step PART=AMPS          how much current a chip changes at once; else half of its most
      --supply NET=VOLTS --load NET|PART=AMPS
                                replace a guess, as for simulate
      --spare                   also the capacitors that no chip would miss
      --all                     also every capacitor, and supplies on which all is well
      --picture FILE.svg --table FILE.csv
                                the impedance at each frequency, drawn or as numbers
      --to FILE.s1p             the same of one chip for other programs
  ecad vna BOARD                what a network analyzer would see of the antennas made of copper, and which
                                small parts match them to 50 ohms; about 20 seconds for each.
                                Of coils for NFC: henries, losses, and the capacitor that tunes them
  ecad vna BOARD U1.21 [J3.1]   what comes back from a line and what gets through to the other end
      --band 2400-2483.5        in MHz; else by the names of the parts
      --over MEASURED.s1p       lays the file of a real analyzer over it
      --picture FILE.svg        what comes back, and the Smith chart
      --to FILE.s1p             as a file that other programs read
      --antenna MAKER.s1p       what the maker of a bought antenna measured
      --chip PF                 the capacitor inside the chip of a coil
      --case MM                 a plastic lid so far above the board
      --tolerances              also with insulation that is 5 % off
      --harmonics               how well it sends the overtones of the chip, against FCC and CE limits
  ecad update SCHEMATIC BOARD   what the board needs to match its schematic
      --write                   also change the board, or make it if there is none
      --delete-extra  --by-reference  --keep-footprints  --locked-too  --as-kicad
      --no-layouts              new sheets are not laid out like equal ones that are finished, or like
                                the layout that is kept with their block
  ecad variants SCHEMATIC       the versions of a design, and what is different in each
  ecad variants SCHEMATIC NAME  make a version of this name, or change it
      --without PART...  --with PART...         parts that are not fitted, or are
      --set PART FIELD=VALUE...  --same PART...  another value, or no difference any more
      --about TEXT  --like NAME  --rename NEW  --delete
      The commands draw, erc, drc, simulate and fab take --variant NAME.
  ecad fill BOARD [-o FILE]     pour the copper of all zones anew, and make the teardrops
  ecad drc BOARD                find what breaks the design rules, and what differs from the
                                schematic next to it
      --errors  --no-schematic  leave out warnings, or the schematic
      --all  --json             add what the project hides and what was accepted; print for programs
      --accept NAME... --why REASON  --object NAME...
                                decide that findings are fine, or that they are not after all;
                                NAME is in brackets behind each, or a kind for all of that kind
      --hide KIND...  --show KIND...  decide which kinds matter in this project
      --move PART X Y [ANGLE]   only tell what would be in the way of a part if it were there, in mm;
                                give several to move them together
  ecad fab BOARD FOLDER         Gerbers, drill files, part positions and test points for making a
                                board
      --drill-origin            measure from the board's drill and place origin
  ecad panel BOARD FOLDER       several copies on one sheet with all files for the factory. How many, and
                                whether grooves or bridges hold them, is chosen and explained
      --across N  --down N      how many beside and below each other
      --score  --tabs           grooves (V-cut) to break along, or small bridges with holes
      --no-rails                without strips at the edges for the machine that puts parts on
  ecad product FILE             several boards that are one product: how they are joined, and what is wrong
                                between them. FILE ends in .ecad_product; each board stays a project of its own
      new PROJECT...            makes FILE of these boards and joins the plugs that clearly belong together
      add PROJECT... [--name NAME]    remove BOARD    rename BOARD NAME
      begin NAME Main.J3...     makes a new board that goes onto these plugs, or to them with a cable: with the
                                plugs that fit, their nets, and at the right places  [--same-size] [--small]
      join Main.J3 Eye.J1       joins two plugs. How is chosen, or say --plugged or --cable MM
          --wire MM2  --pins 1=2,2=1  --by-name    copper of a wire, which pins, or the pins by their names
      cut Main.J3               takes a connection out
      suggest [--join]          plugs that seem to belong together
      pins Main.J3              what each pin meets
      follow NET                where a net goes on over all boards
      fix [N...]                puts right what a cable can, all or by the numbers of the findings
      accept N...               says that findings are fine; --not that they are not after all
      together                  where each board stands in the case, and what is in the way of something else
      step OUT.step             all boards as they stand, with their parts and cables, for whoever draws the case
      gap Main.J3 MM|usual      how far apart two boards are that are plugged together
      put BOARD X,Y,Z [--turn DEGREES] [--over]    puts a board somewhere, or with free where its plugs want it
      make FOLDER               files for the factory of each board, one parts list, and tables of the cables
      --json                    for programs
  ecad line-up BOARD|SCHEMATIC HOW PART...
                                lines parts up or spreads them evenly, with their tracks or wires. HOW is left,
                                right, top, bottom, column (middles one below the other), row (beside each
                                other), across or down (the same gaps). Locked parts stay, and the others go by them
      --leave-tracks  --try     leave tracks and wires where they are, only tell what would move
      --anyway                  also if a track finds no way, or a part would lie on another
  ecad repeat BOARD             circuits that are there several times, such as equal channels
  ecad repeat BOARD PART...     lays all others out like the finished one that this part is in: parts,
                                tracks, vias and areas. Several parts are a circuit of your own
      --to PART...              only the copies that these parts are in
      --row  --column  --here   where they go, if not where it is best: beside it, below it, or right
                                where they stand
      --try                     only tell what would happen
  ecad replace SCHEMATIC|BOARD WHAT WITH
                                find and replace on all sheets, or in the texts of a board. Shows what would change
      --write                   replace it
      --in nets,values          only in nets, values, names (of parts), fields or texts
      --case  --whole           capital letters count, only where nothing stands beside it
      --anyway                  also where nets would be joined, or a name is taken
  ecad table SCHEMATIC [OUT.csv]
                                all parts with their fields as a table for a spreadsheet, alike ones on one line
      --each                    a line for each part
      --from CHANGED.csv        what a changed table would change in the schematic. --write changes it
  ecad pins BOARD [CHIP]        better pins for the processor, so that tracks get short and don't cross: what
                                moves, what stays and why. The schematic lies next to the board
      --write                   change the schematic and the board, and write pins.h and pins.py for the program
      --code                    only write the pins as they are for the program
      --keep 3,4  --free 7      pins that stay, and pins that may move although the schematic does not tell
      --routed-too              also nets that have tracks already; those tracks go
  ecad roles BOARD [SCHEMATIC]  what the parts and nets are for, and what belongs together
  ecad advice BOARD             tips about signals, power and noise
  ecad names BOARD              printed names that are wrong, missing, twice or beside another part,
                                and marks for pin 1 and polarity at the wrong pin
      --fix  -o FILE            correct what has one right answer; into another file
  ecad names BOARD print [WHICH] [-o FILE]
                                choose which names are printed: auto (those of small resistors and
                                capacitors only where nearly all have room), all, larger (no small
                                parts) or none. Names keep off pads, vias and each other
  ecad names FILE PART always|never|auto
                                the same for one part, on a board or in the schematic
  ecad why BOARD                what could be better on parts, tracks and vias, and why, and how many
                                are fine
  ecad why BOARD PLACE...       why the things there are as they are: what they join or serve, why
                                they go that way, and why this wide; as in R5, 120.5,80 or a net
  ecad arrange BOARD [-o FILE]  find the best places for the parts
      --route                   also route the best few, and take the one that comes out best;
                                without -o it goes to BOARD-arranged.kicad_pcb
      --seconds NUMBER          stop routing then
      --why                     say for each part why it goes there
      --all                     also move connectors and holes that are on the board
      --both-sides  --count LAYOUTS  --effort TIMES  --seed NUMBER
      --layers NUMBER           so many copper layers for a new board, whatever would be best
  ecad judge BOARD [OTHER...]   points for the places of the parts, as an engineer would give them who looks
                                over the board, and what could be better; who placed them does not matter
      --all                     every remark, not only the worst
      --json                    for other programs
  ecad mask BOARD COLOR [-o FILE]
                                the colour of the solder mask: green, red, yellow, blue, white,
                                black, purple, or your own as #RRGGBB
  ecad diff OLD NEW             what is different between two boards or two schematics, in words
  ecad diff FILE                what is different since the last commit of git, or else since the last save
      --git v1.0                since this commit, tag or branch
      --back 3                  since the third of the earlier versions (ecad earlier)
      --all                     also what only looks different, such as a part that moved on its page
      --json                    for other programs
  ecad merge BEFORE MINE THEIRS puts what two people changed into MINE, and says where they disagree
      -o FILE                   into this file instead
      --theirs                  where both changed the same, take theirs
  ecad merge --git              from now on git merges boards and schematics of this repository like this
  ecad earlier FILE             the versions from before a board or a schematic was saved over
  ecad earlier FILE --back N    go back to one of them; the one of now is kept too
  ecad upgrade                  put the newest version of Falkonda in place of this one
      --look                    only tell what is new
      --back                    go back to the version before
  ecad repair BOARD [-o FILE]   repair what breaks the design rules, where tracks and vias can do
                                that, and tell what stays and why. No repair causes a new mistake
      --try                     only tell what it would do
      --seconds NUMBER          stop then, with what is good so far
  ecad route BOARD [-o FILE]    make all connections that are missing, and pour the zones
      --again                   take the old tracks off first, but for locked ones
      --seconds NUMBER          stop then, with what is good so far
      --cores NUMBER            use only so many processor cores
                                what you want of it, if anything; names are those of nets or net
                                classes, with commas between them, and * and ? in them:
      --only NETS  --parts PARTS  --area X,Y,X,Y
                                only these nets, what these parts need, or what is in an area
      --first NETS  --skip NETS
                                lay these before all others; leave these for you
      --layers \"NETS: LAYERS\"  keep them on these layers, but for the way out of their pads, as in
                                \"SPI*: B.Cu; CLK: In1.Cu In2.Cu\"
      --no-vias NETS            keep them on one layer
      --ways \"F.Cu across, B.Cu down\"
                                how most tracks of a layer should run
      --via-price MM            how much further tracks go to save a via, 3 if left out
      --vias-in-pads yes        vias may stand in small pads where that saves room; the factory has
                                to fill and cap them
      --widths \"NETS: MM\"       how wide these tracks are where there is room, as in
                                \"+24V: 1 mm; LED*: 0.8 mm\"; with --again, those that were wider
                                than usual stay so without this
      --ground-vias no          none that only join the ground areas of all layers
      --pairs-apart CAN*        pairs whose lines need not lie side by side
      --lengths no              leaves the lengths of fast signals as they come out
      --short-vias \"no\"         all vias go through the whole board. Without it, blind, buried and
                                laser vias are used where they clearly help and can be made. Also
                                \"most 2\", \"at U1 U3\" or \"in 10 20 40 50\" (two corners in mm), or
                                several of these with ; between them
      --supply-areas no         no areas of copper around the pads and tracks of supplies on the outer
                                layers
      --gaps-through MM         gaps from so many millimetres on hold through all layers, 4 if left
                                out; \"no\" is on the same layer only
      --save                    keep all this in the project, for the next time and the window
      --no-wishes               without what the project holds, this time
      --costs                   lay it a second time without your wishes, to say what they cost;
                                done by itself where laying takes less than 20 s
  ecad rules BOARD              track widths, gaps, vias, net classes and limits, and which board
                                houses can make them; the router and the check go by them
      NAME=VALUE...             change some, in millimetres, as in track=0.15 gap=0.15 edge=0.3;
                                for a net class Motor.track=1.5 Motor.nets=\"OUT*,+24V\"
      factory=NAME              take the limits of JLCPCB, PCBWay, \"OSH Park\" or AISLER
      --remove CLASS            its nets are as all others then
  ecad track BOARD FROM TO...   lay a track between pads and points such as U1.3 and 120.5,80, and
                                push others aside; \"via\" after a point changes sides there, or
                                goes to the layer that follows, as in 120.5,80 via In2.Cu
      --pair  --single          both lines of a differential pair, or only one; if left out, both
                                where they start next to each other
      --together                also all tracks beside it that go to the same part, side by side
      --with U1.4,U1.5          also tracks from these pads, side by side
      --width MM  --gap MM      other sizes than the signal or current needs
      --one-width               don't get narrower at pads that are smaller than the track
      --layer NAME              where to start if the first pad goes through the board
      --around                  don't push anything
      --short-vias              vias end at the next layer for tracks, or at the one that is named, as
                                blind, buried or laser vias; the board costs more
      -o FILE  --try            save it there, or nothing
  ecad along BOARD FROM POINT... TO  lay tracks for all that connects two parts along a rough line,
                                as in U1 20,8 40,8 J1, side by side, and push others aside. From
                                a pad such as U1.3 or several such as U1.3,U1.4 only for those.
                                \"via\" after a point changes the layer, as for tracks. Supplies and
                                grounds are left out
      --layer NAME              where the line starts, the front if left out
      --near MM                 how far from the line does not matter, 1 if left out
      --width MM                another width than the signals or currents need
      --same-layer              leave open what has no way on the layers of the line
      --around                  don't push anything
      -o FILE  --try            save it there, or nothing
  ecad measure BOARD            write the sizes of the board on it, with arrows: how wide and high it is, and
                                where its screw holes are from the lower left corner. Or:
      --between U1.3 120.5,80   how far two pads or points are apart; --way across|down|straight, and
              [--beside MM]     how far beside them the line is, below zero above or to the left
      --radius X,Y              of the circle, arc or round hole there
      --note X,Y X,Y WORDS      words at the second place, with an arrow to the first
      --board  --no-holes       the board again, beside the others, and without its holes
      --units mm|inch|mil  --digits 3  --height MM --layer notes   how they are written
      -o FILE  --try            save it there, or nothing
  ecad keep-out BOARD           the areas that forbid something
  ecad keep-out BOARD X,Y X,Y [X,Y...]   keep an area free: two corners across, or all of them
      --no tracks,vias,copper   what is forbidden there: these three if left out; also pads, parts
      --layer F.Cu,B.Cu         only on these layers, all copper layers if left out
      --name NAME  -o FILE  --try
  ecad flex BOARD               what of the board bends and how, what would break or can't be made, and what is in
                                the way when it is folded. Or:
      whole                     the whole board becomes flexible; --thickness 0.11|0.12|0.2
      area X,Y X,Y [X,Y...]     a flexible area in a rigid board: two corners across, or all of them
           [--layers In1.Cu,In2.Cu]   the copper layers that go on through it, the two in the middle if left out
      bend X,Y [X,Y]            a bend there, straight across the flexible part or along the line of two points
           --angle 90  --up|--down  --radius MM  --moves   the radius that is good if left out; --moves if it bends
                                again and again, and not only once when it is put together
      stiffener J1              a plate under a part, or X,Y X,Y [X,Y...] with --side front|back
           --of fr4|polyimide|steel|aluminium  --thickness MM
      change 'Bend 1' ...       with the options above
      remove 'Bend 1' ...       take out areas, bends and stiffeners
      fix [NUMBER...]           put right what the list says can be put right
      -o FILE  --json
  ecad vias BOARD beside NET... rows of vias on both sides of tracks, or: edge  inside the edge of the board;
                                along X,Y X,Y...  on a line; in X,Y X,Y...  all over an area
      --net GND                 which net they are on, ground if left out
      --apart MM | --up-to GHZ  how far apart, or for which frequency they are a wall
      --gap MM  --via 0.6/0.3   how far from the tracks or the edge, and their size and hole
      -o FILE  --try            save it there, or nothing
  ecad drag BOARD FROM TO       drag the track or via at a point, as in 120.5,80 120.5,82, and
                                push others aside; or 120.5,80 by 0,2. Its ends stay connected
      --with POINT              and this one too, which keeps its distance; can be repeated
      --single                  only one line of a differential pair, not both
      --layer NAME              if there are tracks on several layers
      --around                  don't push anything
      --far                     as far as there is room, if there is none at the end
      -o FILE  --try            save it there, or nothing
  ecad move BOARD PART... to X,Y  move a part, or several that keep their distances, with its
                                tracks, and push others aside; or by X,Y. Says what has no room
      --turn DEGREES  --flip    turn it too, or take it to the other side; alone also in its place
      --around                  don't push anything
      --anyway                  also if a track has no room or something gets too close
      -o FILE  --try            save it there, or nothing
  ecad fanout BOARD PART...     lead all pads of a chip out, or only some, such as U1.A3: supplies
                                down to the copper that fills a layer, the rest past the last pads.
                                Says what has no way out, why, and what would help
      --layers F.Cu,In2.Cu      tracks only there; if left out, on all that are no planes
      --width MM  --via D/HOLE  other sizes than what fits best, such as --via 0.45/0.2
      --in-pads                 vias may stand in the pads; the factory has to fill and cap them
      --beyond MM               how far tracks go past the last pads
      -o FILE  --try            save it there, or nothing
  ecad tune BOARD [NET...]      make tracks as long as the rules of the board and its fast pairs
                                need, or only those nets, all as long as the longest of them.
                                Names may have * and ?, and leave out the sheet and bus, as in \"DQ?\"
      --to MM                   this long, not as the longest
      --shape NAME              accordion, trombone or sawtooth; if left out, what fits best
      --height MM  --space MM   how far from the track, and between two legs of a shape
      --chamfer                 cut corners, not round ones
      --again                   take off the shapes that are there first, also good ones
      --list                    only say how long they are
      -o FILE  --try            save it there, or nothing
  ecad intent BOARD             what each net carries: USB, clocks, supplies and their currents
  ecad widths BOARD [--gap MM]  the layer stack, and track widths for usual impedances
  ecad script FILE SCRIPT       read and change a board or a schematic with a script; \"-\" reads
                            it from the input
      -o FILE  save a board there       --try  save nothing
  ecad script --guide [--sheets]
                            how to write scripts for boards or schematics, also for a
                            language model
  ecad show FILE                show a schematic or a board in the window of Falkonda, which then
                            goes along with each change that a command writes to the file
  ecad serve [FILE]             a server through which a language model works on a board or a
                            schematic (MCP). Without a file, or with one that is open in a window
                            that lets an AI in, it works there and you see each step
  ecad skill                for an AI: how to make boards with these commands, on one page
      --install             tells the AI programs on this computer of it: Claude Code, Codex,
                            Gemini CLI, Cursor; --remove takes that back
  ecad notices              whose work is in this program, and under which licences
";

type Outcome = Result<ExitCode, Box<dyn std::error::Error>>;

/// Who reads what we print may stop early, such as `head`. That is no fault of ours.
fn end_with_the_reader() {
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |what| {
        let text = what.payload_as_str().unwrap_or_default();
        if text.starts_with("failed printing to std") && text.contains("Broken pipe") {
            std::process::exit(0);
        }
        usual(what);
    }));
}

/// Does what the words after the name of the program say.
pub fn run() -> ExitCode {
    end_with_the_reader();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    // Work of many minutes must not end at a folder that is not there.
    if let Some(folder) = args.windows(2).find(|w| w[0] == "-o").and_then(|w| std::path::Path::new(w[1]).parent()) {
        if let Err(e) = std::fs::create_dir_all(folder) {
            eprintln!("{}: {e}", folder.display());
            return ExitCode::from(2);
        }
    }
    let outcome: Outcome = match args.as_slice() {
        ["roundtrip", "-v", paths @ ..] if !paths.is_empty() => roundtrip::run(paths, true),
        ["roundtrip", paths @ ..] if !paths.is_empty() => roundtrip::run(paths, false),
        ["info", paths @ ..] if !paths.is_empty() => info::run(paths),
        ["import", words @ ..] if !words.is_empty() => import::run(words),
        ["convert", files @ ..] if !files.is_empty() => convert::run(files),
        ["new", path] => new::run(path),
        ["netlist", schematic] => netlist::run(schematic),
        ["first", board, options @ ..] => first::run(board, options),
        ["simulate", board, options @ ..] if board.ends_with(".kicad_pcb") => bench::run(board, options),
        ["simulate", file, options @ ..] if simulate::is_netlist(file) => {
            simulate::run_netlist(file, options)
        }
        ["simulate", schematic, options @ ..] => simulate::run(schematic, options),
        ["live", board, words @ ..] => live::run(board, words),
        ["erc", schematic, options @ ..] => erc::run(schematic, options),
        ["number", schematic, options @ ..] => number::run(schematic, options),
        ["place", schematic, id, place @ ..] => place::run(schematic, id, place),
        ["parts", what, words @ ..] => parts::run(what, words),
        ["variants", schematic, words @ ..] => variants::run(schematic, words),
        ["print", file, out, options @ ..] => print::run(file, out, options),
        ["ipc2581", file, out, options @ ..] => exchange::ipc2581(file, out, options),
        ["panel", file, folder, options @ ..] => panel::run(file, folder, options),
        ["product", file, words @ ..] => product::run(file, words),
        ["line-up", file, options @ ..] => line_up::run(file, options),
        ["replace", file, options @ ..] => replace::run(file, options),
        ["table", file, options @ ..] => table::run(file, options),
        ["pins", file, options @ ..] => pins::run(file, options),
        ["factory", file] => suits::run(file, None),
        ["factory", file, name] => suits::run(file, Some(name)),
        ["odb", file, out, options @ ..] => exchange::odb(file, out, options),
        ["drawing", file, out, options @ ..] => drawing::run(file, out, options),
        ["step", file, out, options @ ..] => step::run(file, out, options),
        ["make", schematic, options @ ..] => make::run(schematic, options),
        ["fix", file, options @ ..] => fix::run(file, options),
        ["heights", file, options @ ..] => fix::heights(file, options),
        ["layouts", schematic, options @ ..] => layouts::run(schematic, options),
        ["layers", path, options @ ..] => layers::run(path, options),
        ["signals", board, options @ ..] => signals::run(board, options),
        ["edge", board, options @ ..] => edge::run(board, options),
        ["eye", board, options @ ..] => eye::run(board, options),
        ["impedance", board, options @ ..] => impedance::run(board, options),
        ["noise", board, options @ ..] => noise::run(board, options),
        ["vna", board, options @ ..] => vna::run(board, options),
        ["update", schematic, board, options @ ..] => update::run(schematic, board, options),
        ["fill", board, options @ ..] => fill::run(board, options),
        ["drc", board, options @ ..] => drc::run(board, options),
        ["fab", board, folder, options @ ..] => fab::run(board, folder, options),
        ["roles", board, options @ ..] => roles::run(board, options),
        ["advice", board] => advice::run(board),
        ["shape", board, options @ ..] => shape::run(board, options),
        ["names", board, options @ ..] => names::run(board, options),
        ["why", board, places @ ..] => why::run(board, places),
        ["arrange", board, options @ ..] => arrange::run(board, options),
        ["judge", options @ ..] => judge::run(options),
        ["mask", board, color, options @ ..] => mask::run(board, color, options),
        ["repair", board, options @ ..] => repair::run(board, options),
        ["diff", file, options @ ..] => diff::run(file, options),
        ["merge", options @ ..] => merge::run(options),
        ["earlier", file, options @ ..] => earlier::run(file, options),
        ["upgrade", options @ ..] => upgrade::run(options),
        ["route", words @ ..] if !words.is_empty() => route::run(words),
        ["rules", board, words @ ..] => rules::run(board, words),
        ["track", board, words @ ..] => track::run(board, words),
        ["measure", board, words @ ..] => measure::run(board, words),
        ["keep-out", board, words @ ..] => keep_out::run(board, words),
        ["flex", board, words @ ..] => flex::run(board, words),
        ["along", board, words @ ..] => along::run(board, words),
        ["drag", board, words @ ..] => drag::run(board, words),
        ["move", board, words @ ..] => shift::run(board, words),
        ["vias", board, words @ ..] => vias::run(board, words),
        ["fanout", board, words @ ..] => fanout::run(board, words),
        ["tune", board, words @ ..] => tune::run(board, words),
        ["intent", board] => intent::run(board),
        ["widths", board, options @ ..] => widths::run(board, options),
        ["script", "--guide"] => {
            print!("{}", ecad_script::GUIDE);
            Ok(ExitCode::SUCCESS)
        }
        ["script", "--guide", "--sheets"] => {
            print!("{}", ecad_script::SHEET_GUIDE);
            Ok(ExitCode::SUCCESS)
        }
        ["script", board, script, options @ ..] => script::run(board, script, options),
        ["tidy", schematic, options @ ..] => tidy::run(schematic, options),
        ["around", schematic, words @ ..] => around::run(schematic, words),
        ["feed", schematic] => feed::run(schematic, false),
        ["feed", schematic, "--add"] => feed::run(schematic, true),
        ["join", schematic, a, b, words @ ..] => join::run(schematic, a, b, words),
        ["block", words @ ..] => block::run(words),
        ["repeat", file, options @ ..] => repeat::run(file, options),
        ["mistakes", schematic] => mistakes::run(schematic),
        ["trace", schematic, net, page] => trace::run(schematic, net, page),
        ["show", file] => serve::show(file),
        ["serve"] => serve::run_in_window(),
        ["serve", file] => serve::run(file),
        ["skill", words @ ..] => skill::run(words),
        ["draw", board, picture, options @ ..] => draw::run(board, picture, options),
        ["notices"] => {
            print!("{}", include_str!("../../../NOTICES.txt"));
            Ok(ExitCode::SUCCESS)
        }
        [] | ["help" | "--help" | "-h", ..] => {
            print!("{HELP}");
            Ok(ExitCode::SUCCESS)
        }
        _ => {
            eprint!("{HELP}");
            Ok(ExitCode::from(2))
        }
    };
    // A board under a new name goes by the same rules as the one it came from.
    let boards = || args.iter().skip(1).filter(|a| a.ends_with(".kicad_pcb"));
    let out = args.windows(2).find(|w| w[0] == "-o" && w[1].ends_with(".kicad_pcb")).map(|w| w[1]);
    if let (Ok(_), Some(out), Some(from)) = (&outcome, out, out.and_then(|out| boards().find(|b| **b != out))) {
        if let Err(e) = ecad_finish::bring(from.as_ref(), out.as_ref()) {
            eprintln!("{out}: its rules could not be copied: {e}");
        }
    }
    outcome.unwrap_or_else(|e| {
        eprintln!("error: {e}");
        ExitCode::FAILURE
    })
}
