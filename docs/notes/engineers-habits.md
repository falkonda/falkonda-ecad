# What engineers do in placement that ours can't yet
Counted on 2026-12-28 on 34 finished boards (KiCad's demos and open hardware of professionals), ranked by how
often it matters there. No phones, watches or boards full of BGAs are among them. Take a line out once it works.

| # | Habit | On how many boards | Ours |
| --- | --- | --- | --- |
| 1 | Parts closer together: courtyards of the fuller side cover over 60 % of the board (StickHub 98 %, Feather 84 %, CM5 72 %; 15 of 39 boards, counted in another run) | 15 of 39 | New boards end at 50 to 65 %. StickHub's engineers let 116 courtyards overlap; ours stay legal. The router gives up or takes too long before that |
| 2 | Parts right behind other parts, whole circuits and chips on the back too | 23 of 34 have a part behind another one | Only small parts, in a layout of its own beside the others, and capacitors under chips with a field of pins |
| 3 | Capacitors on the back behind any chip, not only under a field of pins | 12 of 34 | Only if both sides are asked for |
| 4 | Vias in pads of small parts, which the factory fills | 8 of 34, but 36 parts on the Feather and 121 on the Thor board | The router can do it, the placement does not count on it and keeps room for a via beside the pad |
| 5 | Parts at an angle, such as a square chip at 45° | 6 of 34, 39 parts on StickHub | Only as a wish (`turned 45`) |
| 6 | Blind, buried and laser vias | 0 of 34. The Feather's file says "blind" for 183 vias, but they go from top to bottom. A 35th board, found for this, has them: the i.MX6 Rex, a Linux module with 12 layers, 1124 of 1886 vias (laser 1-2 and 2-3 from both sides, buried 3-10). 300 of its 457 parts are on the back, 166 of them right behind others | The router takes them where nothing else has room; the placement does not count on it. The Rex is the board to measure with (public on GitLab, jasuramme/imx6-openrex-kicad-port, CC BY 4.0) |

Not counted yet: holes for M.2 cards, parts that share a heat sink, test points where a needle bed reaches them.

StickHub (2 layers) and CM5 have no blind or buried vias, so these are not why their engineers' boards are
smaller than ours.

How it was counted: "behind" and "over" by the box around the middles of a part's pads; a via counts as in a pad if
its middle is within 0.15 mm of the middle of a pad of the same net on a part with up to 4 pads; without test
points, holes, logos and boards with fewer than 10 parts or 30 tracks.
