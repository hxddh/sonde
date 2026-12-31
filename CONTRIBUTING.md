# Contributing

sonde is a Rust workspace (`crates/`) and an app written in TSX on [Native Shell](https://github.com/longbridge/nsh)
(`app/`, its bridge `crates/sonde-nsh`; the share viewer `viewer/`). How it is put together:
[architecture](docs/dev/architecture.md); why: [decisions](docs/dev/decisions.md).

## Build

Rust 1.97 or newer, and the `nsh` CLI at the commit `Cargo.toml` pins:

```sh
cargo install --locked --git https://github.com/longbridge/nsh --rev <nsh-core's rev in Cargo.toml> nsh-cli
cargo build -p sonde-cli                 # the CLI
(cd app && nsh run App.tsx)              # the app
```

On Linux the app needs GTK 4 and WebKitGTK 6 (`libgtk-4-dev libwebkitgtk-6.0-dev` and GStreamer's `-dev` packages).

## Test

One command: `scripts/check.sh quick` (fmt, clippy and tests of the crates you changed, the lint scripts), `app` (the
app's tests) or `full` (all of the below that runs on your machine); its last line says `ok` or `failed`.

What holds a merge and a release is CI's decisive jobs: see `decisive.needs` in `ci.yml`. A pull request runs them
all but the macOS and Windows unit tests, the timed tests and `ui-perf` (main's pushes, the nightly and by hand). What they run
([packaging](docs/dev/packaging.md#ci) has the rest):

```sh
# lint
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo shear                              # no unused dependencies
python3 scripts/fixtures.py --check      # run fixtures in the current format
(cd app && nsh check)
python3 scripts/lint-layout.py && python3 scripts/lint-kit.py && python3 scripts/check-locales.py && python3 scripts/lint-charts.py && python3 scripts/lint-palette.py
python3 scripts/check-readme-images.py   # every README picture there; @vN is Cargo.toml's major
(cd app && nsh build App.tsx 2>&1 | tee build.log; ! grep -E "^warn" build.log)   # no warnings
# unit
cargo test --workspace --locked
SONDE_FIXES_STRICT=1 cargo test -p sonde-analysis --test fix_code   # CI's fixes job: every fix compiled, none skipped (tools/fix-check; Java's against its SDK nightly)
python3 scripts/gen-probe-docs.py --check   # docs/probes.md is what the catalog makes
# engines (a job of each data engine and table format, recorded anew: CI's nightly `engines`; tools/engines/run.py)
SONDE_ENGINES=<their recordings> cargo test -p sonde-analysis --test real_engines   # without it, those kept of them
# ui (Linux on every change; macOS and Windows nightly and by hand)
bash scripts/ui-tests.sh                 # the app's tests, headless, with data folders of their own (tests/shell.ts: sh, or cmd.exe on Windows)
bash scripts/ui-tests.sh layout          # its layout tests alone: the tour's every stop, wide and least, en and zh, held to fit
bash scripts/ui-tests.sh screens run     # any of its parts, in order: desktop, screens, run, layout (or layout:min, layout:wide), viewer
                                         # (CI's ui (linux): `desktop layout:min`, `screens run`, `layout:wide viewer` side by side); `perf` alone is ui-perf's
# action (then the action itself, with this commit's sonde)
shellcheck action/*.sh install.sh scripts/release-wait*.sh scripts/nightly-word*.sh scripts/changelog-section*.sh scripts/check-stripped*.sh scripts/check.sh && actionlint
bash action/test.sh                      # the GitHub Action's scripts
bash scripts/release-wait.test.sh        # the release's wait, and the decisive set read from ci.yml
bash scripts/nightly-word.test.sh        # what a red night opens, and a green one closes
bash scripts/changelog-section.test.sh   # the release notes, English and Chinese
bash scripts/check-stripped.test.sh      # a packaged app holds no symbols
# integration (MinIO, built from its source, nightly)
scripts/integration.sh                   # against Ceph RGW 20.2 and 21.2 and RustFS in Docker, each probe's verdict held
SONDE_IT_VERDICTS=update scripts/integration.sh   # a verdict changed on purpose: rewrite crates/probes/tests/live-verdicts.json
```

Run the app's tests through `scripts/ui-tests.sh`, not `nsh test` alone: it keeps them off your own sonde data.
Every word sonde says is in `app/locales` in English and Chinese: the app's, and the phrases Rust says (`phrase.*`,
`core.*`; Rust reads the English there). When the run format changes, set `RENAMES` in `scripts/fixtures.py`, run
it, and commit the fixtures.

## The tour and its pictures

The tour (`app/tests/tour.ts`) walks every place in its key states. Two tests walk it. `app/tests/layout.test.tsx`
(in `scripts/ui-tests.sh`, decisive) holds each stop, headless, wide and at the least size, in English and Chinese:
nothing past the window, no text cut that is not clamped to whole lines, no button over another, every chart with
room. `sh scripts/shots.sh` takes a picture of each stop on a real window (Linux under Xvfb when there is no
display), wide and least, light and dark, English and Chinese, into `app/shots`: a record, not a gate. CI takes
Linux's on main's pushes, and every platform's on the nightly and by hand (Actions › CI › Run workflow, on any
branch: the way to see a pull request's pictures before it merges); `shots-report` says what changed since main's
run before, with difference images. Its pictures are the same each run where they can be: it waits for the window
at rest, not for a while, and fixes the now its times are said against (`SONDE_NOW`, a test's hook: the demo
store's dates, a day called today, an age). The times of the runs it records are its own.

The README's pictures (`docs/images`) come from the tour: `SONDE_README=1 sh scripts/shots.sh` copies them (or copy
them from a run's `sonde-shots-linux` artifact); `shots-report` says which are no longer the tour's.

## Moving the Native Shell pin

The pin is in one place, `Cargo.toml`'s `nsh-*` entries; CI reads it from there (`.github/actions/nsh`).

1. Set every `rev = "…"` of `longbridge/nsh` in `Cargo.toml` to the new commit, then `cargo update -p nsh-core`.
2. Install that commit's `nsh` (above), and run the checks (`scripts/check.sh full`) and the tour; look at the pictures that changed.
3. Say why in [decisions](docs/dev/decisions.md) (D-207 is the pin) and what changed in
   [FINDINGS](docs/dev/FINDINGS.md) and [nsh-issues](docs/dev/nsh-issues.md).

## Releasing

Update `CHANGELOG.md` and the versions, merge to `main`, then push the tag `vX.Y.Z` (or run Actions › Release).
A release promotes what CI's run of that commit on `main` built and checked, whenever you like:
[packaging](docs/dev/packaging.md#releasing) has the steps, every file that holds the version, the artifacts and the
signing secrets. It takes the run once its decisive jobs are green (`decisive.needs` in `ci.yml`), is refused at once,
naming them, when one is red (re-run it, then release again), waits an hour at most for those still at work, and
never waits for the jobs that inform (`scripts/release-wait.sh`).
