#!/usr/bin/env sh
# UI tests, headless (nsh test). Each run uses fresh config and data
# directories. With no part named, every part, one after another; with parts
# named, those alone, in that order (CI's ui (linux) runs them on three
# runners side by side: `desktop layout:min`, `screens run`, `layout:wide viewer`):
#   desktop   tests/desktop.test.tsx
#   screens   tests/screens.test.tsx
#   run       tests/run.test.tsx
#   layout    tests/layout.test.tsx: the tour's every stop held to fit
#             (`layout:min`, `layout:wide`: the variants whose name starts so)
#   viewer    the web viewer's (viewer/tests/viewer.test.tsx)
# With UI_LANES=2 and no part named, desktop first (it builds), then `screens
# run` beside `layout viewer`: `macos`'s, one runner that builds cold.
# `ui-tests.sh perf` runs the performance tests alone (100,000 rows loaded and
# scrolled; a run of 100,000 operations opened and scrolled; startup, and a still
# Time pane's work; CI's nightly run).
set -eu
self="$(cd "$(dirname "$0")" && pwd)/ui-tests.sh"
cd "$(dirname "$self")/../app"
# (the folder crates/analysis/build.rs watches, made before the first build: made by that build, it is newer than
# the build, and the next `nsh test` built the crates again, 40 s to a minute)
mkdir -p ../viewer/.nsh/out
tmp="$(mktemp -d)"
# (the file the tests are told this machine by goes back to its committed form: by the run that wrote it, when its
# lanes are done)
if [ -n "${UI_LANE:-}" ]; then
  trap 'rm -rf "$tmp"' EXIT
else
  trap 'rm -rf "$tmp"; printf '"'"'{ "os": "" }\n'"'"' > tests/host.env.json' EXIT
fi
# which shell Run starts a program in, told to the tests (tests/shell.ts): a file, as their VM has no environment
case "$(uname -s)" in
  Darwin) os=macos ;;
  MINGW* | MSYS* | CYGWIN*) os=windows ;;
  *) os=linux ;;
esac
[ -n "${UI_LANE:-}" ] || printf '{ "os": "%s" }\n' "$os" > tests/host.env.json
export SONDE_CONFIG_DIR="$tmp/config" SONDE_DATA_DIR="$tmp/data"
# the same credential chain everywhere: dummy keys from the environment, no
# profiles, no instance metadata (a CI runner may answer IMDS)
unset AWS_PROFILE AWS_SESSION_TOKEN AWS_ROLE_ARN AWS_WEB_IDENTITY_TOKEN_FILE \
  AWS_CONTAINER_CREDENTIALS_FULL_URI AWS_CONTAINER_CREDENTIALS_RELATIVE_URI
export AWS_ACCESS_KEY_ID=AKIDSONDEUITEST AWS_SECRET_ACCESS_KEY=sonde-ui-test-secret \
  AWS_CONFIG_FILE="$tmp/aws-config" AWS_SHARED_CREDENTIALS_FILE="$tmp/aws-credentials" \
  AWS_EC2_METADATA_DISABLED=true
# the generated runner workspace keeps its own profiles: no debug info keeps it small
export CARGO_PROFILE_DEV_DEBUG="${CARGO_PROFILE_DEV_DEBUG:-0}"
export CARGO_INCREMENTAL="${CARGO_INCREMENTAL:-0}"
# (Native Shell's second copy of every build, for other checkouts: 6 GB of a runner's disk)
export NSH_RUSTC_CACHE="${NSH_RUSTC_CACHE:-0}"
if [ "${1:-}" = perf ]; then
  # a run of 100 000 operations in its runs folder (the second test's)
  python3 tests/fixtures/big.py "$SONDE_DATA_DIR/runs"
  nsh test tests/perf.test.tsx --trace
  exit
fi
# The layout tests walk the tour (tests/tour.ts), a variant at a time, each from a first launch (fresh config and
# data) with the committed runs in its data folder and the tour's fixed now, as scripts/shots.sh gives the
# screenshots' tour. (Their variants are the test file's: `name: "…"`.)
# ($1: the variants whose name starts with it; every variant when empty)
layout() {
  for v in $(sed -n 's/^  { name: "\('"${1:-}"'[a-z-]*\)".*/\1/p' tests/layout.test.tsx); do
    rm -rf "$tmp/layout"
    mkdir -p "$tmp/layout/data/runs"
    cp -R tests/fixtures/runs/. "$tmp/layout/data/runs/"
    SONDE_CONFIG_DIR="$tmp/layout/config" SONDE_DATA_DIR="$tmp/layout/data" SONDE_NOW=2026-12-01T12:00:00Z \
      nsh test tests/layout.test.tsx --filter "layout $v"
  done
}
if [ $# -eq 0 ] && [ "${UI_LANES:-1}" = 2 ]; then
  export UI_LANE=1
  sh "$self" desktop
  sh "$self" screens run > "$tmp/beside.log" 2>&1 &
  beside=$!
  failed=0
  sh "$self" layout viewer || failed=$?
  wait "$beside" || failed=$?
  cat "$tmp/beside.log"
  exit "$failed"
fi
[ $# -gt 0 ] || set -- desktop screens run layout viewer
# (every part named is known before any runs: a misspelt one fails at once, not after the others' minutes)
for p in "$@"; do
  case "$p" in
    desktop | screens | run | layout | viewer) ;;
    layout:*)
      # (a prefix no variant has would run none and pass)
      grep -q "^  { name: \"${p#layout:}[a-z-]*\"" tests/layout.test.tsx || {
        echo "ui-tests.sh: no layout variant starts \"${p#layout:}\" (tests/layout.test.tsx)" >&2
        exit 64
      }
      ;;
    *)
      echo "ui-tests.sh: no part \"$p\" (desktop, screens, run, layout or layout:<variant>, viewer; or perf alone)" >&2
      exit 64
      ;;
  esac
done
for p in "$@"; do
  case "$p" in
    layout) layout ;;
    layout:*) layout "${p#layout:}" ;;
    viewer) (cd ../viewer && nsh test tests/viewer.test.tsx) ;;
    *) nsh test "tests/$p.test.tsx" ;;
  esac
done
