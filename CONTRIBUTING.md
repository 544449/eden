# Contributing to Eden

Pull requests are welcome: fixes, translations, more systems and graphics cards, and features that match the original client or GWToolbox++.

## Before you start

- Open an issue first for anything bigger than a small fix.
- Keep one topic per pull request.
- No botting or cheating, no game files or anything taken out of them, and no names of other players in code, tests or pictures.

[`README.md`](README.md) says how to build Eden.

## Tests

**All of these must pass before a pull request is merged.** Run them in Eden's folder before you send it.

On Windows (PowerShell):

    cargo fmt --all --check
    cargo clippy --workspace --all-targets --all-features -- -D warnings
    $env:VK_ICD_FILENAMES = "none"
    cargo test --workspace
    Remove-Item Env:VK_ICD_FILENAMES

On Linux:

    cargo fmt --all --check
    cargo clippy --workspace --all-targets --all-features -- -D warnings
    VK_ICD_FILENAMES=none cargo test --workspace

They need no game files and no graphics card. `VK_ICD_FILENAMES=none` hides the graphics driver, and the tests that draw skip
themselves: some drivers crash when several tests draw at once.

### Tests with the game's files and the graphics card

Many tests read the original game's files or draw a picture. **Run them for every crate you changed.** You need your own
Guild Wars installation and a graphics card with a Vulkan driver. Here for the crate `eden-ui`, in PowerShell:

    $env:EDEN_GAME_DAT = "C:\Games\Guild Wars\Gw.dat"
    cargo test -p eden-ui -- --include-ignored --skip bench --skip measured

and on Linux:

    EDEN_GAME_DAT="$HOME/Games/Guild Wars/Gw.dat" cargo test -p eden-ui -- --include-ignored --skip bench --skip measured

- `eden-cli`, `eden-feeds`, `eden-figures`, `eden-mapdraw`, `eden-render` and `eden-world` draw: add `--test-threads 1` for them,
  so that one test draws at a time.
- `Gw.exe` has to be in the same folder as `Gw.dat`. The tests only read both.
- A few ignored tests are tools started by hand, or need a file that is not in this repository. The reason stands in the
  test's `#[ignore = "..."]` line. When one of them fails for that reason, leave it and name it in the pull request.

### New tests

A fix or a feature comes with a test that fails without it. Mark a test that needs the game's files with
`#[ignore = "..."]` and say what it needs.

## The pull request

Write in it:

- what changes, and for a bug how to see it;
- that the tests above passed, on which system and graphics card, and for which crates you ran the ones with the game's files;
- a picture before and after when something looks different.

A pull request is read and tested before it is merged, so an answer can take a while.

## Code

- In comments, `OURS` marks something Eden does in its own way and not like the original client or GWToolbox++, and "Assumed"
  something nobody has checked yet.
- Comments say what the code does or why, not how it came about.

## Licence

Your contribution comes under Eden's licence, `AGPL-3.0-or-later`. Name the source and licence of anything you took from another project.
