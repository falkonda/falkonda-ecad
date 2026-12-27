# README, user guide, downloads

- State 2026-12-26. The README shows first and tells second: banner, moving picture, one picture for each job, a chart.
  The long list of what works is `docs/what-works.md`.
- The user guide is `docs/README.md` and `docs/guide/`, as a website with search: `mdbook build docs` (mdBook 0.5.4)
  writes `target/guide`. The workflow `guide.yml` builds it on each pull request that touches `docs/`, and publishes
  it once GitHub Pages is switched on for the repository (Settings, Pages, Source: GitHub Actions).
- A page in the guide needs a line in `docs/SUMMARY.md`. Links that leave `docs/` are full addresses, or the website
  breaks them.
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
