#!/usr/bin/env bash
# The action's steps (sonde-action.sh) against a stand-in gh and sonde: which
# baseline is fetched, which comment is edited, what each step outputs.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
t="$(mktemp -d)"
trap 'rm -rf "$t"' EXIT
mkdir -p "$t/bin"
# (the stand-in gh's --jq is jq's; the steps themselves never call jq: a stand-in jq fails them)
REAL_JQ="$(command -v jq)"
export REAL_JQ

cat >"$t/bin/gh" <<'EOF'
#!/usr/bin/env bash
echo "gh $*" >>"$FAKE/gh.log"
case "$1 $2" in
  "run list")
    # (runs that failed are listed only to who asks for every completed run)
    case " $* " in *" --status completed "*) for id in ${FAKE_FAILED_RUNS:-}; do echo "$id"; done ;; esac
    for id in ${FAKE_RUNS:-}; do echo "$id"; done ;;
  "run download")
    [ "$3" = "${FAKE_HAS:-}" ] || exit 1
    while [ $# -gt 0 ]; do [ "$1" = -D ] && dir="$2"; shift; done
    mkdir -p "$dir" && touch "$dir/run.sonde" ;;
  "api user")
    # a personal token's user; the workflow's token and an app's are refused
    [ -n "${FAKE_LOGIN:-}" ] || { echo "Resource not accessible by integration" >&2; exit 1; }
    echo "$FAKE_LOGIN" ;;
  "api --paginate")
    if [ -n "${FAKE_COMMENTS_JSON:-}" ]; then
      expr=""
      while [ $# -gt 0 ]; do [ "$1" = --jq ] && expr="$2"; shift; done
      printf '%s\n' "$FAKE_COMMENTS_JSON" | "$REAL_JQ" -r "$expr"
    elif [ -n "${FAKE_COMMENT:-}" ]; then
      echo "$FAKE_COMMENT"
    fi ;;
  "api -X")
    for a in "$@"; do case "$a" in body=*) printf '%s' "${a#body=}" >"$FAKE/body" ;; esac; done
    echo "https://github.test/$4" ;;
esac
EOF
cat >"$t/bin/sonde" <<'EOF'
#!/usr/bin/env bash
printf '%s\n' "$@" >"$FAKE/sonde.$1"
case "$1" in
  run)
    # where it ran, and the code there
    pwd >"$FAKE/sonde.pwd"
    cat etl.py >"$FAKE/sonde.code" 2>/dev/null || true
    ls >"$FAKE/sonde.ls"
    # where it wrote, and its data folder; with FAKE_EXEC, the program, under it
    printf '%s\n' "${SONDE_DATA_DIR:-}" >"$FAKE/sonde.data"
    printf '%s\n' "${GH_TOKEN-none}" >"$FAKE/sonde.token"
    while [ $# -gt 0 ] && [ "$1" != -- ]; do [ "$1" = -o ] && touch "$2"; shift; done
    [ -z "${FAKE_EXEC:-}" ] || { shift; SONDE_UNDER=1 "$@" || true; }
    exit "${FAKE_RUN_EXIT:-0}" ;;
  check) printf '%s\n' "${SONDE_REPORT_URL:-}" >"$FAKE/sonde.report-url"
    # (asked for JSON: its error, as sonde writes it on stdout)
    case " $* " in *" -f json "*) printf '%s\n' "${FAKE_CHECK_JSON:-}"; exit "${FAKE_CHECK:-0}" ;; esac
    echo "### sonde: within budget ✅"
    [ -z "${FAKE_CHECK_MD:-}" ] || cat "$FAKE_CHECK_MD"
    exit "${FAKE_CHECK:-0}" ;;
  show) [ -z "${FAKE_SHOW_OUT:-}" ] || printf '%s\n' "$FAKE_SHOW_OUT"; exit "${FAKE_SHOW:-0}" ;;
  share) while [ $# -gt 0 ]; do [ "$1" = -o ] && echo page >"$2"; shift; done ;;
esac
EOF
cat >"$t/bin/jq" <<'EOF'
#!/usr/bin/env bash
echo "jq $*" >>"$FAKE/jq.log"
exit 3
EOF
chmod +x "$t/bin/gh" "$t/bin/sonde" "$t/bin/jq"

# (none of the runner's own: CI runs this in a workflow of its own)
unset GITHUB_EVENT_NAME GITHUB_BASE_REF GITHUB_REF_NAME GITHUB_RUN_ID GITHUB_ACTION_REF SONDE_VERSION SONDE_DATA_DIR
export PATH="$t/bin:$PATH" FAKE="$t" RUNNER_TEMP="$t/runner" GITHUB_OUTPUT="$t/out"
export GITHUB_REPOSITORY=o/r GITHUB_WORKFLOW_REF="o/r/.github/workflows/ci.yml@refs/pull/7/merge"
export GITHUB_STEP_SUMMARY="$t/summary"
step() { : >"$GITHUB_OUTPUT"; bash "$here/sonde-action.sh" "$@"; }
# (out of any git checkout: a pull request's merge-base is recorded only in one, below)
mkdir -p "$t/nogit" && cd "$t/nogit"
# an output as GitHub reads it (read-output.sh: what the workflows that run these steps read it with)
output() { bash "$here/read-output.sh" "$1" "$GITHUB_OUTPUT"; }
failed=0
is() {
  if [ "$2" != "$3" ]; then
    echo "FAIL $1: got [$2], want [$3]" >&2
    failed=1
  else echo "ok   $1"; fi
}

# install: a major's tag is the newest release of that major, a release's tag
# that release (a stand-in curl serves the releases and refuses downloads)
mkdir -p "$t/net"
cat >"$t/net/curl" <<'EOF'
#!/usr/bin/env bash
for a in "$@"; do case "$a" in https://*) url="$a" ;; esac; done
case "$url" in
  https://api.github.com/*)
    printf '  "tag_name": "%s",\n' v20.0.0 v19.3.0-rc.1 v19.2.10 v19.2.9 v19.0.0 v18.4.0 ;;
  *) echo "curl $url" >>"$FAKE/curl.log"; exit 22 ;;
esac
EOF
chmod +x "$t/net/curl"
# the action as checked out at a ref: its scripts beside a Cargo.toml of its version
mkdir -p "$t/at/action"
cp "$here/sonde-action.sh" "$t/at/action/"
cp "$here/../install.sh" "$t/at/"
# what was downloaded (the release's path) for the action at REF with VERSION;
# what it said in $t/said
fetched() {
  : >"$t/curl.log"
  printf '[workspace.package]\nversion = "%s"\n' "${OWN:-19.1.0}" >"$t/at/Cargo.toml"
  PATH="$t/net:$PATH" GITHUB_ACTION_REF="$1" SONDE_VERSION="${2:-}" bash "$t/at/action/sonde-action.sh" install >"$t/said" 2>&1 || true
  sed -n 's|.*/releases/\(.*\)/sonde-.*|\1|p' "$t/curl.log" | head -n 1
}
is "install @v19: the newest 19.x" "$(fetched v19)" download/v19.2.10
is "install @v18: the newest 18.x" "$(fetched v18)" download/v18.4.0
is "install @v19.0.0: that release" "$(fetched v19.0.0)" download/v19.0.0
is "install @v19 with a version: that version" "$(fetched v19 19.0.0)" download/v19.0.0
is "install @v19 with latest: the latest" "$(fetched v19 latest)" latest/download
is "install @v19.2: the newest 19.2.x" "$(fetched v19.2)" download/v19.2.10
is "install @v19 with 19.0: the newest 19.0.x" "$(fetched v19 19.0)" download/v19.0.0
is "install @v19.3 (a prerelease alone) fails before downloading" "$(fetched v19.3)" ""
is "it says so" "$(grep -c 'no release of sonde 19.3 found' "$t/said")" 1
is "install with a version that is none fails before downloading" "$(fetched v19 19.x)" ""
is "it says what a version is" "$(grep -c 'SONDE_VERSION=19.x: a version (34.0.0), a major (34)' "$t/said")" 1
is "install with path traversal in a dotted version fails before downloading" "$(fetched v19 '1.2.3/../../evil')" ""
is "install of a major with no release fails before downloading" "$(fetched v7)" ""
# a branch, a commit, a local checkout: the newest release of its own major, never `latest`
is "install @main of 19.1.0: the newest 19.x" "$(fetched main)" download/v19.2.10
is "it says why" "$(grep -c 'is sonde 19.1.0.s: installing the newest 19.x' "$t/said")" 1
# a commit does not move: exactly the version its Cargo.toml says
is "install @<commit> of 19.2.9: that release" "$(OWN=19.2.9 fetched 0123456789abcdef0123456789abcdef01234567)" download/v19.2.9
is "it says why" "$(grep -c 'at commit 0123456 is sonde 19.2.9.s: installing 19.2.9' "$t/said")" 1
is "install @<commit> with a version: that version" "$(OWN=19.2.9 fetched 0123456789abcdef0123456789abcdef01234567 19)" download/v19.2.10
is "install @0123abc (no commit's 40 digits: a branch) of 18.0.0: the newest 18.x" "$(OWN=18.0.0 fetched 0123abc)" download/v18.4.0
is "install from ./ of 19.1.0: the newest 19.x" "$(fetched "")" download/v19.2.10
is "install @main of an unreleased 21.0.0 fails before downloading" "$(OWN=21.0.0 fetched main)" ""
is "it says so" "$(grep -c '^::error title=sonde::sonde 21 could not be installed' "$t/said")" 1
is "install @main with latest is refused" "$(fetched main latest)" ""
is "it says what to set" "$(grep -c 'set version: 19, or use the action at a release.s tag (@v19)' "$t/said")" 1
is "install @a-branch-like-v2-fix is a branch" "$(fetched v2-fix)" download/v19.2.10

# install.sh unpacks a release's archive: the binary, and its manual pages
# beside a bin folder (a stand-in curl serves one archive for any platform)
mkdir -p "$t/rel/man/man1" "$t/serve"
printf '#!/bin/sh\necho "sonde 99.0.0"\n' >"$t/rel/sonde" && chmod +x "$t/rel/sonde"
echo ".TH sonde 1" >"$t/rel/man/man1/sonde.1"
tar -C "$t/rel" -czf "$t/serve/a.tar.gz" sonde man
(cd "$t/serve" && { sha256sum a.tar.gz 2>/dev/null || shasum -a 256 a.tar.gz; }) >"$t/serve/a.tar.gz.sha256"
cat >"$t/serve/curl" <<'EOF'
#!/usr/bin/env bash
while [ $# -gt 0 ]; do case "$1" in -o) out="$2"; shift ;; https://*) url="$1" ;; esac; shift; done
case "$url" in
  *.tar.gz) cp "$SERVE/a.tar.gz" "$out" ;;
  *.tar.gz.sha256) cp "$SERVE/a.tar.gz.sha256" "$out" ;;
  *) exit 22 ;;
esac
EOF
chmod +x "$t/serve/curl"
installs() { # into DIR, what install.sh says to $t/said
  PATH="$t/serve:$PATH" SERVE="$t/serve" SONDE_VERSION=99.0.0 SONDE_VERIFY=0 SONDE_INSTALL_DIR="$1" sh "$here/../install.sh" >"$t/said" 2>&1
}
installs "$t/home/bin"
is "install: the binary" "$("$t/home/bin/sonde" --version)" "sonde 99.0.0"
is "install: its manual pages beside bin" "$(cat "$t/home/share/man/man1/sonde.1")" ".TH sonde 1"
installs "$t/elsewhere"
is "install: none beside a folder that is no bin" "$(find "$t" -maxdepth 1 -name share | wc -l | tr -d ' ')" 0

# a Mac: Apple silicon's build, under Rosetta too; an Intel one's until 46.2.0, the last (47.0, D-814)
mkdir -p "$t/mac"
cat >"$t/mac/uname" <<'EOF'
#!/bin/sh
case "$1" in -s) echo Darwin ;; *) echo "$MACHINE" ;; esac
EOF
cat >"$t/mac/sysctl" <<'EOF'
#!/bin/sh
echo "$ARM"
EOF
cp "$t/net/curl" "$t/mac/curl"
sed -i.was 's/v20.0.0/v47.0.0 v46.2.0/' "$t/mac/curl"
chmod +x "$t/mac/"*
mac() { # MACHINE ARM VERSION: the file asked for
  : >"$t/curl.log"
  PATH="$t/mac:$PATH" MACHINE="$1" ARM="$2" SONDE_VERSION="$3" SONDE_VERIFY=0 SONDE_INSTALL_DIR="$t/mac/bin" sh "$here/../install.sh" >"$t/said" 2>&1 || true
  sed -n 's|.*/releases/||p' "$t/curl.log" | head -n 1
}
is "install on Apple silicon" "$(mac arm64 1 47)" download/v47.0.0/sonde-macos-aarch64.tar.gz
is "install in a shell under Rosetta" "$(mac x86_64 1 latest)" latest/download/sonde-macos-aarch64.tar.gz
is "install on an Intel Mac: 46.2.0 and before" "$(mac x86_64 0 46) $(mac x86_64 0 v46.2.0) $(mac x86_64 0 9.1.0)" \
  "download/v46.2.0/sonde-macos-x86_64.tar.gz download/v46.2.0/sonde-macos-x86_64.tar.gz download/v9.1.0/sonde-macos-x86_64.tar.gz"
for v in latest 47 47.0.0 100.0.0; do
  is "install of $v on an Intel Mac is refused" "$(mac x86_64 0 "$v")" ""
  is "it gives the command for the last with it" "$(grep -c 'SONDE_VERSION=46.2.0 sh' "$t/said")" 1
done

# a pull request: the newest of the base branch's runs that kept the artifact
export GITHUB_BASE_REF=main
FAKE_RUNS="11 22" FAKE_HAS=22 step baseline >"$t/said"
is "baseline from the base branch's run that has it" "$(output baseline)" "$t/runner/sonde/baseline/run.sonde"
is "it says which run" "$(grep -c 'actions/runs/22' "$t/said")" 1
is "of this workflow, on the base branch" "$(grep -c -- '--workflow ci.yml --branch main' "$t/gh.log")" 1
FAKE_SHOW=65 FAKE_RUNS="11 22" FAKE_HAS=22 step baseline >"$t/said"
is "a run an earlier sonde wrote is not a baseline" "$(output baseline)" auto
is "it says why" "$(grep -c 'not one this sonde reads' "$t/said")" 1
# a push whose check failed kept its run (41 review): a change merged on
# purpose is the branch's measure from then on; Keep decides, not success
FAKE_FAILED_RUNS="33" FAKE_RUNS="11 22" FAKE_HAS=33 step baseline >"$t/said"
is "a kept run of a failed workflow run is a baseline" "$(output baseline)" "$t/runner/sonde/baseline/run.sonde"
is "every finished run is asked for" "$(grep -c -- '--status completed' "$t/gh.log")" "$(grep -c '^gh run list' "$t/gh.log")"
is "a push's run is kept when its check failed, never when unclear" "$(awk '/^    - name: Keep the run/ { on = 1; next } /^    - name:/ { on = 0 } on && /github.event_name == .push. && steps.check.outputs.passed == .false. && steps.check.outputs.unclear != .true./ { print 1 }' "$here/../action.yml")" 1
is "the Baseline step reads the config input's sonde.toml, as Check does" "$(awk '/^    - name: Baseline/ { on = 1; next } /^    - name:/ { on = 0 } on && /SONDE_CONFIG: \$\{\{ inputs.config \}\}/ { print 1 }' "$here/../action.yml")" 1
is "the run is kept as a baseline only when the program succeeded" "$(awk '/^    - name: Keep the run/ { on = 1; next } /^    - name:/ { on = 0 } on && /if: .*steps.record.outputs.exit == .0./ { print 1 }' "$here/../action.yml")" 1
# (38.0: after a check that could not check the run too, never only on success())
for s in "Report" "Keep the report" "Keep the run" "Comment"; do
  is "the $s step runs unless cancelled" "$(awk -v s="$s" 'index($0, "    - name: " s) == 1 { on = 1; next } /^    - name:/ { on = 0 } on && /if: \$\{\{ !cancelled\(\) && / { print 1 }' "$here/../action.yml")" 1
done
FAKE_RUNS="11" step baseline >"$t/said"
is "none kept: auto (no baseline yet: held to sonde.toml's limits, else a first run)" "$(output baseline)" auto
is "none kept: a warning" "$(grep -c '^::warning title=sonde::no baseline' "$t/said")" 1
# sonde.toml naming a baseline: nothing passed, so it applies
mkdir -p "$t/proj/sub" && printf '[program]\nname = "x"\n\n[check]  # the gate\r\nbaseline = "base.sonde"\r\n' >"$t/proj/sonde.toml"
(cd "$t/proj/sub" && FAKE_RUNS="11" step baseline >/dev/null)
is "none kept, sonde.toml names one: nothing passed" "$(output baseline)" ""
printf '[check]\nmax-requests = 10\n[other]\nbaseline = "x"\n' >"$t/proj/sonde.toml"
(cd "$t/proj/sub" && FAKE_RUNS="11" step baseline >/dev/null)
is "a baseline outside [check] is not its" "$(output baseline)" auto
SONDE_CONFIG="$t/proj/named.toml" FAKE_RUNS="11" step baseline >/dev/null
is "config names no file there: auto" "$(output baseline)" auto
printf '[check]\nbaseline = "auto"\n' >"$t/proj/named.toml"
SONDE_CONFIG="$t/proj/named.toml" FAKE_RUNS="11" step baseline >/dev/null
is "the config input's sonde.toml is the one read" "$(output baseline)" ""
is "it says why no merge-base was recorded" "$(grep -c 'its merge-base could not be recorded (not a git checkout)' "$t/said")" 1
is "and nothing was run" "$([ -f "$t/sonde.pwd" ] && echo ran || echo none)" none

# none kept, in a checkout: the pull request's merge-base, recorded in this job
# (`git merge-base origin/BASE HEAD`), first of a shallow clone of the pull
# request's branch (actions/checkout with `ref: head_ref`): where it left the base
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@t GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@t GIT_CONFIG_NOSYSTEM=1 HOME="$t"
git init -q -b main "$t/src"
(
  cd "$t/src"
  mkdir job && echo base >job/etl.py && git add . && git commit -qm base
  git checkout -qb pr && echo pr >job/etl.py && git commit -qam pr
  git checkout -q main && echo later >job/later && git add . && git commit -qm later
)
git clone -q --bare "$t/src" "$t/origin.git"
git clone -q --depth 1 --branch pr "file://$t/origin.git" "$t/repo"
cd "$t/repo/job"
rm -f "$t/sonde.pwd"
SONDE_RUN="python3 etl.py" SONDE_NAME=etl FAKE_RUNS="11" step baseline >"$t/said"
is "the merge-base is the baseline" "$(output baseline)" "$t/runner/sonde/merge-base-run/merge-base.sonde"
is "it says which commit" "$(grep -c '^::notice title=sonde::baseline: the merge-base [0-9a-f]\{7\} of main, recorded in this job' "$t/said")" 1
is "of a branch: recorded from where it left the base" "$(cat "$t/sonde.code")" base
is "not from the base branch's newest" "$(grep -c '^later$' "$t/sonde.ls")" 0
is "in the working directory of its checkout" "$(basename "$(cat "$t/sonde.pwd")")/$(basename "$(dirname "$(cat "$t/sonde.pwd")")")" job/merge-base
is "the same command and name" "$(tail -n 4 "$t/sonde.run" | paste -sd'|')" "etl|--|python3|etl.py"
is "its checkout is gone after" "$(git worktree list | wc -l | tr -d ' ')" 1
is "in a data folder of its own, not the runner's" "$(cat "$t/sonde.data")" "$t/runner/sonde/merge-base-data"
is "in a folder of its own, not the run's (never its run before)" "$(dirname "$(sed -n '/^-o$/{n;p;}' "$t/sonde.run")")" "$t/runner/sonde/merge-base-run"
# shellcheck disable=SC2016 # (expanded by setup, in its folder)
GH_TOKEN=secret SONDE_RUN="python3 etl.py" SONDE_SETUP='echo "$PWD" >"$FAKE/setup.pwd"; echo "${GH_TOKEN-none}" >"$FAKE/setup.token"' FAKE_RUNS="" step baseline >/dev/null
is "setup runs first, in the same folder" "$(cat "$t/setup.pwd")" "$(cat "$t/sonde.pwd")"
is "setup is not given the action's token" "$(cat "$t/setup.token")" none
is "nor is the merge-base's program" "$(cat "$t/sonde.token")" none
SONDE_RUN="python3 etl.py" SONDE_SETUP="false" step baseline >"$t/said"
is "setup failed: held to its budget" "$(output baseline)" auto
is "it says why" "$(grep -c 'could not be recorded (setup failed in the merge-base.s checkout)' "$t/said")" 1
SONDE_RUN="python3 etl.py" FAKE_RUN_EXIT=3 step baseline >"$t/said"
is "its program failed: held to its budget" "$(output baseline)" auto
is "it says why, and what to set" "$(grep -c "the merge-base's program exited 3: .*the setup input" "$t/said")" 1
# a push is no pull request: no merge-base
GITHUB_BASE_REF="" GITHUB_REF_NAME=main SONDE_RUN="python3 etl.py" step baseline >"$t/said"
is "a push with none kept: no merge-base" "$(grep -c 'merge-base' "$t/said")" 0
# actions/checkout's default: the pull request merged into its base
# (refs/pull/7/merge, depth 1), whose merge-base is the base branch's commit
# it was merged into, its newest when the merge was made
(
  cd "$t/src"
  git checkout -q --detach main && git merge -q --no-ff pr -m merge
  git push -q "$t/origin.git" HEAD:refs/pull/7/merge && git checkout -q main
)
git init -q "$t/merged"
cd "$t/merged"
git remote add origin "file://$t/origin.git"
git fetch -q --no-tags --depth=1 origin +refs/pull/7/merge:refs/remotes/pull/7/merge
git checkout -q --detach refs/remotes/pull/7/merge
cd job
SONDE_RUN="python3 etl.py" FAKE_RUNS="" step baseline >"$t/said"
is "of the merge: the merge-base is the baseline" "$(output baseline)" "$t/runner/sonde/merge-base-run/merge-base.sonde"
is "recorded from the base branch's commit it was merged into" "$(cat "$t/sonde.code")/$(grep -c '^later$' "$t/sonde.ls")" base/1
is "which is the merge's first parent" "$(grep -c "^::notice title=sonde::baseline: the merge-base $(git rev-parse --short=7 HEAD^1) of main" "$t/said")" 1
cd "$t/nogit"
SONDE_BASELINE=none step baseline
is "none asked: none, passed on (no baseline at all)" "$(output baseline)" none
SONDE_BASELINE=https://x/b.sonde step baseline
is "a URL is passed on" "$(output baseline)" https://x/b.sonde
# a push: this branch's earlier run, never its own
unset GITHUB_BASE_REF
: >"$t/gh.log"
GITHUB_REF_NAME=main GITHUB_RUN_ID=11 FAKE_RUNS="11 22" FAKE_HAS=22 step baseline >/dev/null
is "a push takes the run before it" "$(output baseline)" "$t/runner/sonde/baseline/run.sonde"
is "and never downloads its own" "$(grep -c 'download 11' "$t/gh.log")" 0
is "of the pushes" "$(grep -c -- '--branch main --event push' "$t/gh.log")" 1
# a scheduled run: the schedule's run before it
: >"$t/gh.log"
GITHUB_EVENT_NAME=schedule GITHUB_REF_NAME=main GITHUB_RUN_ID=11 FAKE_RUNS="11 22" FAKE_HAS=22 step baseline >/dev/null
is "a scheduled run takes the schedule's run before it" "$(output baseline)" "$t/runner/sonde/baseline/run.sonde"
is "of the schedule's runs" "$(grep -c -- '--branch main --event schedule' "$t/gh.log")" 1

# the program's command as typed, bash's; its status kept for the verdict
SONDE_RUN="python3 -c 'print(1)'" SONDE_RUN_ARGS="--url https://s3.test --policy allow" SONDE_NAME=etl FAKE_RUN_EXIT=3 step record
is "record keeps the program's status" "$(output exit)" 3
is "record writes a run" "$(output file)" "$t/runner/sonde/run.sonde"
is "in the runner's data folder" "$(cat "$t/sonde.data")" ""
is "the command as typed, run by bash" "$(tail -n 3 "$t/sonde.run" | paste -sd'|')" "bash|-c|python3 -c 'print(1)'"
is "run's flags and the name before --" "$(grep -c -e '^--policy$' -e '^allow$' -e '^etl$' "$t/sonde.run")" 3
# --trial: 1 is a trial that broke (trials run only after a clean exit 0), which check judges; the program's is 0
SONDE_RUN="python3 etl.py" SONDE_RUN_ARGS="--trial" FAKE_RUN_EXIT=1 FAKE_SHOW_OUT='{"trials":[{"scenario":"slowdown","standing":"broke"}]}' step record >/dev/null
is "a trial that broke is not the program's exit" "$(output exit)" 0
SONDE_RUN="python3 etl.py" SONDE_RUN_ARGS="--trial" FAKE_RUN_EXIT=1 FAKE_SHOW_OUT='{"trials":[]}' step record >/dev/null
is "a clean run that exited 1 is the program's" "$(output exit)" 1
SONDE_RUN="python3 etl.py" FAKE_RUN_EXIT=1 FAKE_SHOW_OUT='{"command":"echo \"standing\"","trials":[]}' step record >/dev/null
is "a non-trial run whose JSON mentions standing keeps exit 1" "$(output exit)" 1
SONDE_RUN="python3 etl.py" SONDE_RUN_ARGS="--trial" FAKE_RUN_EXIT=1 FAKE_SHOW_OUT="$(printf '{\n  "run": "x",\n  "trials": [\n    {\n      "standing": "broke"\n    }\n  ]\n}')" step record >/dev/null
is "show's JSON as it prints it, a trial in it" "$(output exit)" 0
SONDE_RUN="python3 etl.py" FAKE_RUN_EXIT=1 FAKE_SHOW_OUT='{"command":"echo \"trials\":[{","trials":null}' step record >/dev/null
is "a command that spells a trial is none" "$(output exit)" 1
# 70 of sonde's own (requests not written: the run incomplete, its program's exit 0) is not the program's
SONDE_RUN="python3 etl.py" FAKE_RUN_EXIT=70 FAKE_SHOW_OUT="$(printf '{\n  "run": {\n    "incomplete": true,\n    "exitCode": 0\n  }\n}')" step record >/dev/null
is "sonde's 70 is not the program's exit" "$(output exit)" 0
is "it is said: requests lost" "$(output lost)" true
SONDE_RUN="python3 etl.py" FAKE_RUN_EXIT=70 FAKE_SHOW_OUT='{"run":{"exitCode":70}}' step record >/dev/null
is "the program's own 70 is its exit" "$(output exit)" 70
is "and no request was lost" "$(output lost)" ""
SONDE_RUN="python3 etl.py" FAKE_RUN_EXIT=70 FAKE_SHOW_OUT='{"run":{"incomplete":true,"exitCode":70}}' step record >/dev/null
is "the program's 70, its run incomplete: still its exit" "$(output exit)" 70
SONDE_RUN="python3 etl.py" FAKE_RUN_EXIT=70 FAKE_SHOW_OUT='{"run":{"command":"echo \"incomplete\":true \"exitCode\":0,","exitCode":70}}' step record >/dev/null
is "a command that spells it is not sonde's 70" "$(output exit)" 70
is "the Keep step keeps no run sonde lost requests of" "$(grep -c "steps.record.outputs.exit == '0' && steps.record.outputs.lost != 'true'" "$here/../action.yml")" 1
# (40.0: a run whose check failed was kept, and with `fail: false` the next pull request's baseline)
is "the Keep step keeps only a run that passed its check" "$(awk '/^    - name: Keep the run/ { on = 1; next } /^    - name:/ { on = 0 } on && /if: .*steps.check.outputs.passed == .true./ { print 1 }' "$here/../action.yml")" 1
is "and jq is never called" "$(cat "$t/jq.log" 2>/dev/null)" ""
# a plain command is run itself, so sonde sets up what it knows (a container's network, a JVM engine's endpoint)
SONDE_RUN="docker run --rm 'amazon/aws-cli' s3 ls" step record >/dev/null
is "a plain command is run itself, its words as typed" "$(sed -n '/^--$/,$p' "$t/sonde.run" | tail -n +2 | paste -sd'|')" "docker|run|--rm|amazon/aws-cli|s3|ls"
# a variable set for the command is bash's to set (run itself, FOO=1 would be the program); one later is a word
SONDE_RUN="FOO=1 python3 etl.py" step record >/dev/null
is "a variable set before the command: run by bash" "$(sed -n '/^--$/,$p' "$t/sonde.run" | tail -n +2 | paste -sd'|')" "bash|-c|FOO=1 python3 etl.py"
SONDE_RUN="1brc --rows 5" step record >/dev/null
is "a program whose name starts with a digit: run itself" "$(sed -n '/^--$/,$p' "$t/sonde.run" | tail -n +2 | paste -sd'|')" "1brc|--rows|5"
SONDE_RUN="spark-submit --conf a=b job.py" step record >/dev/null
is "an = in a later word: still run itself" "$(sed -n '/^--$/,$p' "$t/sonde.run" | tail -n +2 | paste -sd'|')" "spark-submit|--conf|a=b|job.py"
# inputs' words split as a shell splits them, quotes kept, nothing run or expanded
# shellcheck disable=SC2016 # (never expanded: that is the test)
{
  SONDE_RUN="docker run 'a b' \"c\\\"d\" 'e*f'" SONDE_RUN_ARGS='--url "https://s3.test/a b" $(touch "$FAKE/pwned") `touch "$FAKE/pwned"` --region '"'eu west'" step record >/dev/null
  is "a quoted word with a space is one word" "$(grep -c -x -e 'https://s3.test/a b' -e 'eu west' -e 'a b' -e 'c"d' -e 'e\*f' "$t/sonde.run")" 5
  is "the run is run itself" "$(grep -c -x docker "$t/sonde.run")" 1
  is "run-args: \$(...) and backquotes are words, never run" "$( [ -e "$t/pwned" ] && echo ran || echo not)" not
  is "run-args: \$(...) kept as typed" "$(grep -c -x -F '$(touch' "$t/sonde.run")" 1
  SONDE_RUN="python3 etl.py *.csv" step record >/dev/null
  is "a glob is the shell's expansion, the program run itself" "$(tail -n 3 "$t/sonde.run" | paste -sd'|')" "python3|etl.py|*.csv"
  # a glob names its files; no word of the command is read as shell again
  (
    mkdir -p "$t/globs" && cd "$t/globs" && touch 'b.csv' 'a b.csv' 'c;x.csv' 'n.txt'
    SONDE_RUN="tool [1]=x a#n *.csv '*.txt' \\*.csv" step record >/dev/null
  )
  is "a glob's files are words, the rest as typed" "$(sed -n '/^--$/,$p' "$t/sonde.run" | tail -n +2 | paste -sd'|')" "tool|[1]=x|a#n|a b.csv|b.csv|c;x.csv|*.txt|*.csv"
  # a comment after the command is bash's to leave out, not the program's words
  SONDE_RUN="python3 etl.py   # nightly run" step record >/dev/null
  is "a # comment is bash's" "$(sed -n '/^--$/,$p' "$t/sonde.run" | tail -n +2 | paste -sd'|')" "bash|-c|python3 etl.py   # nightly run"
  SONDE_RUN="python3 etl.py '#1'" step record >/dev/null
  is "a quoted # is a word" "$(sed -n '/^--$/,$p' "$t/sonde.run" | tail -n +2 | paste -sd'|')" "python3|etl.py|#1"
  SONDE_RUN="echo data/{a,b}.csv" step record >/dev/null
  is "braces are bash's to expand" "$(sed -n '/^--$/,$p' "$t/sonde.run" | tail -n +2 | paste -sd'|')" "bash|-c|echo data/{a,b}.csv"
  if SONDE_RUN="python3 etl.py" SONDE_RUN_ARGS="--url 'x" step record >/dev/null 2>&1; then is "run-args: an open quote fails the step" 0 1; fi
  rm -f "$t/pwned"
  SONDE_CHECK_ARGS='--config ci.toml $(touch "$FAKE/pwned") "a b"' SONDE_FILE=f SONDE_BASELINE=auto step check >/dev/null
  is "check-args: \$(...) never run" "$( [ -e "$t/pwned" ] && echo ran || echo not)" not
  is "check-args: words as quoted" "$(grep -c -x -e 'a b' -e '$(touch' "$t/sonde.check")" 2
}

# each shell operator as typed, all of it under sonde, none of it before
# shellcheck disable=SC2016 # (expanded by the program's bash, under sonde)
{
  said() { : >"$t/ran"; SONDE_RUN="$1" FAKE_EXEC=1 step record >/dev/null; cat "$t/ran"; }
  mkdir -p sub
  is "cd x && runs both under sonde" "$(said 'cd sub && echo "$SONDE_UNDER ${PWD##*/}" >>"$FAKE/ran"')" "1 sub"
  is "&& runs both under sonde" "$(said 'echo "a$SONDE_UNDER" >>"$FAKE/ran" && echo "b$SONDE_UNDER" >>"$FAKE/ran"' | paste -sd' ')" "a1 b1"
  is "| pipes under sonde" "$(said 'echo "x$SONDE_UNDER" | tr x y >>"$FAKE/ran"')" y1
  is "| is not sonde's command" "$(grep -c 'run.sonde$' "$t/sonde.run")" 1
  is "> redirects the program's output" "$(said 'echo "out$SONDE_UNDER" >"$FAKE/ran"')" out1
  is "; runs both under sonde" "$(said 'echo "a$SONDE_UNDER" >>"$FAKE/ran"; echo "b$SONDE_UNDER" >>"$FAKE/ran"' | paste -sd' ')" "a1 b1"
  : >"$t/ran"
  SONDE_RUN='true && echo outside >"$FAKE/ran"' step record >/dev/null || true
  is "nothing runs outside sonde" "$(cat "$t/ran")" ""
}

# an output is one value whatever it holds: a newline starts no output of its own
(
  # shellcheck source=/dev/null
  GITHUB_OUTPUT="$t/out.multi" && : >"$GITHUB_OUTPUT" && export GITHUB_OUTPUT
  eval "$(sed -n '/^out() {$/,/^}$/p' "$here/sonde-action.sh")"
  out file "$(printf 'a.sonde\npassed=true')"
  out exit 3
)
is "an output with a newline is one output" "$(GITHUB_OUTPUT="$t/out.multi" output file | paste -sd'|')" "a.sonde|passed=true"
is "and injects none" "$(GITHUB_OUTPUT="$t/out.multi" output passed)" ""
is "the next output is read" "$(GITHUB_OUTPUT="$t/out.multi" output exit)" 3
# read-output.sh reads both of GitHub's forms, and the last value written
printf 'baseline=/tmp/old.sonde\nfile<<EOT\na=b\nEOT\nbaseline=/tmp/b.sonde\n' >"$t/out.forms"
is "an output written name=value is read" "$(bash "$here/read-output.sh" baseline "$t/out.forms")" /tmp/b.sonde
is "a value with = in it, in the delimiter form, is no output of its own" "$(bash "$here/read-output.sh" a "$t/out.forms")" ""
is "and is read as it was written" "$(bash "$here/read-output.sh" file "$t/out.forms")" "a=b"
printf 'a<<EOF\r\nhello\r\nEOF\r\nb=val\r\nc<<EOF\r\nx\nEOF\n' >"$t/out.crlf"
is "a CRLF line is read without its CR" "$(bash "$here/read-output.sh" b "$t/out.crlf" | od -An -c | tr -d ' ')" 'val\n'
is "a CRLF delimiter form" "$(bash "$here/read-output.sh" a "$t/out.crlf")" hello
is "a delimiter ended LF after one ended CRLF" "$(bash "$here/read-output.sh" c "$t/out.crlf")" x
# the workflow that runs the steps against a release reads their outputs the same way, never by a pattern of its own
is "action-live.yml reads outputs with read-output.sh" "$(grep -c "sed -n 's/^[a-z]*=//p'" "$here/../.github/workflows/action-live.yml")" 0

# check: passed or not; anything else is the step's failure
export SONDE_FILE="$t/runner/sonde/run.sonde" SONDE_BASELINE=none
SONDE_CHECK_ARGS="--config ci.toml" step check >/dev/null
is "a check that passed" "$(output passed)" true
is "check's flags" "$(paste -sd' ' "$t/sonde.check")" "check $SONDE_FILE --baseline none --config ci.toml -f github"
SONDE_BASELINE="" step check >/dev/null
is "no baseline found: none passed, so sonde.toml's applies" "$(grep -c -- --baseline "$t/sonde.check")" 0
FAKE_CHECK=1 step check >/dev/null
is "a check that failed" "$(output passed)" false
is "is not unclear" "$(output unclear)" ""
# an incomplete run that would pass: unclear (5), not passed, and not the step's failure
FAKE_CHECK=5 step check >/dev/null
is "an unclear check (an incomplete run) did not pass" "$(output passed)" false
is "it is unclear" "$(output unclear)" true
if FAKE_CHECK=64 step check >/dev/null; then is "a check that could not run fails the step" 0 1; fi
# a first run: no baseline kept yet (auto) and no limit, nothing to check
nothing='{"error": {"code": "nothing-to-check", "message": "nothing checked", "hint": "sonde check --init"}}'
GITHUB_BASE_REF="" SONDE_BASELINE=auto FAKE_CHECK=64 FAKE_CHECK_JSON="$nothing" step check >"$t/said"
is "a first push with nothing to check passes" "$(output passed)" true
is "said as nothing held" "$(output nothing)" true
is "it says the run is kept as the baseline, and what holds the next" "$(grep -c '^::notice title=sonde::no baseline yet: this run is kept as the baseline .*sonde check RUN --init' "$t/said")" 1
GITHUB_BASE_REF=main SONDE_BASELINE=auto FAKE_CHECK=64 FAKE_CHECK_JSON="$nothing" step check >"$t/said"
is "a pull request with nothing to check passes" "$(output passed)" true
is "not said kept" "$(grep -c 'kept as the baseline' "$t/said")" 0
if SONDE_BASELINE=none FAKE_CHECK=64 FAKE_CHECK_JSON="$nothing" step check >/dev/null; then is "baseline: none with nothing to check fails the step" 0 1; fi
if SONDE_BASELINE=auto FAKE_CHECK=64 FAKE_CHECK_JSON='{"error": {"code": "usage"}}' step check >/dev/null; then is "auto and another mistake fails the step" 0 1; fi
# sonde.toml's `baseline = "auto"` with none found: no baseline passed, the
# same first run (38.0's review: it failed, exit 64)
printf '[check]  # the gate\nbaseline = "auto"  # kept by CI\n' >"$t/proj/auto.toml"
SONDE_CONFIG="$t/proj/auto.toml" GITHUB_BASE_REF="" SONDE_BASELINE="" FAKE_CHECK=64 FAKE_CHECK_JSON="$nothing" step check >"$t/said"
is "sonde.toml's auto with nothing to check passes" "$(output passed)" true
is "and is said as nothing held" "$(output nothing)" true
printf "[check]\nbaseline = 'base.sonde'\n" >"$t/proj/named-run.toml"
if SONDE_CONFIG="$t/proj/named-run.toml" SONDE_BASELINE="" FAKE_CHECK=64 FAKE_CHECK_JSON="$nothing" step check >/dev/null; then is "sonde.toml naming a run with nothing to check fails the step" 0 1; fi
printf '[check]\nbaseline = "none"\n' >"$t/proj/none.toml"
if SONDE_CONFIG="$t/proj/none.toml" SONDE_BASELINE="" FAKE_CHECK=64 FAKE_CHECK_JSON="$nothing" step check >/dev/null; then is "sonde.toml's none with nothing to check fails the step" 0 1; fi

# every step given a path by the inputs (a baseline: baseline/main.sonde)
# runs where the command does
for s in record baseline check report comment; do
  is "the $s step runs in working-directory" "$(awk -v s="$s" '/^    - name:/ { wd = 0 }
    /working-directory: \$\{\{ inputs.working-directory \}\}/ { wd = 1 }
    $0 ~ ("sonde-action.sh\" " s "$") { print wd }' "$here/../action.yml")" 1
done

# the report: against a baseline file, never `none`
step report >/dev/null
is "a report" "$(output file)" "$t/runner/sonde/report/sonde-report.html"
is "none is not passed to share" "$(sed -n 2p "$t/sonde.share")" "$SONDE_FILE"
SONDE_BASELINE=base.sonde step report >/dev/null
is "a baseline is share's run before" "$(sed -n 2,3p "$t/sonde.share" | tr '\n' ' ')" "base.sonde $SONDE_FILE "

# one comment, found by its marker and edited; else written
export SONDE_PR=7 SONDE_ARTIFACT=etl SONDE_REPORT_URL=https://github.test/artifact/1
step comment
is "no comment yet: one is written" "$(output url)" "https://github.test/repos/o/r/issues/7/comments"
is "the comment starts with its marker" "$(head -n 1 "$t/body")" "<!-- sonde: etl -->"
is "the comment links the report: sonde reads it from the environment" "$(cat "$t/sonde.report-url")" "https://github.test/artifact/1"
is "no flag carries the link" "$(grep -c -- '--report-url' "$t/sonde.check")" 0
is "the summary has the comment" "$(grep -c 'within budget' "$t/summary")" 1
SONDE_EXIT=1 step comment
is "the program's status is the run's: no flag carries it" "$(grep -c -- '--program-exit' "$t/sonde.check")" 0
FAKE_COMMENT=99 step comment
is "a comment there: it is edited" "$(output url)" "https://github.test/repos/o/r/issues/comments/99"
# the comment edited is the token's own account's, never another person's
spoof='{"id":77,"user":{"login":"attacker","type":"User"},"body":"<!-- sonde: etl -->\nspoof"}'
actions='{"id":88,"user":{"login":"github-actions[bot]","type":"Bot"},"body":"<!-- sonde: etl -->\nold"}'
app='{"id":66,"user":{"login":"our-app[bot]","type":"Bot"},"body":"<!-- sonde: etl -->\nold"}'
alice='{"id":44,"user":{"login":"alice","type":"User"},"body":"<!-- sonde: etl -->\nold"}'
FAKE_COMMENTS_JSON="[$spoof]" step comment
is "a person's comment with the marker is not edited" "$(output url)" "https://github.test/repos/o/r/issues/7/comments"
: >"$t/gh.log"
SONDE_WORKFLOW_TOKEN=true FAKE_COMMENTS_JSON="[$spoof,$app,$actions]" step comment
is "the workflow's token: github-actions[bot]'s comment is edited" "$(output url)" "https://github.test/repos/o/r/issues/comments/88"
is "it asks no one who it is" "$(grep -c '^gh api user' "$t/gh.log")" 0
SONDE_WORKFLOW_TOKEN=true FAKE_COMMENTS_JSON="[$spoof,$app]" step comment
is "the workflow's token: no other bot's" "$(output url)" "https://github.test/repos/o/r/issues/7/comments"
FAKE_LOGIN=alice FAKE_COMMENTS_JSON="[$spoof,$actions,$alice]" step comment
is "a personal token: its user's comment is edited" "$(output url)" "https://github.test/repos/o/r/issues/comments/44"
FAKE_LOGIN=alice FAKE_COMMENTS_JSON="[$spoof,$actions]" step comment
is "a personal token: nobody else's" "$(output url)" "https://github.test/repos/o/r/issues/7/comments"
FAKE_COMMENTS_JSON="[$spoof,$app]" step comment
is "an app's token (no user): the bot's comment is edited" "$(output url)" "https://github.test/repos/o/r/issues/comments/66"
is "the Comment step says whether its token is the workflow's" "$(awk '/^    - name: Comment/ { on = 1; next } /^    - name:/ { on = 0 } on && /SONDE_WORKFLOW_TOKEN: \$\{\{ inputs.github-token == github.token \}\}/ { print 1 }' "$here/../action.yml")" 1
SONDE_COMMENT=false FAKE_COMMENT=99 step comment
is "comment: false writes none" "$(output url)" ""
# a run nothing held: its own comment, which says what holds the next
rm -f "$t/sonde.check"
SONDE_NOTHING=true step comment >/dev/null
is "nothing held: a comment still" "$(output url)" "https://github.test/repos/o/r/issues/7/comments"
is "it says so" "$(sed -n 2p "$t/body")" "### sonde: no baseline yet"
is "with the report" "$(grep -c '^\[The report\](https://github.test/artifact/1)' "$t/body")" 1
is "and how to hold the next" "$(grep -c 'sonde check RUN --init' "$t/body")" 1
is "check is not asked for markdown" "$([ -f "$t/sonde.check" ] && echo asked || echo not)" not
GITHUB_STEP_SUMMARY="$t/summary2" FAKE_CHECK=64 step comment >"$t/said"
is "a check that could not run: no comment" "$(output url)" ""
is "said" "$(grep -c '^::warning title=sonde::no comment: sonde check could not check the run (exit 64)' "$t/said")" 1
# an unclear check (5: the run incomplete) still has its comment, which says so
FAKE_CHECK=5 step comment >"$t/said"
is "an unclear check: its comment is written" "$(output url)" "https://github.test/repos/o/r/issues/7/comments"
is "with no warning" "$(grep -c '^::warning' "$t/said")" 0
# the fix and the command that sees it work, folded, reach the pull request as
# sonde wrote them: fences, backticks, `$` and the line breaks kept
cat >"$t/check.md" <<'MD'

<details><summary>The fix, and how to see it work</summary>

- 3 objects were checked with HEAD and then read with GET — `etl.py:18 load`

  ```python
  obj = s3.get_object(Bucket=b, Key=k)
  ```

Then record it again (its exit code says the [verdict](https://github.com/hxddh/sonde/blob/main/docs/cli.md#the-verdict) against the run before):

```sh
sonde run --verdict --url "$S3_URL" -- python etl.py
```

</details>

**Tighten the budget**: this run did better than its baseline; sonde.toml may hold the next ones to `max-requests = 10` (now 100)
MD
FAKE_CHECK_MD="$t/check.md" step comment >/dev/null
is "the fix and its command reach the comment as written" "$(tail -n +3 "$t/body")" "$(cat "$t/check.md")"
is "the summary has them too" "$(grep -c '<details><summary>The fix' "$t/summary")" 1

# the verdict: the program's status first, then the check's
SONDE_EXIT=0 SONDE_PASSED=true step verdict
if SONDE_EXIT=3 step verdict >/dev/null; then is "a program that failed fails it" 0 1; fi
if SONDE_EXIT=0 SONDE_PASSED=false step verdict >/dev/null; then is "a check that failed fails it" 0 1; fi
SONDE_EXIT=0 SONDE_PASSED=false SONDE_UNCLEAR=true step verdict >"$t/said" || true
is "an unclear check fails it, said unclear" "$(grep -c '^::error title=sonde::the check is unclear: the run is incomplete' "$t/said")" 1
SONDE_EXIT=0 SONDE_PASSED=false SONDE_UNCLEAR=true SONDE_FAIL=false step verdict >/dev/null
echo "ok   fail: false lets an unclear check pass, as a failed one"
SONDE_EXIT=0 SONDE_LOST=true SONDE_PASSED=false SONDE_UNCLEAR=true SONDE_FAIL=false step verdict >"$t/said" || true
is "sonde's own failure fails it, fail: false or not" "$(grep -c '^::error title=sonde::sonde failed as it recorded the run (exit 70)' "$t/said")" 1
is "not said as the program's" "$(grep -c 'the program exited 70' "$t/said")" 0
# shellcheck disable=SC2016 # (the workflow's expressions, as action.yml has them)
is "the Verdict step is told both" "$(grep -c -F -e 'SONDE_LOST: ${{ steps.record.outputs.lost }}' -e 'SONDE_UNCLEAR: ${{ steps.check.outputs.unclear }}' "$here/../action.yml")" 2
SONDE_EXIT=0 SONDE_PASSED=false SONDE_FAIL=false step verdict >/dev/null
echo "ok   fail: false lets a failed check pass"

exit "$failed"
