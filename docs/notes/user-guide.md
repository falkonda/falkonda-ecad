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
- When a key, a name in the job lists (`jobs.rs`) or a command changes, change the guide in the same pull request.

## Pictures

- Example `shot` of `ecad-app` at 2880 x 1800 and scale 2, cropped to what matters: whole windows are not readable in
  half a column. 1400 x 875, round corners, WebP.
- A changed picture gets a new name. GitHub shows the old one from its cache otherwise.
- No boards of private people, and nothing that a reader could take for a measured or certified product.

## Downloads

`cargo run -p xtask -- linux-download` makes the file; for a GitHub release, always under the same
name (`ecad-linux.tar.xz`), as the README and the guide link to the newest one.
The first one, v0.1.0, is online since 2026-12-27. Try it before: install it into an empty home folder and
open a board in a real window (`xvfb-run`, needs `libxkbcommon-x11-0`).
