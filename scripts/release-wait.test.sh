#!/usr/bin/env bash
# scripts/release-wait.sh against a stand-in gh that answers, call by call,
# with the CI runs of a commit: what the release waits for, takes or refuses.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
t="$(mktemp -d)"
trap 'rm -rf "$t"' EXIT
mkdir -p "$t/bin"
# each call answers with the next line of $FAKE/answers (the last again when
# they run out): runs as "id status conclusion", ";" between runs; a run's jobs
# (its latest attempt's, asked of every run not green as a whole, finished or
# not) as "conclusion name" ("in_progress name", "queued name" for one not
# ended), ";" between jobs; "-" none; "!" the API failing; "{...}" the API's
# JSON, through the script's own filter. The decisive jobs are ci.yml's own
# (scripts/decisive-jobs.py): lint, unit (…), build / …, ui (linux, …), decisive…
cat >"$t/bin/gh" <<'EOF'
#!/usr/bin/env bash
n=$(cat "$FAKE/n" 2>/dev/null || echo 0)
echo $((n + 1)) >"$FAKE/n"
line=$(sed -n "$((n + 1))p" "$FAKE/answers")
[ -n "$line" ] || line=$(tail -n 1 "$FAKE/answers")
case "$line" in
  "!") exit 1 ;;
  -) exit 0 ;;
  "{"*) while [ "$1" != --jq ]; do shift; done; jq -r "$2" <<<"$line" ;;
  *) tr ';' '\n' <<<"$line" ;;
esac
EOF
chmod +x "$t/bin/gh"

failed=0
# waits, with the answers given, for at most a second of polls; "exit, calls, run"
waits() {
  rm -f "$t/n" "$t/out"
  printf '%s\n' "$@" >"$t/answers"
  local status=0
  FAKE="$t" PATH="$t/bin:$PATH" REPO=o/r SHA=abc RELEASE_POLL_S=0 RELEASE_START_MIN="${START:-0}" \
    RELEASE_WAIT_MIN="${WAIT:-60}" GITHUB_OUTPUT="$t/out" GITHUB_STEP_SUMMARY=/dev/null \
    timeout 10 bash "$here/release-wait.sh" >"$t/said" 2>&1 || status=$?
  echo "$status $(cat "$t/n") $(sed -n 's/^run=//p' "$t/out" 2>/dev/null)"
}
is() {
  if [ "$2" != "$3" ]; then
    echo "FAIL $1: got [$2], want [$3]" >&2
    sed 's/^/     /' "$t/said" >&2
    failed=1
  else echo "ok   $1"; fi
}

if ! python3 -c "import yaml" 2>/dev/null; then
  echo "FAIL release-wait.sh reads ci.yml with PyYAML: pip install pyyaml" >&2
  exit 1
fi

# ---- what is taken
is "a green run is taken at once" "$(waits "5 completed success")" "0 1 5"
is "a green run among failed ones is taken" "$(waits "5 completed failure;4 completed success")" "0 1 4"
is "a running one is waited for, through an API that fails once" \
  "$(waits "5 queued null" - "5 in_progress null" "in_progress lint" "!" "5 completed success")" "0 6 5"
# red only where jobs inform: taken, and what they said is said
told="success lint;success ui (linux, desktop);failure shots (linux);failure shots (macos, 1);cancelled shots (windows, 2)"
told+=";failure advisories;failure ui (windows);failure java (nightly);skipped minio (nightly);success build / macos-aarch64;success decisive"
is "a run red only in informational jobs is taken" "$(waits "5 completed failure" "$told")" "0 2 5"
is "it says each, as not holding it" "$(grep -c 'title=Informational job::.*: \(failure\|cancelled\) (it does not hold a release)' "$t/said")" 6
early="success lint;success unit (macos-26);success decisive;in_progress ui (windows);queued shots (linux);failure java (nightly)"
is "decisive jobs green, informational ones still running: taken" "$(waits "5 in_progress null" "$early")" "0 2 5"
is "it says the running ones as running" "$(grep -c -e 'ui (windows): running (it does not hold' -e 'shots (linux): running (it does not hold' "$t/said")" 2
is "and the red one as red" "$(grep -c 'java (nightly): failure (it does not hold' "$t/said")" 1
is "a decisive job still running is waited for" \
  "$(waits "5 in_progress null" "success lint;in_progress unit (macos-26);in_progress ui (windows)" "5 in_progress null" "success lint;success unit (macos-26);success decisive;in_progress ui (windows)")" "0 4 5"
is "decisive jobs green before the decisive job is: waited for (a job not yet listed may hold it)" \
  "$(waits "5 in_progress null" "success lint;in_progress ui (windows)" "5 completed success")" "0 3 5"
is "a red run beside one still going: the other waited for, and taken" \
  "$(waits "5 completed failure;6 in_progress null" "failure lint" "in_progress lint" "5 completed failure;6 completed success")" "0 4 6"
is "it says the refused one meanwhile" "$(grep -c 'run 5: lint: failure' "$t/said")" 1

# ---- what is refused, at once
red="failure lint;success build / linux-x86_64;failure shots (macos, 1);failure decisive"
is "a decisive job red in a finished run: refused at once" "$(waits "5 completed failure" "$red")" "1 2 "
is "it names the decisive jobs, in one line" "$(grep -c 'title=CI failed::.*lint: failure; decisive: failure' "$t/said")" 1
is "and not the informational one" "$(grep -c 'shots (macos, 1)' "$t/said")" 0
is "a decisive job red while the run still goes: refused at once" \
  "$(WAIT=60 waits "5 in_progress null" "failure unit (windows-latest);in_progress ui (macos);in_progress integration (ceph ceph21 rustfs)")" "1 2 "
is "it names it" "$(grep -c 'run 5: unit (windows-latest): failure' "$t/said")" 1
is "a decisive job skipped (a run cancelled before it began) is red" \
  "$(waits "5 completed cancelled" "success lint;skipped ui (linux, layout viewer);skipped minio (nightly)")" "1 2 "
is "it names the decisive one only" "$(grep -c -e 'run 5: ui (linux, layout viewer): skipped' -e 'minio' "$t/said")" 1
is "a cancelled build is red" "$(waits "5 in_progress null" "cancelled build / macos-aarch64")" "1 2 "
is "a finished run whose gate did not end green is red" "$(waits "5 completed failure" "success lint;success ui (linux, desktop)")" "1 2 "
is "it says so" "$(grep -c 'run 5: decisive: did not end green' "$t/said")" 1
is "every run red: refused, each named" "$(waits "5 completed failure;4 completed cancelled" "failure lint" "cancelled unit (macos-26)")" "1 3 "
is "both" "$(grep -c -e 'run 5: lint: failure' -e 'run 4: unit (macos-26): cancelled' "$t/said")" 2

# ---- what is waited for, and how long
is "a run whose jobs the API did not list is waited for, to the bound" "$(WAIT=0 waits "5 completed failure" "!")" "1 2 "
is "no run of the commit: refused" "$(waits -)" "1 1 "
is "it says how to make one" "$(grep -c 'run CI on it by hand' "$t/said")" 1
is "a run that starts late is waited for" "$(START=1 waits - - "6 completed success")" "0 3 6"
is "decisive jobs at work past the bound: refused" "$(WAIT=0 waits "5 in_progress null" "in_progress lint")" "1 2 "
is "it says it was too slow" "$(grep -c 'title=CI too slow' "$t/said")" 1
# a run as the API says it: id, event, branch
run() { echo "{\"id\":$1,\"status\":\"completed\",\"conclusion\":\"success\",\"event\":\"$2\",\"head_branch\":\"$3\",\"head_repository\":{\"full_name\":\"o/r\"}}"; }
is "a run by hand on main is taken" "$(waits "{\"workflow_runs\":[$(run 7 workflow_dispatch main)]}")" "0 1 7"
is "a run by hand of the commit on another branch is not" \
  "$(waits "{\"workflow_runs\":[$(run 7 workflow_dispatch topic)]}")" "1 1 "
is "a pull request's run is not" "$(waits "{\"workflow_runs\":[$(run 7 pull_request main)]}")" "1 1 "
# (its decisive build is Linux x86_64 alone: the rest a release ships is its informing build-rest's)
is "the nightly's run is not" "$(waits "{\"workflow_runs\":[$(run 7 schedule main)]}")" "1 1 "

# ---- the decisive set: ci.yml's `decisive` job's needs, read (scripts/decisive-jobs.py), and nothing else
said="$(python3 - "$here/decisive-jobs.py" "$here/../.github/workflows/ci.yml" <<'PY'
import importlib.util, itertools, re, sys, yaml
spec = importlib.util.spec_from_file_location("d", sys.argv[1]); d = importlib.util.module_from_spec(spec); spec.loader.exec_module(d)
from pathlib import Path
path = Path(sys.argv[2])
jobs = yaml.safe_load(path.read_text())["jobs"]
pats = dict(d.decisive(path))
def names(key, job):
    """The names a run gives the job (each row of its matrix), as far as they are known."""
    name = str(job.get("name", key))
    m = (job.get("strategy") or {}).get("matrix") or {}
    if isinstance(m, str) or not m:
        return [name.replace("${{ matrix.", "${{")] if "${{" not in name else []
    rows = m.get("include") or [dict(zip(m, v)) for v in itertools.product(*[x if isinstance(x, list) else [x] for x in m.values()])]
    if "${{" not in name:
        return [f"{name} ({', '.join(str(v) for v in r.values())})" for r in rows]
    return [re.sub(r"\$\{\{\s*matrix\.(\w+)\s*\}\}", lambda x: str(r[x.group(1)]), name) for r in rows]
def runs(key, job):
    return [f"{n} / x" for n in names(key, job)] if "uses" in job else names(key, job)
def match(n):
    return [k for k, p in pats.items() if re.search(p.replace("\\ ", " "), n)]
bad = []
for key, job in jobs.items():
    for n in runs(key, job):
        hit = match(n)
        if key in pats and hit != [key] and key not in hit:
            bad.append(f"{key}'s run {n!r} is not matched as {key}")
        if key not in pats and hit:
            bad.append(f"{key} informs, and its run {n!r} reads as decisive {hit} (give it another name)")
want = {"lint": "lint", "unit (ubuntu-24.04)": "unit", "unit (windows-2025)": "unit-desktops", "macos (unit, ui)": "macos", "build / linux-x86_64": "build",
        "timed": "timed", "ui-perf": "ui-perf", "ui (linux, desktop)": "ui", "ui (linux, screens run)": "ui", "ui (linux, layout viewer)": "ui", "integration (ceph ceph21 rustfs)": "integration", "viewer": "viewer", "decisive": "decisive"}
for n, k in want.items():
    if k not in match(n):
        bad.append(f"{n!r} does not read as decisive {k}")
for n in ["ui (windows)", "shots (linux)", "advisories", "java (nightly)", "minio (nightly)", "shots (macos)", "build (nightly) / macos-app"]:
    if match(n):
        bad.append(f"{n!r} reads as decisive {match(n)}")
print("\n".join(bad) or "ok")
PY
)"
is "ci.yml's decisive jobs are read from its decisive job's needs, and no other job reads as one" "$said" "ok"
# release-wait.sh and the docs name no decisive job of their own
is "release-wait.sh keeps no list of jobs" "$(grep -cE "^(INFORMATIONAL|CONDITIONAL)=" "$here/release-wait.sh")" 0

exit "$failed"
