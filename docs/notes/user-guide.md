# README, website, user guide, downloads

- State 2026-12-27. The README shows first and tells second: banner, moving picture, one picture for each job, a chart.
  The long list of what works is `docs/what-works.md`.
- The website is a start page and the user guide. `cargo run -p xtask -- site` makes it in `target/site/html`, with
  Zola 0.23.0 (pages) and Pagefind 1.6.0 (search) in the PATH; `--base http://localhost:PORT` to look at it with a
  local server. The look is ours, by hand, in `site/`: no theme, no framework, nothing loaded from other servers.
- The guide's text stays in `docs/README.md` and `docs/guide/`, readable on GitHub. `crates/xtask/src/site.rs` copies
  it and points its links at the website; the menu is `docs/SUMMARY.md`. A page needs a line there.
- The workflow `guide.yml` builds it on each pull request that touches it, and publishes it once GitHub Pages is
  switched on for the repository (Settings, Pages, Source: GitHub Actions).
- The start page shows one board in four states, wiped over each other while scrolling (`site/static/board/`, all of
  the same size and cut). On phones, without scripts and with reduced motion each step has its own picture.
- The address of the website and of the repository stand in `site/config.toml` only. The website of an old address is
  not forwarded by GitHub, so it goes online only after a planned move.
- The numbers on the start page are those of the README: change both.
- `ecad_app::manual::PAGES` hands the guides to the combined Falkonda, which shows them in its window (`F1`). They come
  with that program's version of this repository. A new guide has to be named there, a test sees to it.
- When a key, a name in the job lists (`jobs.rs`) or a command changes, change the guide in the same pull request.
- Tests of `manual.rs` look for every button (`**bold**`), every menu name (`*Place → …*`) and every key of the guides in
  the window. A renamed one needs its guide changed in the same pull request. Bold text that is no button ends in a mark.

## Pictures

- Example `shot` of `ecad-app` at 2880 x 1800 and scale 2, cropped to what matters: whole windows are not readable in
  half a column. 1400 x 875, round corners, WebP. Or key `h`, which hides the side panels, and scale 2.7: then a whole window is readable.
- The banner exists for light and dark pages: the board placed, routed, from above in 3D (`shot3d` with `flat`) and in the
  colours of its warmth, each cut at the same place. The page of the organization has the same without the logo, since
  GitHub shows the logo beside it.
- The film at the top is one run of "Place and route in one go", a picture every 2 s (`sleep 2 save`), then the board, 3D and
  the running board (`live`), joined by `ffmpeg` as a GIF: 1200 x 750, one palette, no dithering, about 1 MB. Moving WebP leaves
  ghosts of earlier pictures. The time in its caption is what `whole` prints. The layouts need about 2.5 minutes until
  the last one is there.
- `board-running.webp` is still used by the start page of the website, which has its own pictures and numbers.
- A changed picture gets a new name. GitHub shows the old one from its cache otherwise.
- No boards of private people, and nothing that a reader could take for a measured or certified product.

## Downloads

`cargo run -p xtask -- linux-download` makes the file; for a GitHub release, always under the same
name (`ecad-linux.tar.xz`), as the README and the guide link to the newest one.
v0.1.0 (Linux) and v0.1.1 (Linux and Windows, `Falkonda-Setup.exe`) are online. Try a new one before you publish it:
install it into an empty home folder and open a board in a real window (`xvfb-run`, needs `libxkbcommon-x11-0`).

Each release has the command alone too, for computers without a screen: `ecad-headless-linux.tar.xz` and
`ecad-headless-windows.zip`. `ecad-cli` holds no code for windows, graphics cards or sound, its test `headless` sees to
that. It draws pictures on the processor (`ecad_render::image`); a test compares them with those of the card. The window
and the command are built one after the other, as Cargo gives both the features of either if they are built together.

## Notices of others

`NOTICES.txt` names everybody whose work is in the program. The downloads carry it, the window shows it (About,
"Notices of others", `notices.rs`), and `ecad notices` prints it.

- After a change of packages, or of data or fonts of others: `cargo run -p xtask -- notices`. A test of `xtask` fails
  while it is out of date, when a package has no licence text, or when nobody said whose a file is
  (`crates/xtask/src/notices.rs`).
- Files made from KiCad's source say so in their first line. The same test fails if one that says "Port of" a thing
  of KiCad lacks it. `crates/xtask/notices/kicad.txt` holds the copyright lines of the parts of KiCad that were ported,
  taken from its source of 2026-12-26. Whoever ports from another part adds its lines.
- Curves, triangles and the search in areas came to KiCad from others, see `kicad-shapes.txt`.
- Texts missing in eight packages were taken from the current state of their repositories, not from the exact version.
- The website's fonts have their licences beside them, in `site/static/fonts`.
