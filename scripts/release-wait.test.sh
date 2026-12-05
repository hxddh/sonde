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
# JSON, through the script's own filter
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
    RELEASE_RERUN_MIN="${RERUN:-0}" \
    RELEASE_WAIT_MIN="${WAIT:-120}" GITHUB_OUTPUT="$t/out" GITHUB_STEP_SUMMARY=/dev/null \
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

is "a green run is taken at once" "$(waits "5 completed success")" "0 1 5"
is "a running one is waited for, through an API that fails once" \
  "$(waits "5 queued null" - "5 in_progress null" "in_progress lint" "!" "5 completed success")" "0 6 5"
is "a green run among failed ones is taken" "$(waits "5 completed failure;4 completed success")" "0 1 4"
red="failure lint;success build / linux-x86_64"
is "every run finished, none green: refused" \
  "$(waits "5 completed failure;4 completed cancelled" "$red" "cancelled unit (macos-26)")" "1 3 "
is "it says which" "$(grep -c 'actions/runs/5 failure' "$t/said")" 1
is "and the jobs that hold it" "$(grep -c -e 'run 5: lint: failure' -e 'run 4: unit (macos-26): cancelled' "$t/said")" 2
is "a failed run re-run green is taken" \
  "$(RERUN=1 waits "5 completed failure" "$red" "5 in_progress null" "in_progress lint;success build / linux-x86_64" "5 completed success")" "0 5 5"
is "it says it waits for the re-run" "$(grep -c 'waiting up to 1 minutes for a re-run' "$t/said")" 1
is "a red run at the end of the wait is said as red" "$(RERUN=1 WAIT=0 waits "5 completed failure" "$red")" "1 2 "
is "it says it failed" "$(grep -c 'title=CI failed' "$t/said")" 1
# red only where a platform informs: taken, and what they said is said
told="success lint;success ui (linux);success shots-check (linux);failure shots (macos, 1);cancelled shots (windows, 2)"
told+=";failure shots-check (macos);failure ui (windows);failure timed;skipped ui-perf;success build / macos-aarch64"
is "a run red only in informational jobs is taken" "$(waits "5 completed failure" "$told")" "0 2 5"
is "it says each, as not holding it" "$(grep -c 'title=Informational job::.*: \(failure\|cancelled\) (it does not hold a release)' "$t/said")" 5
is "a decisive job red beside them holds it" \
  "$(waits "5 completed failure" "failure shots-check (linux);failure shots (macos, 1)")" "1 2 "
is "it names the decisive one only" "$(grep -c -e 'shots-check (linux): failure' -e 'shots (macos, 1): failure' "$t/said")" 1
is "the Linux UI tests and a new job hold it" \
  "$(waits "5 completed failure" "failure ui (linux);cancelled a new job")" "1 2 "
is "it names both" "$(grep -c -e 'run 5: ui (linux): failure' -e 'run 5: a new job: cancelled' "$t/said")" 2
is "a decisive job skipped (a run cancelled before it began) holds it" \
  "$(waits "5 completed cancelled" "success lint;skipped shots-check (linux);skipped app-changed")" "1 2 "
is "it names the skipped one only" "$(grep -c -e 'shots-check (linux): skipped' -e 'app-changed: skipped' "$t/said")" 1
is "a pull request's job skipped on main does not" \
  "$(waits "5 completed failure" "success lint;skipped app-changed;failure ui (macos)")" "0 2 5"
is "a decisive job re-run green is taken" \
  "$(RERUN=1 waits "5 completed failure" "failure unit (macos-26)" "5 in_progress null" "in_progress unit (macos-26);failure shots (macos, 2)" "5 completed failure" "success unit (macos-26);failure shots (macos, 2)")" "0 6 5"
is "a run whose jobs the API did not list is not taken" "$(waits "5 completed failure" "!")" "1 2 "
is "no run of the commit: refused" "$(waits -)" "1 1 "
is "it says how to make one" "$(grep -c 'run CI on it by hand' "$t/said")" 1
is "a run that starts late is waited for" "$(START=1 waits - - "6 completed success")" "0 3 6"
is "a run past the bound: refused" "$(WAIT=0 waits "5 in_progress null" "in_progress lint")" "1 2 "
is "it says it was too slow" "$(grep -c 'title=CI too slow' "$t/said")" 1
# a run as the API says it: id, event, branch[, status, conclusion, when its latest attempt started]
run() { echo "{\"id\":$1,\"status\":\"${4:-completed}\",\"conclusion\":${5:-\"success\"},\"event\":\"$2\",\"head_branch\":\"$3\",\"run_started_at\":\"${6:-2026-12-05T10:00:00Z}\",\"head_repository\":{\"full_name\":\"o/r\"}}"; }
is "a run by hand on main is taken" "$(waits "{\"workflow_runs\":[$(run 7 workflow_dispatch main)]}")" "0 1 7"
is "a run by hand of the commit on another branch is not" \
  "$(waits "{\"workflow_runs\":[$(run 7 workflow_dispatch topic)]}")" "1 1 "

# judged once the decisive jobs have ended, while informational ones still run
early="success lint;success unit (macos-26);success decisive;in_progress ui (windows);queued shots (macos, 1);failure shots-check (windows)"
is "decisive jobs green, informational ones still running: taken" "$(waits "5 in_progress null" "$early")" "0 2 5"
is "it says the running ones as running" "$(grep -c -e 'ui (windows): running (it does not hold' -e 'shots (macos, 1): running (it does not hold' "$t/said")" 2
is "and the red one as red" "$(grep -c 'shots-check (windows): failure (it does not hold' "$t/said")" 1
is "a decisive job still running is waited for" \
  "$(waits "5 in_progress null" "success lint;in_progress unit (macos-26);in_progress ui (windows)" "5 in_progress null" "success lint;success unit (macos-26);success decisive;in_progress ui (windows)")" "0 4 5"
is "decisive jobs listed green before the decisive job ended: waited for (a job not yet listed may hold it)" \
  "$(waits "5 in_progress null" "success lint;in_progress ui (windows)" "5 completed success")" "0 3 5"
is "a decisive job failed and re-run, the re-run running: waited for" \
  "$(waits "5 in_progress null" "queued lint;success unit (macos-26);failure ui (macos)" "5 in_progress null" "success lint;success unit (macos-26);success decisive;in_progress ui (macos)")" "0 4 5"
is "a decisive job red while the run still goes: waited for, not refused" \
  "$(waits "5 in_progress null" "failure lint;in_progress ui (macos)" "5 completed failure" "success lint;failure ui (macos)")" "0 4 5"
is "it says what is red so far" "$(grep -c 'run 5: lint: failure' "$t/said")" 1
is "the decisive job red holds a run still going" \
  "$(WAIT=0 waits "5 in_progress null" "success lint;failure decisive;in_progress ui (macos)")" "1 2 "
# the wait is the CI run's, from its start: a run that started long ago is past it at once
is "a run started past the wait: refused at once" \
  "$(waits "{\"workflow_runs\":[$(run 7 push main in_progress null 2000-01-01T00:00:00Z)]}" "in_progress lint")" "1 2 "
is "a run started now is waited for" \
  "$(waits "{\"workflow_runs\":[$(run 7 push main in_progress null "$(date -u +%Y-%m-%dT%H:%M:%SZ)")]}" "in_progress lint" "5 completed success")" "0 3 5"

# ci.yml's decisive job needs every job release-wait.sh does not call informational, and only those
if python3 -c "import yaml" 2>/dev/null; then
  informational="$(sed -n "s/^INFORMATIONAL='\(.*\)'$/\1/p" "$here/release-wait.sh")"
  gate="$(INFORMATIONAL="$informational" python3 - "$here/../.github/workflows/ci.yml" <<'PY'
import itertools, os, re, sys, yaml
jobs = yaml.safe_load(open(sys.argv[1]))["jobs"]
inf = re.compile(os.environ["INFORMATIONAL"])
def names(key, job):
    name = job.get("name", key)
    m = (job.get("strategy") or {}).get("matrix") or {}
    if isinstance(m, str) or "${{" not in name:
        return [name]
    rows = m.get("include") or [dict(zip(m, v)) for v in itertools.product(*[x if isinstance(x, list) else [x] for x in m.values()])]
    if isinstance(rows, str):
        sys.exit(f"{key}: a matrix ci.yml's check cannot read (a job's names must be known to tell it decisive)")
    return [re.sub(r"\$\{\{\s*matrix\.(\w+)\s*\}\}", lambda x: str(r[x.group(1)]), name) for r in rows]
want, bad = set(), []
for key, job in jobs.items():
    if key == "decisive":
        continue
    told = [inf.match(n) is not None for n in names(key, job)]
    if any(told) and not all(told):
        bad.append(f"{key}: some of its jobs inform and some hold a release: split it")
    if not all(told):
        want.add(key)
needs = jobs.get("decisive", {}).get("needs", [])
have = set([needs] if isinstance(needs, str) else needs)
bad += [f"decisive does not need {k}" for k in sorted(want - have)]
bad += [f"decisive needs {k}, which informs" for k in sorted(have - want)]
print("\n".join(bad) or "ok")
PY
)"
  is "ci.yml's decisive job needs every decisive job, and only those" "$gate" "ok"
else
  echo "skip ci.yml's decisive job (no PyYAML)"
fi

exit "$failed"
