#!/usr/bin/env bash
# release.yml: a release is a promotion of what CI already checked. It looks up
# CI's run of the commit being released (ci.yml, on main: a push, the nightly
# or one by hand; never a pull request's, which builds Linux alone) and writes
# its id as `run=` to $GITHUB_OUTPUT once its decisive jobs are green.
#
# Decisive is said once: the `needs` of ci.yml's `decisive` job, and that job
# (scripts/decisive-jobs.py reads them). Every other job informs: what it said
# is listed, never waited for, never held against the release.
#
# - a run whose `decisive` job is green: taken at once, finished or not;
# - a decisive job red (failed, cancelled, timed out, skipped) in a run: that
#   run is refused at once, its red decisive jobs named; the release fails
#   once every run of the commit is refused (re-run the jobs, then release
#   again: a re-run does not need the release to wait for it);
# - decisive jobs still at work: waited for, RELEASE_WAIT_MIN minutes (60) at
#   most from the release's start; none started within RELEASE_START_MIN (15):
#   refused.
#
#   REPO=o/r SHA=<commit> GH_TOKEN=... scripts/release-wait.sh
set -euo pipefail

: "${REPO:?}" "${SHA:?}"
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
wait_min="${RELEASE_WAIT_MIN:-60}"
start_min="${RELEASE_START_MIN:-15}"
every="${RELEASE_POLL_S:-60}"
url="https://github.com/$REPO/actions/workflows/ci.yml"
# the job that ends once every decisive job has, green only when each is
GATE='decisive'
# one regex per decisive job: the names a run gives it
mapfile -t DECISIVE < <(python3 "$here/decisive-jobs.py" "${CI_YML:-$here/../.github/workflows/ci.yml}" | cut -f2)
[ "${#DECISIVE[@]}" -gt 0 ] || { echo "::error::no decisive jobs read from ci.yml"; exit 1; }
decisive() {
  local p
  for p in "${DECISIVE[@]}"; do [[ "$1" =~ $p ]] && return 0; done
  return 1
}
started=$SECONDS

while :; do
  waited=$(((SECONDS - started) / 60))
  # one line per run: id, status, conclusion (a failed call is asked again, as a run not yet started is)
  runs="$(gh api "repos/$REPO/actions/workflows/ci.yml/runs?head_sha=$SHA&per_page=50" --jq \
    '.workflow_runs[] | select((.event == "push" or .event == "schedule" or .event == "workflow_dispatch") and .head_branch == "main" and .head_repository.full_name == env.REPO) | "\(.id) \(.status) \(.conclusion)"')" ||
    { echo "::warning::GitHub's API did not answer; asking again"; runs="?"; }
  green=
  told=
  refused=0
  holding=
  going=
  if [ "$runs" != "?" ] && [ -n "$runs" ]; then
    green="$(awk '$2 == "completed" && $3 == "success" { print $1; exit }' <<<"$runs")"
    total=0
    while [ -z "$green" ] && read -r -u 3 id status _; do
      [ -n "$id" ] || continue
      total=$((total + 1))
      # the jobs of its latest attempt (a job re-run counts as re-run): one line each, its conclusion (its status
      # while it has none), then its name
      jobs="$(gh api "repos/$REPO/actions/runs/$id/jobs?filter=latest&per_page=100" --paginate --jq \
        '.jobs[] | "\(if .status == "completed" then .conclusion else .status end) \(.name)"')" || jobs=
      if [ -z "$jobs" ]; then
        going+="  run $id: its jobs not listed yet"$'\n'
        continue
      fi
      red=
      gate=
      at_work=
      while read -r c name; do
        if [ -z "$name" ] || ! decisive "$name"; then continue; fi
        case "$c" in
          success) [ "$name" != "$GATE" ] || gate=1 ;;
          queued | in_progress | waiting | pending | requested) at_work+="$name, " ;;
          *) red+="  run $id: $name: $c"$'\n' ;;
        esac
      done <<<"$jobs"
      # a finished run whose gate never ran or never went green is red, whatever else it lists
      if [ -z "$red" ] && [ -z "$gate" ] && [ "$status" = completed ]; then
        red+="  run $id: $GATE: did not end green"$'\n'
      fi
      if [ -n "$red" ]; then
        refused=$((refused + 1))
        holding+="$red"
      elif [ -n "$gate" ]; then
        green=$id
        told="$(while read -r c name; do
          if ! decisive "$name" && [ "$c" != success ] && [ "$c" != skipped ]; then
            case "$c" in
              queued | in_progress | waiting | pending | requested) echo "$name: running" ;;
              *) echo "$name: $c" ;;
            esac
          fi
        done <<<"$jobs")"
      else
        going+="  run $id: ${at_work:-the decisive jobs not listed yet, }"$'\n'
      fi
    done 3<<<"$runs"
  fi
  if [ -n "$green" ]; then
    echo "CI's run of $SHA has its decisive jobs green: https://github.com/$REPO/actions/runs/$green"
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
  if [ "$runs" = "?" ]; then
    :
  elif [ -z "$runs" ]; then
    if [ "$waited" -ge "$start_min" ]; then
      echo "::error title=No CI run::no CI run of $SHA on main after $start_min minutes: release a commit on main, or run CI on it by hand ($url)"
      exit 1
    fi
    echo "no CI run of $SHA yet ($waited min)"
  elif [ "$refused" -gt 0 ] && [ "$refused" -eq "$total" ]; then
    # (one line, the jobs named: what the release page and the log say first)
    names="$(sed -n 's/^  run [0-9]*: //p' <<<"$holding" | paste -sd ';' - | sed 's/;/; /g')"
    echo "::error title=CI failed::decisive jobs of CI's run of $SHA are not green: $names. Nothing is released: re-run them (or fix them on main), then release again"
    printf 'the decisive jobs that hold it:\n%s' "$holding"
    awk -v r="https://github.com/$REPO/actions/runs/" '{ print "  " r $1 }' <<<"$runs"
    exit 1
  else
    echo "CI's run of $SHA: decisive jobs at work ($waited of $wait_min min):"
    printf '%s' "$going"
    [ -z "$holding" ] || printf 'refused (another run of the commit may yet be green):\n%s' "$holding"
  fi
  if [ "$waited" -ge "$wait_min" ]; then
    echo "::error title=CI too slow::the decisive jobs of CI's run of $SHA did not end within $wait_min minutes; release again once they are green ($url)"
    exit 1
  fi
  sleep "$every"
done
