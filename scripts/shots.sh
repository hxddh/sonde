#!/usr/bin/env sh
# Screenshots of the app on a real window: tests/shots.test.tsx on this
# machine's desktop target (GTK on Linux, under a virtual display when there
# is none; AppKit on macOS; Win32 on Windows). Fresh config and data; PNGs in
# app/shots (or $SONDE_SHOTS). SHOTS_FILTER="shots wide" or "part 1": those
# variants only (CI runs the four variants one after another on each
# platform, on one build: halves side by side built it twice). The walk
# is tests/tour.ts's, which tests/layout.test.tsx walks too.
set -eu
cd "$(dirname "$0")/../app"
# (the folder crates/analysis/build.rs watches, made before the first build: made by that build, it is newer than
# the build, and the next `nsh test` built the crates again, 40 s to a minute)
mkdir -p ../viewer/.nsh/out
tmp="$(mktemp -d)"
cleanup() {
  [ -n "${wm:-}" ] && kill "$wm" 2>/dev/null || true
  [ -n "${xvfb:-}" ] && kill "$xvfb" 2>/dev/null || true
  # SONDE_SHOTS_KEEP=DIR: the tour's runs kept (tests/fixtures/make.py makes the fixtures of them)
  if [ -n "${SONDE_SHOTS_KEEP:-}" ]; then mkdir -p "$SONDE_SHOTS_KEEP" && cp -R "$tmp/data/runs/." "$SONDE_SHOTS_KEEP/" || true; fi
  rm -rf "$tmp"
  # (the file the tour was told this machine by goes back to its committed form)
  printf '{ "max": "", "os": "" }\n' > tests/shots.env.json
}
trap cleanup EXIT
# Each variant's config and data are fresh (fresh_dirs, below): a variant after another would otherwise open on the
# other's endpoints, not on Welcome as a first launch does.
# committed runs, for the screens that draw measured figures (times,
# latencies, a trial's run over its clean run, two runs compared): the same
# picture each time, where the tour's own runs would measure anew
fresh_dirs() {
  rm -rf "$tmp/config" "$tmp/data"
  export SONDE_CONFIG_DIR="$tmp/config" SONDE_DATA_DIR="$tmp/data"
  mkdir -p "$SONDE_DATA_DIR/runs"
  cp -R tests/fixtures/runs/. "$SONDE_DATA_DIR/runs/"
}
unset AWS_PROFILE AWS_SESSION_TOKEN AWS_ROLE_ARN AWS_WEB_IDENTITY_TOKEN_FILE
# (a run the tour makes outside a repository would carry CI's commit: the same picture on every commit)
unset GITHUB_SHA GITHUB_HEAD_REF GITHUB_REF_NAME
# the now its times are said against, still (crates/fmt/src/clock.rs, app/src/clock.ts): the demo store's objects
# and uploads dated from it, a day called today, an age; the committed runs a month before it. (The tour's own runs
# are recorded at the system's time: their times of day differ each run.)
export SONDE_NOW=2026-12-01T12:00:00Z
export AWS_ACCESS_KEY_ID=AKIDSONDEUITEST AWS_SECRET_ACCESS_KEY=sonde-ui-test-secret \
  AWS_CONFIG_FILE="$tmp/aws-config" AWS_SHARED_CREDENTIALS_FILE="$tmp/aws-credentials" \
  AWS_EC2_METADATA_DISABLED=true
export CARGO_PROFILE_DEV_DEBUG="${CARGO_PROFILE_DEV_DEBUG:-0}" CARGO_INCREMENTAL="${CARGO_INCREMENTAL:-0}"
case "$(uname -s)" in
  Darwin)
    target=macos
    # the window must fit the screen (a CI runner's is 1024×768, a menu bar above)
    if [ -z "${SONDE_SHOT_MAX:-}" ]; then
      res="$(system_profiler SPDisplaysDataType 2>/dev/null | awk '/Resolution/ {print $2"x"$4; exit}')"
      w="${res%x*}"; h="${res#*x}"
      case "$w$h" in *[!0-9]* | "") ;; *) export SONDE_SHOT_MAX="$w"x"$((h - 80))" ;; esac
    fi
    echo "windows at most ${SONDE_SHOT_MAX:-as large as asked}" ;;
  MINGW* | MSYS* | CYGWIN*)
    target=windows
    # the window must fit the screen's working area too: a window asked larger than it is fitted to the screen
    # (each variant then sets its own size: tests/shots.test.tsx)
    if [ -z "${SONDE_SHOT_MAX:-}" ]; then
      res="$(powershell.exe -NoProfile -Command 'Add-Type -AssemblyName System.Windows.Forms; $a = [System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea; "$($a.Width)x$($a.Height)"' 2>/dev/null | tr -d '\r')"
      w="${res%x*}"; h="${res#*x}"
      # (its frame and title bar: 16 across, 48 down)
      case "$w$h" in *[!0-9]* | "") ;; *) export SONDE_SHOT_MAX="$((w - 16))"x"$((h - 48))" ;; esac
    fi
    echo "windows at most ${SONDE_SHOT_MAX:-as large as asked}" ;;
  *) target=linux ;;
esac
if [ "$target" = linux ] && [ -z "${DISPLAY:-}" ]; then
  export DISPLAY=:99
  Xvfb "$DISPLAY" -screen 0 1600x1000x24 >/dev/null 2>&1 &
  xvfb=$!
  sleep 1
  # a window manager, so windows take the size they ask for
  if command -v openbox >/dev/null; then openbox >/dev/null 2>&1 & wm=$!; fi
  sleep 1
fi
# what the tour is told of this machine (its largest window, its system): a file, as its VM has no environment
printf '{ "max": "%s", "os": "%s" }\n' "${SONDE_SHOT_MAX:-}" "$target" > tests/shots.env.json
mkdir -p shots
# a half ("part 1") or the whole tour, a variant at a time (tests/shots.test.tsx's variants by their part)
case "${SHOTS_FILTER:-}" in
  "part 1") variants="wide min" ;;
  "part 2") variants="dark zh" ;;
  "") variants="wide min dark zh" ;;
  *) variants="" ;;
esac
if [ -n "$variants" ]; then
  for v in $variants; do
    fresh_dirs
    nsh test tests/shots.test.tsx --target "$target" --filter "shots $v "
  done
else
  fresh_dirs
  nsh test tests/shots.test.tsx --target "$target" --filter "$SHOTS_FILTER"
fi
if [ -n "${SONDE_SHOTS:-}" ]; then mkdir -p "$SONDE_SHOTS" && cp shots/*.png "$SONDE_SHOTS/"; fi
ls "${SONDE_SHOTS:-shots}"
# SONDE_README=1: the README's pictures (docs/images) from this tour, so they are of this version's screens
if [ -n "${SONDE_README:-}" ]; then
  from="${SONDE_SHOTS:-shots}"
  to=../docs/images
  while read -r shot name; do
    [ -f "$from/$shot.png" ] && cp "$from/$shot.png" "$to/$name.png" && echo "docs/images/$name.png <- $shot"
  done <<'MAP'
wide-01-welcome welcome
wide-01a-demo fix
wide-02b-ran run
wide-02e-trial-plan trial-plan
wide-02g-trial-done trial
wide-02j-trial-time trial-over-clean
wide-03-run run-view
min-03-run run-view-min
zh-03-run run-view-zh
wide-03b-operation operation
wide-03d-filtered filtered
wide-03f-slice slice
wide-03r-whole time
dark-03r-whole time-dark
wide-03i-distribution spread
wide-03l-flows flows
dark-03l-flows flows-dark
wide-03m-latency latency
wide-03p-compare compare
wide-04b-objects store
wide-04d-uploads uploads
wide-05-activity activity
wide-05c-endpoints endpoints
wide-06-palette palette
MAP
fi
