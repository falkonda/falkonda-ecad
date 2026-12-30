# What works today

| | |
| --- | --- |
| **Schematics** | Several sheets, blocks to use again, variants, electrical check, the parts a chip needs around it drawn for you, tidying up, find and replace, a table to change many parts at once |
| **Parts** | KiCad's whole library built in; search by value or order number; parts made from a data sheet (PDF); downloads from part sites |
| **Placing** | All parts at once, with a reason for each; any board shape, also from a DXF of the case; several finished boards to choose from: smallest, cheapest, coolest; free pins of the processor chosen so that tracks get short, with a file for the program |
| **Routing** | Whole boards by themselves; by hand with push and shove, pairs, buses, length tuning, and all pads of a chip led out at once; parts lined up or spread evenly with their tracks; widths, gaps, vias and net classes with the limits of four factories |
| **Fast signals** | Layer stack chosen with its reason; widths for each impedance; eye diagrams; a network analyzer for antennas; an estimate of radio noise against FCC and CE limits (never a pass) |
| **Checks** | KiCad's design rules and more, repairs with a preview, gaps for mains voltage |
| **Simulation** | Whole boards without setup: supplies, heat, start-up, buttons, lamps, displays, sensors, motors and sound; programs for ATmega328P, STM32F103, RP2040 and ESP32-C6, with MicroPython on the last two and Wi-Fi on the ESP32-C6; SPICE |
| **First switch-on** | Where to measure on the real board, step by step, what it should be, and which part is probably broken if it is not |
| **3D** | Real bodies with colours, in any colour of solder mask |
| **Import** | Altium, Eagle, EasyEDA (Standard and Pro), Allegro, OrCAD, PADS boards, and KiCad back to version 4 |
| **Boards that bend** | Rigid boards with flexible parts, and boards of film with stiffeners: drawn on the board, checked for radius, holes and tracks, folded in 3D and as STEP with what is in the way, and in the factory files |
| **Several boards** | One product of several boards: which plug goes to which, over which cable, what is wrong between them, all of them in 3D with what is in the way, a new board that fits the plugs of another one, and all files in one go |
| **Factory** | Gerbers, drill files, part positions, parts list, electrical test, PDF, which factories can make the board, and several boards on one sheet |
| **Earlier versions** | What each save replaces is kept, and comes back with one click or `ecad earlier`. What has changed is told in words and shown in colours, also against git or another file, and the work of two people is put together |
| **Automation** | Scripts in [PartScript](https://github.com/falkonda/PartScript), and a server (MCP) and a [skill](https://github.com/falkonda/falkonda-ecad/blob/main/.agents/skills/ecad/SKILL.md) for language models |

