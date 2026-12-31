# GitHub: checks, releases, settings

- `checks.yml` runs clippy and all tests on Linux for each pull request; texts and pictures alone skip both. It also builds with the oldest Rust that `Cargo.toml` names, and `cargo deny check` looks at the libraries: known
  holes, licences, sources (`deny.toml`). Of clippy, only the
  mistakes clippy is sure of fail (its "correctness" group), its many warnings don't. There is no check of the format:
  much of the code is laid out by hand.
- The job "Checks passed" stands for all the others. `main` is protected with that name only, so that jobs can be renamed.
- `release.yml`: a tag `v1.2.3`, the same as the version in `Cargo.toml`, builds the downloads for Linux and Windows ([windows](windows.md)) and makes a **draft**.
  Read it, then publish it by hand (once [signatures](renewing.md) are switched on: sign it first). Tags of versions can't be moved or deleted.
- What is published reaches every installed Falkonda within hours of use ([renewing](renewing.md)). The names of the files must stay, and
  the notes of the release are what people read in the window: write them for beginners. They are `docs/release-notes.md`,
  whose first line has to name the version of the tag.
- Only GitHub's own actions (`actions/...`) are used, the organization allows no others; other programs are fetched by version, with their checksum
  where there is one.
- `dependabot.yml` asks for newer libraries once a month, small steps only, and for security holes at once. Green checks
  are not enough to merge one: look in the notes why a version is pinned (`clipper2-rust` must stay at 2.0.0).
- Reports, ideas and questions about all of Falkonda go into the issues of `falkonda/falkonda`, whose forms ask what it is about. "New issue" in the
  other repositories only leads there (`.github/ISSUE_TEMPLATE/config.yml`). One that lands elsewhere is moved there: GitHub keeps its comments and forwards the old address.
- Pages that all repositories share (security, help, conduct, the page of the organization) are in the repository
  `.github` of the organization.
- The repository moved from `roskuttan/falkonda` to `falkonda/falkonda-ecad` on 2026-12-27. The old address forwards only
  as long as nobody makes a new repository under it. The same goes for `roskuttan/PartScript`, which is
  `falkonda/PartScript` since the same day.
