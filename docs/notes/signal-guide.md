# Signal guide

Goal: warnings and fixes while drawing, no setup, full ambition.

## State
- 2026-12-25: on main: `ecad-signal` (PR 40: field solver, crosstalk, IPC-2152 currents), `ecad-intent` (PR 49: what each net carries; PR 92: amps of regulators, `Net::feeds`), `ecad-advice` (PR 63, 77, 82, 86, 92, 96, 102). Tips show in the window at the Placement and Tracks steps.
- `Advisor::new(&board, &rules)`, `.tracks(&board)`, `.places(&board)` (parts), `.drawn(&tracks, &vias)` while drawing, `.sizes(net, layer)`, `.again(..)` after a change. Commands: `ecad advice|intent|widths BOARD`.
- `source` in `ecad-intent` follows a supply back from the regulator that takes it to the plug or battery: through diodes (only towards their cathode), transistors (source and drain of the same half), fuses, beads, coils, switches. The other pole of a battery goes on to ground through the transistors that protect it. Bridges of solder and shunts pass all on. Behind a larger resistor flows what it lets through. A diode into a supply that a regulator makes is a clamp and tells nothing.
- Pairs are known by their names (`_P` and `_N`, `_P` and `_M`, `D+` and `D-` ...), and by rules that name two nets only with each other (`Rules::named_pairs`), whatever these are called.
  Boards from Allegro and Altium come with such lists. On the UNO Q this gives 52 pairs, names alone 7. What the rules say goes before what the names look like.
- Tips: plane-gap, no-ground, return-via, impedance, pair-skew, layer-stack, noise, thin-supply, thin-bridges (tracks); far-capacitor, no-capacitor, far-crystal, turned-chip (parts).
- `thin-bridges` (2026-12-28): areas join pads by a few thin bridges, and nobody looked at those. `Intent::strong_pads` names the pads that need more: tabs of parts that get hot, the drain and source of a transistor with a tab, resistors of up to 20 mOhm, large pads of plugs on those nets, and pads with 5 A or more by the known currents. Without a known current it is the kind of the pad that counts, so the tip then names no number. A bridge is so short that its heat leaves at both ends: it is taken for 4 times what a long track of its width carries (own estimate, not a standard). Heat is what matters most: a bridge of 0.5 x 0.5 mm holds back about 70 K/W.
- `join_strong_pads` joins them before the tracks are laid, in `ecad make`, `ecad route` and the window: whole pads, and wide bridges at holes, which people solder by hand. What somebody decided on a pad or its part stays. `--example bridges` lists them on boards: 8 of the 45 test boards have some.
- One-click fixes: layer stack of a maker, ground via, width and gap, capacitor, crystal with its capacitors, supply width, ground area.
- `why.rs`: `Advisor::reasons` says why a track or via is as it is (what it joins, why this way, this wide, this layer), `judge` looks at a whole board. Each reason is a `Verdict`: fact, good, flaw, or unknown. What the board does not tell is said, never guessed. Currents come from `ecad_bench::Bench::at_pads`. Commands: `ecad why BOARD [PLACE...]`.
- `part.rs` does the same for the place of a part (`Advisor::parts(..).why(i)`): what it steadies, filters, protects or clocks and from how far, its opening or antenna at the edge, warmth from others (`ecad_arrange::heat`), and whether it is the wrong way round. A distance is a flaw only where there is a measure: the inductance of a capacitor's loop, or 10 mm for helpers of a pin (5 for weak signals, 15 for crystals), which is what 10 finished boards keep to. A capacitor is judged by the pin it is nearest to, as `Bond` may name another one. `ecad why BOARD R5`.
- On 15 finished boards of KiCad's demos it finds 0 to 9 flaws among the parts, most on old ones. `fixes` also moves parts away one at a time: it told of 54, brought 53 back, and no board had more errors than before, apart from names.
- Repairs of `why.rs`: take loose copper away with all that leads only there, lay the short way, move a run to the other layer without its vias. Not offered for locked copper, pairs, lines with an impedance, or where an area of another net would be cut. Check them with `cargo run --release -p ecad-app --example fixes -- BOARD...`: no kind of error may get more. This found seven faults that the tests did not.
- Lessons: return-path, ground-plane, impedance, pairs, decoupling, current, crystal, noise.
- Ideas left: feedback parts far from their regulator (`BondKind::Sensitive`; newer boards at most 4 mm), noise between neighbouring layers, antenna lines.

## Principles
- A flaw is only told if it throws back 10 % of a signal (5 % for clocks). Quiet matters more than complete: false alarms make people switch it off.
- Capacitor: more than 9 nH to the chip is too far (5 nH for switching regulators), about 12 mm on two layers.
- Supply tracks: the copper of a net is solved as a web of resistors; told from 20 °C warmer on, fixed to 10 °C. Load switches are left out: their rating says nothing about the load.
- Crystal: from 15 mm on (rule of thumb). Noise: from 50 mV on, only on crystal and feedback nets, only on the same layer.
- Commands of memories that branch off (`memory-branch`): from half of an edge on, see [fast-signals](fast-signals.md).
- Turned chip (`turned.rs`): half round, or by a quarter if it is square, its lines would be shorter by 12 mm and by 0.4 of what is possible (width of the chip for each line). Example `turned`: on 13 finished boards taken bare it tells of 2 chips of 3,900 parts; with every other chip turned round, of 47 of 132. The rest have lines on all sides and lose little.
- No ground: rule of thumb, 1 nH more per mm. The button only shows if a layer would reach 80 % of the bare places; the window fills the new area by itself.
- `Basis` of a tip says calculated, standard or rule of thumb. Never promise that a board passes an EMC test.
- Titles name the net or part, up to about 60 letters; `says` up to about 200.
- In the window `guide.rs` works the tips out in the background; looks are in `guide_view.rs`, live drawing in `routing.rs`.

## How it is checked
- 14 finished boards of KiCad's demos (jetson, vme-wren, video, tinytapeout, RoyalBlue54L, CM5_MINIMA_3, coldfire, One-Air-Max, multichannel_mixer, StickHub, complex_hierarchy, pic_programmer, interf_u, ecc83-pp): 18 tips on 8 boards, most on old ones. Look at each new tip there before merging a new kind.
- A good test for a fix: take the thing away from finished boards, click, and look again.
- `crates/advice/tests/`: a good board, then one mistake at a time.
- Pictures: example `shot` of `ecad-app`; needs `apt-get install mesa-vulkan-drivers` and `VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json`.

## Good to know
- Pads are on layers: an inner track under a pad does not touch it.
- `ecad_roles` gives pad places relative to the footprint; `Advisor` keeps board places in `ends`.
- KiCad's demo StickHub has two USB pairs that really are 140 and 156 ohms.
- `ecad-roles` only calls a net ground when it has at least two pads, and a net with one pad counts as none; tiny test boards need that.
