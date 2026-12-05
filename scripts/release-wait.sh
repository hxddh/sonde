#!/usr/bin/env bash
# release.yml: waits for CI's run of the commit being released (ci.yml, on
# main: a push, the nightly or one by hand; never a pull request's) and
# writes its id as `run=` to $GITHUB_OUTPUT once it is green. Green is the
# run's decisive jobs: a run red only in jobs that inform on a platform
# (INFORMATIONAL: the macOS and Windows tours and their pictures, their UI
# tests, the timed jobs) is taken, and what they said is listed; every other
# job, a new one too, holds the release.
#
# A run is judged as soon as its decisive jobs have ended, not when the whole
# run has: the jobs of its latest attempt (a job re-run counts as re-run), taken
# once ci.yml's `decisive` job (which needs every decisive job) and every other
# decisive job listed so far ended green, while informational jobs may still
# run (said as running). A finished run is judged by every job it has.
#
# Fails when every such run finished and none is green for RELEASE_RERUN_MIN
# minutes (time for a failed job to be re-run: a flaky job need not cost the
# release), when none started within RELEASE_START_MIN minutes of the release,
# or once RELEASE_WAIT_MIN minutes have passed since the CI run started (its
# latest attempt: a re-run starts the count again).
#
#   REPO=o/r SHA=<commit> GH_TOKEN=... scripts/release-wait.sh
set -euo pipefail

: "${REPO:?}" "${SHA:?}"
wait_min="${RELEASE_WAIT_MIN:-120}"
start_min="${RELEASE_START_MIN:-15}"
rerun_min="${RELEASE_RERUN_MIN:-45}"
every="${RELEASE_POLL_S:-60}"
url="https://github.com/$REPO/actions/workflows/ci.yml"
# ci.yml's jobs (their names as a run lists them) that inform and do not hold a
# release: a tour's pictures on macOS and Windows (a scroll a point off, a
# runner's capacity), the app's tests there, and times a shared runner moves.
# Everything else holds it: every build, the unit tests of every system, lint,
# the Linux UI tests and tour, budgets (their memory is the same each run; their
# time is held only past several times what it takes), action, record and
# integration. (scripts/release-wait.test.sh holds ci.yml's `decisive` job to
# need every job this does not name.)
INFORMATIONAL='^(shots \((macos|windows), [^)]*\)|shots-check \((macos|windows)\)|ui \((macos|windows)\)|timed|ui-perf)$'
# decisive jobs that may be skipped on main by design (app-changed is a pull request's alone);
# any other decisive job skipped (a run cancelled before it began) holds the release
CONDITIONAL='^(app-changed)$'
# the job that ends once every decisive job has: a run still going is taken only once it is green
GATE='decisive'
started=$SECONDS
red_since=

while :; do
  # one line per run: id, status, conclusion, when its latest attempt started (seconds since 1970; "-" unknown)
  # (a failed call is asked again, as a run not yet started is)
  runs="$(gh api "repos/$REPO/actions/workflows/ci.yml/runs?head_sha=$SHA&per_page=50" --jq \
    '.workflow_runs[] | select((.event == "push" or .event == "schedule" or .event == "workflow_dispatch") and .head_branch == "main" and .head_repository.full_name == env.REPO) | "\(.id) \(.status) \(.conclusion) \((.run_started_at // .created_at // empty | fromdateiso8601) // "-")"')" ||
    { echo "::warning::GitHub's API did not answer; asking again"; runs="?"; }
  green="$(awk '$2 == "completed" && $3 == "success" { print $1; exit }' <<<"$runs")"
  # a run not green as a whole: green still once its decisive jobs are (the jobs of its latest attempt: a job
  # re-run green counts as green), whatever the informational ones said or still do
  told=
  holding=
  if [ -z "$green" ] && [ "$runs" != "?" ]; then
    while read -r -u 3 id status _; do
      [ -n "$id" ] || continue
      # (one line per job: its conclusion, or its status while it has none, then its name)
      jobs="$(gh api "repos/$REPO/actions/runs/$id/jobs?filter=latest&per_page=100" --paginate --jq \
        '.jobs[] | "\(if .status == "completed" then .conclusion else .status end) \(.name)"')" || continue
      [ -n "$jobs" ] || continue
      held=
      going=
      gate=
      while read -r c name; do
        [ -n "$name" ] || continue
        [[ "$name" =~ $INFORMATIONAL ]] && continue
        case "$c" in
          success) [ "$name" != "$GATE" ] || gate=1 ;;
          queued | in_progress | waiting | pending | requested) going+="$name"$'\n' ;;
          skipped) [[ "$name" =~ $CONDITIONAL ]] || held+="$name: $c"$'\n' ;;
          *) held+="$name: $c"$'\n' ;;
        esac
      done <<<"$jobs"
      [ -z "$held" ] || while read -r h; do [ -z "$h" ] || holding+="  run $id: $h"$'\n'; done <<<"$held"
      # finished: every job it has; still going: its gate and every decisive job listed so far
      if [ -z "$held" ] && [ -z "$going" ] && { [ "$status" = completed ] || [ -n "$gate" ]; }; then
        green=$id
        told="$(while read -r c name; do
          if [[ "$name" =~ $INFORMATIONAL ]] && [ "$c" != success ] && [ "$c" != skipped ]; then
            case "$c" in
              queued | in_progress | waiting | pending | requested) echo "$name: running" ;;
              *) echo "$name: $c" ;;
            esac
          fi
        done <<<"$jobs")"
        break
      fi
    done 3<<<"$runs"
  fi
  if [ -n "$green" ]; then
    echo "CI's run of $SHA is green: https://github.com/$REPO/actions/runs/$green"
    echo "run=$green" >>"${GITHUB_OUTPUT:-/dev/null}"
    echo "- built and checked by https://github.com/$REPO/actions/runs/$green" >>"${GITHUB_STEP_SUMMARY:-/dev/null}"
    if [ -n "$told" ]; then
      # said, not held: what the informational jobs found (or are still at) is the next change's to look at
      while read -r line; do
        echo "::warning title=Informational job::$line (it does not hold a release)"
        echo "  - informational, not green: $line" >>"${GITHUB_STEP_SUMMARY:-/dev/null}"
      done <<<"$told"
    fi
    exit 0
  fi
  waited=$(((SECONDS - started) / 60))
  # the wait is the CI run's: counted from the start of the newest run's latest attempt (the release's own start
  # when the API did not say it)
  now=$(date +%s)
  since="$(awk '$4 ~ /^[0-9]+$/ && $4 > m { m = $4 } END { print m + 0 }' <<<"$runs" 2>/dev/null || echo 0)"
  if [ "$since" -gt 0 ]; then age=$(((now - since) / 60)); else age=$waited; fi
  if [ "$runs" = "?" ]; then
    :
  elif [ -z "$runs" ]; then
    if [ "$waited" -ge "$start_min" ]; then
      echo "::error title=No CI run::no CI run of $SHA on main after $start_min minutes: release a commit on main, or run CI on it by hand ($url)"
      exit 1
    fi
    echo "no CI run of $SHA yet ($waited min)"
  elif ! awk '$2 != "completed" { found = 1 } END { exit !found }' <<<"$runs"; then
    red_since="${red_since:-$SECONDS}"
    red=$(((SECONDS - red_since) / 60))
    # (finished red: said as red, though the whole wait is up too)
    if [ "$red" -ge "$rerun_min" ] || [ "$age" -ge "$wait_min" ]; then
      echo "::error title=CI failed::CI's run of $SHA finished and is not green, and was not re-run green within $rerun_min minutes; nothing is released (fix it, or re-run it and release again):"
      awk -v r="https://github.com/$REPO/actions/runs/" '{ print "  " r $1 " " $3 }' <<<"$runs"
      [ -z "$holding" ] || printf 'the jobs that hold it:\n%s' "$holding"
      exit 1
    fi
    echo "CI's run of $SHA finished and is not green ($red min): waiting up to $rerun_min minutes for a re-run of its failed jobs: $(awk -v r="https://github.com/$REPO/actions/runs/" '{ print r $1 }' <<<"$runs" | paste -sd' ')"
  else
    red_since=
    echo "CI's run of $SHA is running ($age min since it started): $(awk '$2 != "completed" { print $1 }' <<<"$runs" | paste -sd' ')"
    [ -z "$holding" ] || printf 'red so far (a re-run may yet turn them):\n%s' "$holding"
  fi
  if [ -z "$red_since" ] && [ "$age" -ge "$wait_min" ]; then
    echo "::error title=CI too slow::CI's run of $SHA did not reach green within $wait_min minutes of its start; release again once it is green"
    exit 1
  fi
  sleep "$every"
done
