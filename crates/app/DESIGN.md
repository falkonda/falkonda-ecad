# How the window looks

Rules for everything that is drawn in the window. Colours and sizes are in `src/theme.rs`,
controls in `src/ui.rs`, the layout in `src/rooms.rs`. Use those and no numbers of your own. If
something is missing there, add it there.

## The idea

The window is the faceplate of an instrument, and the design is on its screen. Three things follow:

The owner picked this look ("Graphite") from three: dark and dense as the big professional programs. What looks
like a toy is wrong: large round shapes, thick lines, big letters, bright fields, drawings of things that could be shown.

1. **The design gets the room.** Panels are docked at the edges, flat, with dark seams between
   them. Nothing lies over the design but what belongs to a place on it (names, marks, a field at
   the text one types) and windows that ask for something.
2. **The interface has no colour of its own.** Panels are cool graphite, letters are nearly white, and
   what is active is light with dark letters (`ui.light`) or a step lighter (`PRESSED`). So colour
   always means something: red is the front copper, never a mood.
3. **Things are drawn as what they are.** Layers are a cut through the board. A board is a board: its own
   body below the copper, pads of bare gold, other layers further back. No picture is there to decorate.

## Colour

| Name | For |
| --- | --- |
| `GROUND` | behind the design, seams |
| `PANEL`, `HOVER`, `PRESSED` | panels, and rows or buttons under the pointer or held |
| `HEAD` | the bar, and heads of panels and of their parts (`Ui::head`, `Ui::closable`) |
| `FIELD` | where one types |
| `PANEL_EDGE` | lines inside panels, edge of windows. Only for order |
| `CONTROL` | edge of what can be pressed or filled in |
| `TEXT`, `QUIET`, `FAINT` | what one reads, what goes with it, keys and hints |
| `INK` | letters on light fields. For other colours, `Color::ink` picks |
| `WARNING`, `ERROR` | something is open, something is wrong. Always with words |
| `CORE`, `HATCH`, `MASK` | the inside of a board, seen from its side |
| `BOARD`, `PAGE`, `LESSON` | behind a board, a page, the drawing of a lesson |
| `ui.light` | the active tool, choice or step; caret and picked text; progress. Always `TEXT` |

A full line or 100 % means finished, nothing else. Where nobody knows how much is left, use `Ui::moving_line` and say
what is done now and since when.

These are names, not colours: what each looks like is decided when it is drawn. So:

- Write `theme::TEXT`, never a number. A colour of its own is `Color::of([r, g, b, a])`, only for what has
  that colour in every theme (heat, a lamp).
- Colours of layers and inks come from `theme::surface`, never from `look::color`.
- What lies on the design goes by the design's ground, which can be light in a dark window (KiCad's
  colours): say `theme::over(Some(Over::Board))` or `Over::Page` before, and `over(None)` after it.
- A colour that somebody may have picked is made readable with `.on(back)`.
- To make something stand out, mix it with `TEXT`, never with white.
- Look at a new screen in Dark, Light and High contrast: `ECAD_PREFS="colors light"` for `shot`.

- The main button is light with dark letters. There is one at most in a window or prompt.
- Text has a contrast of 4.5 or more, signs and edges of controls 3 or more, in every theme. Tests in
  `theme.rs` check this; add new colours there.
- Never by colour alone: an active row is also bold, a hidden layer has a crossed-out eye.

What somebody else than the person has just changed, such as an AI, shines in the colour of words for five seconds and then
fades. It never takes the colour of the selection, and the view does not go there by itself.

## The logo
An F whose middle arm is a cut stone (`docs/logo`, the icon in `crates/app/linux`). In the window `Ui::mark` draws it,
beside the name on the start screen and in About, and at the left end of the bar, where it leads to the start screen. Its orange, `theme::STONE`, is the one colour
that means nothing but Falkonda, so nothing else has it. The stem has the colour of the text beside it. Keep room
of one stem around it, don't turn, outline or bend it, and in one colour the stone has that colour too.

## Plots
A plot is the screen of an oscilloscope (`plot.rs`): `GROUND` with thin lines of `PANEL_EDGE`, and
one trace in `TEXT`. The values that count stand beside it, the unit only at the last number below.
What a part is made for is a line of `CONTROL`, or of `ERROR` if the trace goes over it, with words.
Two things of different size are two plots, never two scales in one. The pointer reads values.
A second case of the same thing, such as "with these parts", is a trace in the green of wires, and what was
measured is a row of dots in `TEXT`. A band that counts is lit from top to bottom. A Smith chart (`smith.rs`) is
round, has the same colours, and shares its pointer with the plot beside it.

Several signals of a circuit share one plot if they have the same unit (`chart.rs`). Then each has a colour of `TRACES`, which
are for nothing else, and its name beside it. With one signal alone it is `TEXT`. Other cases of the same signal are
fainter lines of its colour, and tolerances a band.

## A running board
The board is dimmed, and what it does is lit. Lights glow in the colour of the part, which is the only
new colour. What can be pressed, switched, turned or pulled out has a round or oval sign of its own
in the middle of the part: light if it is on or pressed, dark if not. The key that works a button is written on it. Probes are a ring with the name
and voltage of the net. Pad names are left out, as the pointer tells the net.
A chip whose work is simpler than that of the real one has a `~` at its corner, one that isn't simulated a `?` in `WARNING`,
and the list says why. Never leave such a sign out: what isn't real must not look real.
A display shows its picture on its part, as it is mounted, and larger in the list. What sensors feel are sliders.
A motor has a shaft beside its part or plug, a disc of `PANEL` with a hand in `TEXT` that turns as the motor does and blurs as it would, with its speed or angle.
What sounds has up to three waves in `TEXT` beside it, more the louder it is. The volume stands first in the list "Sound".
What a processor writes stands in a `FIELD`, in the plain letters, with a line below to type to it.
Chips with Wi-Fi are listed with their network and address, and below them the button that opens their web page. The name and
password of the router are empty fields that say what holds without them.

## Signs at parts
A part that a person gave a place has a pin on its upper edge: a small disc of `PANEL` with the pin in `TEXT`.
Only parts on the side one looks at, and none that are too small to see.

## The jobs
In the bar stand the main jobs in the order one does them, in plain words: Schematic, Place, Route,
Check, Simulate, Make, and More for the rest (`jobs.rs`). They are the steps of the way, too: a tick is what is done,
a line below is where one is, and a short note says what is open. Windows below 1160 have them in a row of their
own. Schematic on a board, and Place or Route on a page, go to the other half first. Else a click opens a list of all that belongs to the job, each with a name, one line that says
what it does, and its key. What can't be done yet stays in the list and says what is missing.

- **Nothing is only behind a key.** A new command goes into one of these lists, or has a button with its name;
  the test `nothing_is_only_behind_a_key` fails otherwise.
- **One thing does one thing.** "Place" moves parts and lays no tracks, "Route" lays tracks and moves no part.
  What does both says so in its name: "Place and route".
- The next step is the main button in the bar, left of the tools and of the sign that a new version is ready. The tools keep their place at the right end when
  it comes, goes or changes its words: **nothing moves away from under the pointer.** It goes away while the line above the foot, or a
  panel that is open, has the same button.

## Letters

IBM Plex Sans, which stays clear at small sizes. JetBrains Mono for scripts only.
`LARGE` 22 for the title of the start screen or a lesson, `TITLE` 16 for the name of a selected
thing or a window, `BODY` 12.5, `SMALL` 11.5. Nothing is smaller. Semibold for titles and what is
active, medium for tabs, regular for the rest. Digits are equally wide. Sentence case, left
aligned; only short words on buttons and in tabs are centred.

## Room and shape

From left to right: the tools (icons only, 44), what the design is made of (232: copper layers and layers, or usual
parts, sheets and parts), the design, and what is selected or what there is to know (280). Below the board are its
copper layers as tabs. Below 1080 the second panel goes on top of the last one, and so it does beside a list such as
the mistakes below 1360. A design that was seen as a whole stays so when a panel opens, until a person moves the view. Everything always is in the same place: nothing goes away because something is selected.
Rows are 24 high, heads 28, buttons and fields 26, tools 33, the bar 40, the foot 26. Text starts 12
from the edge of a panel. In docked panels rows are lit over the full width without round corners.
Windows have corners of 6, buttons and fields 3. Only windows over the design have a shadow.
Lists are dense, and scroll. No cards in cards, no boxes around what a line or a gap can order.

## Controls

| Control | Call | Use |
| --- | --- | --- |
| Main button | `main_button` | what one most likely wants |
| Side button | `side_button` | the other choices |
| Plain button | `button` | tabs, choices in a row |
| Icon | `icon_button` | known actions, always with a tip that has the name and the key |
| Tick | `check` | on or off |
| Slider | `slider` | a value between two ends, also with the arrow keys |
| Several of which one holds | `one_of`, numbers of layers in `layers.rs` | few choices that all fit |
| Docked panel | `App::dock` | at the edges, from `App::rooms` |
| Window | `Ui::panel` | asks for something, or belongs to a place on the design |

Everything can be done with the keyboard. Icons are lines of 1.6 on a grid of 24, and stand beside
a word where there is room.

## Motion

Only as an answer to what one does, and short: a tab slides, a list scrolls. Nothing moves by
itself but what flows in the drawings of lessons, and the pictures at the tools and lists.

## Pictures at the tools and in the lists
While the pointer or the keyboard rests on a tool, a picture under the tools shows how it is used
(`film.rs`): `GROUND` with the colours of the design, a pointer that clicks where one clicks, and keys as
caps when they are pressed. It lasts 3 to 5 seconds, plays three times and ends with what was made. Below it
stand one or two short sentences. It lies beside the tool. It never lies on the design otherwise, and never keeps a click from it. A new tool gets a
picture, and it shows what really happens: try the tool first.

An open list of a job has such a picture beside it, for the line under the pointer or the keys. The line has
the name already, so only the words of the picture stand below it. A new line of a list gets a picture, too
(`film/jobs.rs`, a test looks after it). A bare board is `laminate()`, paper is always white. Look at each
picture in Dark, Light and High contrast.

## Words

- Say what it does with a verb: "Make the files", not "Submit" or "OK".
- The same word everywhere for the same thing, from the button to the message after it.
- A mistake says what happened, why, and what to do. No apology, no "please", no exclamation mark.
- An empty place says how to fill it.
- One or two short sentences. Leave out what one sees anyway, and titles over things that speak for
  themselves.

## Start screen
One column with what one can begin, the rest are drawings: boards one worked on, drawn from their
files (`mini.rs`), and courses in the same form, with the finished board one gets (`courses/*.kicad_pcb`, made by the
tests that play them). Words only name them: name, folder, and
how long ago it was changed. The cross that takes a board off the list is seen only on the tile one points at.

## Schematic pages
Green is what carries current: wires, junctions, and the names of nets. Symbols, pins and frames
are plain, values are sand, extra fields recede. Coral marks what is global or left open on
purpose.

## Keys
Whatever `Ui::sense` is asked about can be reached with Tab and the arrows, and pressed with Enter
or Space. The one that has the keys gets a light ring. On a board or page the keys belong to the
tools, so F6 goes to the panels and Escape comes back.

Nothing needs a mouse. The arrow keys move what is selected, or else a cross that stands in for the
pointer (`hand.rs`): one step of the grid, ten with Shift, and with Ctrl to the next pin or pad.
Enter clicks there. A new tool that follows `App::pointer` gets this for free.

`?` says what is under the pointer, or what is selected, or what a button does, and pressed again it
opens the lesson. The words are in `explain.rs`: first what such a thing is, then what this one does
here. A new kind of thing needs a sentence there, and a new command its lesson in `asked.rs`.

Reasons have a sign before them: a tick for good, `!` in `WARNING` for what could be better, `?` for
what the board does not tell, none for a plain fact. What a repair would draw is on the board in
`ui.light` before one clicks.
