# Scripting with PartScript
Code: crate `ecad-script` (`crates/script`). Commands: `ecad script FILE SCRIPT [-o FILE] [--try]`, `ecad script --guide [--sheets]`, `ecad serve [FILE]` (MCP server for a language model; without a file for the design in the open window). Guides: `crates/script/GUIDE.md` (boards), `SHEET_GUIDE.md` (schematics); their examples run as tests.

## State
- 2026-12-25: all on main in falkonda: boards (PR 24), server (PR 25), `Design::edit_all` (PR 27), schematics (PR 37), server for schematics (PR 42), script panel in the window, F9 (PR 53, `crates/app/src/scripts.rs`), `R?` numbered by the project's rules (PR 58).
- The panel runs a script on a copy in a thread and takes the result over only if the design is still the same (`take_board`, `take_design`). Its examples run as tests. Texts, used `.kern` files and unsaved scripts are kept in `~/.local/state/ecad/scripts.json` (`crates/app/src/book.rs`). File dialogs and closing were not tried in a real window.
- Paused until the first usable version is there.
- Merging: take main with `git merge`, never `git reset --soft` onto a newer main; PR 53 took PR 51 out that way (put back in PR 56). Look at `git diff origin/main --stat` before each pull request.
- Idea, not started: a word `tidy` once `ecad-neat` is on main.
- PartScript PR 1 (https://github.com/falkonda/PartScript/pull/1) lets a host add words. It is merged. `kern-script` is still pinned to its commit 313e160; nothing here needs a newer one yet. When you move the pin: the language now has a word `text` of its own, so our `text` needs `!text` in the table of words.
- Not done: buses, new sheets, drawings other than texts on schematics.

- 2026-12-26: a skill for language models, `.agents/skills/ecad/SKILL.md`: a board from an empty project to factory files with commands alone, placing and routing apart. `crates/cli/tests/skill.rs` runs its example and looks for each of its commands in `ecad help`, so a renamed command fails there: change the skill too. New for it: `ecad new`, layers and ground from `ecad arrange` on a new board, and `.name` of a pin gives its name (before: `U1.3`). Tried by its own author on two boards (555 with an LED; USB-C, 3.3 V supply, sensor and button): KiCad 11 finds no errors and nothing open.
- The same day a model that knew only the skill made a round night light for a coin cell: KiCad 11 finds no errors and nothing open, two warnings for a switch that sticks out. It stumbled at 13 places; the skill now answers those. Left for the program: light and heat dependent resistors are not simulated (`Left out`), one via between the grounds of front and back raises no tip, `fix SW1 bottom edge` (slide switch PCM12) ended about 5 mm inside a round board, cause not looked for.
- A second model with the mended skill made a kitchen timer (ATmega328P, USB-C, 60 x 35 mm, 34 parts): KiCad 11 finds no errors and nothing open. Mended after it: new projects are KiCad 9 files (a page of KiCad 8 has no private fields, so symbols seemed changed), a part alone in a line lists up to 100 pins, `live` knows pins by names such as `PC0` also where KiCad wrote `PC0_23`, and connectors no longer stay where they lay when `shape` drew the board around parts that nobody had placed. Left for the program: `ecad names` misses names on the pads of others, scripts cannot move the box of a sheet.
- 2026-12-28: the skill is for every AI, not for one. The one file lies in `.agents/skills/ecad`, where Codex, Gemini CLI and Cursor look; `.claude/skills/ecad` is a link to it, because Claude Code looks only there. `AGENTS.md` leads those that open the repository to it. The same file is in the program: `ecad skill` prints it, and `ecad skill --install` (`crates/cli/src/skill.rs`) writes a head with name and description into the two folders of the person, which tells the AI to ask `ecad skill` for the rest. So it cannot be older than the program. The combined Falkonda adds its own skill through `skill::skill`. The link does not work in a clone on Windows without the right to make links; the file in `.agents` always does.
- The warning about the mains in the skill goes once those gaps are kept, see [isolation](isolation.md).

- 2026-12-26: texts can be taken apart (`.split`, `.join`, `.replace`, `.slice`, ...) and `book()` keeps values under names, also from inside of functions, which get copies of lists. Both are words of the host (`words.rs`), the same on boards and schematics; PartScript is unchanged. Pins show their plain name also where letters stand higher or lower (`V_{DD}` was `V_{DD`), and `.low` says that there is a line above. Still not there: texts over several lines.

## An AI in the open window
- 2026-12-28. Panel "Work with an AI" (star in the bar, More): `crates/app/src/aide.rs`, `aide/panel.rs`. Guide: `docs/guide/work-with-an-ai.md`.
- Way: the AI program starts `ecad serve` (`ecad_link::bridge`), which finds open doors in `~/.local/state/ecad/doors` and connects to 127.0.0.1. Each open design has a door (`ecad_link::door`), only while `Prefs::lets_ai_in`. The file of a door holds a key and only its owner can read it. The window asks about each program, by the name it gives itself, once for each design. That name proves nothing: whoever can read that file runs as the same person anyway.
- An AI that can run commands needs no door (the person: "we don't have to connect, it's doing a headless scripting"). The window looks at its own files four times a second (`crates/app/src/elsewhere.rs`) and takes over what others wrote as one step that can be taken back, in the same list. Any program can be the writer, KiCad too. The command leaves the words for the step in `said.json` (`ecad_link::said`), fresh for a minute; only with those the panel opens by itself. Unsaved work of the person: `Question::WrittenElsewhere`.
- `ecad show FILE`: each window has a door of its own (`crates/app/src/house.rs`, `ecad_link::window`) that only opens files, only while nothing is open in it, and asks nobody. Else a new window starts. On Linux AI programs start us without `DISPLAY`, so it is taken from whoever started them. The tools `new` and `open` of `ecad serve` use the same and set `Aide::invited`: the AI may knock at that one design, and the person still has to press *Allow*.
- The combined app runs its own window: it needs `window::door` with its own endings, and must not call `Desk::open_house`.
- The view: who sees all of the design goes on to see all of it (`keep_whole`), else it stays.
- `ecad serve FILE` goes to the window if the file is open there to an AI, else it works on the file as before.
- What a script does is worked out on a copy in a thread and taken over as one step, if the design is still the same; else it runs again on the new one. It waits (45 s, `PATIENCE`) while a person moves, draws, types or is asked something (`ai_has_to_wait`): something new that a person does with the mouse has to be named there.
- Each change has a mark (`change::Mark`), so a step is known to be done, taken back or gone, however that came about. The AI is told of it with its next call (`news_for`).
- What changed is found by comparing the files before and after (`touched`), and shines as `Part::Fresh`.
- Pictures: example `shot` with `ECAD_COMMAND=target/debug/ecad` and its steps `ai` and `heard`, which go through the real command.
- Tried on Linux: *Connect* with the real Claude Code 2 and the list of Claude Desktop. Not tried: Windows and macOS with a real AI program; whether Codex, Gemini CLI and Cursor take the setup as we write it.

## Design
- PartScript stays free of board things. A host adds words with `Words::new`, implements `World`, and runs `Runner::run_in`.
- The whole script runs in one `Board::edit` or `Design::edit_all`, so it is one undo step, named after the first-line comment. A mistake changes nothing.
- Boards: mm, y up, degrees counterclockwise, from the drill origin, else the lower left corner of the page. `join=` of `zone(..)` and `join(..)` of zones and pads say how areas join pads: whole, bridges, holes (bridges at holes only), none. Zones are not filled again after a script; the answer says so.
- Schematics: steps of 1.27 mm, y up, from the lower left corner. Wires find their own way (`schematic/way.rs`). Parts that move or turn keep their connections (`schematic/follow.rs`), or the script is refused.
- From code: `ecad_script::run(board, script, selected)`, `run_on_sheets(design, script, sheet, selected)`.

## How it is checked
- Boards: 19 KiCad demos with a read-only script; 3 changed boards loaded in KiCad 11, whose DRC counts the same missing connections. KiCad counts loose copper without a pad as missing; `missing()` does too.
- Schematics: 940 single moves, turns and mirrors on parts of KiCad's 36 demos (893 made, 47 refused); netlists from KiCad 11 are the same before and after. `unconnected()` finds KiCad's ERC pins, and also pins with a label that nothing else has.
- Files write some net names with `{slash}`; scripts show and accept the plain name.

## Next, when scripting continues
- For the live view below: tools for the check, the autorouter and placement, so that an AI needs no command beside the window. The same for 3D parts in the CAD app.
