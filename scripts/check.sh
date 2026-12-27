#!/usr/bin/env bash
# One command for the checks, from quick to all that CI's decisive jobs run here:
#
#   scripts/check.sh quick   # cargo fmt --check, clippy and tests of the crates changed from origin/main (every crate
#                            # when the workspace's own files changed, or no origin/main), the lint scripts
#   scripts/check.sh app     # the app's tests, headless (scripts/ui-tests.sh: data folders of their own)
#   scripts/check.sh full    # what CI's decisive jobs run that runs here (`decisive.needs` in ci.yml); a tool
#                            # that is not installed (docker, cargo-deny, cargo-shear, shellcheck, actionlint, the
#                            # MSRV toolchain) is said as skipped
#
# Every step runs, whatever the one before said; the last line is `ok` or `failed`, as the lint scripts' is.
# Cargo builds where the caller says (AGENTS.md: CARGO_TARGET_DIR of your own, CARGO_INCREMENTAL=0).
set -uo pipefail
cd "$(dirname "$0")/.." || exit 2
mode="${1:-quick}"
case "$mode" in quick | app | full) ;; *) echo "usage: scripts/check.sh quick|app|full" >&2; echo failed; exit 2 ;; esac
[ -n "${CARGO_TARGET_DIR:-}" ] || echo "note: CARGO_TARGET_DIR is not set: cargo builds into ./target (AGENTS.md: build into a folder of your own)"
# Cargo collects no stale build: every change to a crate leaves a copy (458 of sonde-analysis's 80 MB rlib, 36 GB in
# all, seen once). Said past SONDE_TARGET_WARN_GB (20); the disk is the caller's to clear.
target_size() {
  local dir="${CARGO_TARGET_DIR:-target}" warn="${SONDE_TARGET_WARN_GB:-20}" kb
  [ -d "$dir" ] || return 0
  kb="$(timeout 30 du -sk "$dir" 2>/dev/null | cut -f1)" || return 0
  [ -n "$kb" ] && [ "$kb" -gt $((warn * 1024 * 1024)) ] || return 0
  echo "note: $dir holds $((kb / 1024 / 1024)) GB, mostly stale builds: \`cargo clean\` (or rm -rf it) frees it; the next build is a cold one"
}
target_size

failed=()
skipped=()
step() {
  local name="$1"
  shift
  echo "== $name"
  if "$@"; then echo "   ok: $name"; else echo "   FAILED: $name"; failed+=("$name"); fi
}
skip() {
  echo "== $1: skipped ($2)"
  skipped+=("$1")
}
have() { command -v "$1" >/dev/null 2>&1; }

# the lint scripts, each judged by its last line (`… ok` or `… failed`)
lints() {
  local s out last st=0
  for s in scripts/lint-*.py scripts/check-locales.py scripts/check-readme-images.py; do
    out="$(python3 "$s" 2>&1)"
    last="$(tail -n 1 <<<"$out")"
    if [[ "$last" == *ok ]]; then
      echo "   $s: ok"
    else
      echo "$out" | tail -n 20 | sed 's/^/   /'
      st=1
    fi
  done
  return "$st"
}

# the crates changed from origin/main (committed, staged, not yet, new), as `-p name` each; every crate (none
# printed, a 0 status) when the workspace's own files changed or there is no origin/main to tell from; a 1 status
# when no Rust changed at all
crates() {
  local base files dirs d
  base="$(git merge-base origin/main HEAD 2>/dev/null)" || return 0
  files="$( { git diff --name-only "$base"; git ls-files --others --exclude-standard; } | sort -u)"
  if grep -qE '^(Cargo\.toml|Cargo\.lock|rust-toolchain(\.toml)?|\.cargo/|deny\.toml|rustfmt\.toml)' <<<"$files"; then return 0; fi
  dirs="$(sed -n 's#^crates/\([^/]*\)/.*#\1#p' <<<"$files" | sort -u)"
  [ -n "$dirs" ] || return 1
  for d in $dirs; do
    [ -f "crates/$d/Cargo.toml" ] && awk '/^\[package\]/ { p = 1; next } /^\[/ { p = 0 } p && /^name *=/ { gsub(/[" ]/, "", $0); sub(/^name=/, ""); print "-p " $0; exit }' "crates/$d/Cargo.toml"
  done
  return 0
}

rust_quick() {
  local picked status=0
  picked="$(crates)" || status=$?
  if [ "$status" = 1 ]; then
    skip "clippy and tests" "no Rust changed from origin/main"
    return
  fi
  # shellcheck disable=SC2086 # (each `-p name` its own words)
  if [ -n "$picked" ]; then
    echo "   crates changed from origin/main: ${picked//-p /}"
    step "clippy (changed crates)" cargo clippy $picked --all-targets -- -D warnings
    step "tests (changed crates)" cargo test $picked --locked
  else
    echo "   every crate (the workspace's own files changed, or no origin/main to tell from)"
    step "clippy" cargo clippy --workspace --all-targets -- -D warnings
    step "tests" cargo test --workspace --locked
  fi
}

nsh_build_clean() {
  (cd app && nsh build App.tsx 2>&1 | tee "${TMPDIR:-/tmp}/sonde-check-build.log") || return 1
  ! grep -E "^warn" "${TMPDIR:-/tmp}/sonde-check-build.log" | grep -v "WebKitGTK"
}

case "$mode" in
  quick)
    step "cargo fmt --check" cargo fmt --all --check
    rust_quick
    step "lint scripts" lints
    ;;
  app)
    if have nsh; then step "the app's tests (scripts/ui-tests.sh)" sh scripts/ui-tests.sh; else skip "the app's tests" "no nsh"; fi
    ;;
  full)
    # lint
    step "cargo fmt --check" cargo fmt --all --check
    step "clippy" cargo clippy --workspace --all-targets -- -D warnings
    if have cargo-shear; then step "no unused dependencies" cargo shear; else skip "cargo shear" "not installed"; fi
    step "fixtures in the current format" python3 scripts/fixtures.py --check
    step "lint scripts" lints
    if have nsh; then
      step "nsh check" sh -c 'cd app && nsh check'
      step "nsh build reports no warnings" nsh_build_clean
    else
      skip "nsh check and build" "no nsh"
    fi
    # msrv
    msrv="$(sed -n 's/^rust-version = "\(.*\)"$/\1/p' Cargo.toml)"
    if rustup run "$msrv" rustc --version >/dev/null 2>&1; then
      step "builds with rust-version $msrv" cargo "+$msrv" check --workspace --all-targets --locked
    else
      skip "msrv" "no Rust $msrv toolchain (rustup toolchain install $msrv)"
    fi
    # unit, fixes (Java's compile against its SDK is the nightly's, as in CI)
    step "tests" cargo test --workspace --locked
    step "docs/probes.md is what the catalog makes" python3 scripts/gen-probe-docs.py --check
    step "every fix compiles (SONDE_FIXES_STRICT)" env SONDE_FIXES_STRICT=1 cargo test --locked -p sonde-analysis --test fix_code -- --skip every_java_fix_compiles_against_the_sdk
    # supply
    if have cargo-deny; then step "licences, sources and bans" cargo deny --locked check licenses bans sources; else skip "cargo deny" "not installed"; fi
    # action
    if have shellcheck; then
      step "shellcheck" shellcheck action/*.sh install.sh scripts/release-wait*.sh scripts/nightly-word*.sh scripts/changelog-section*.sh scripts/check-stripped*.sh scripts/check.sh scripts/cli-archive.sh
    else
      skip "shellcheck" "not installed"
    fi
    if have actionlint; then step "actionlint" actionlint; else skip "actionlint" "not installed"; fi
    step "the action's scripts" bash action/test.sh
    step "release-wait" bash scripts/release-wait.test.sh
    step "nightly word" bash scripts/nightly-word.test.sh
    step "changelog sections" bash scripts/changelog-section.test.sh
    step "check-stripped" bash scripts/check-stripped.test.sh
    # ui
    if have nsh; then step "the app's tests (scripts/ui-tests.sh)" sh scripts/ui-tests.sh; else skip "the app's tests" "no nsh"; fi
    # integration
    if have docker && docker info >/dev/null 2>&1; then
      step "integration (ceph ceph21 rustfs)" scripts/integration.sh
    else
      skip "integration" "no docker"
    fi
    echo "(not here: the builds of every platform, budgets' release runs and record's SDKs: CI's build, budgets and record jobs)"
    ;;
esac

echo
[ "${#skipped[@]}" -eq 0 ] || echo "skipped: $(printf '%s, ' "${skipped[@]}" | sed 's/, $//')"
if [ "${#failed[@]}" -gt 0 ]; then
  echo "failed steps: $(printf '%s, ' "${failed[@]}" | sed 's/, $//')"
  echo failed
  exit 1
fi
echo ok
