#!/usr/bin/env bash
# What a scheduled run came to, told where it is read (.github/workflows/ci-rerun.yml): red, an issue of its workflow
# ("CI, by schedule: red") opened with each job that failed, or one line more on it if it is open; green, the issue
# closed. A red nobody was told of stood for five nights (2026-12-22 to 26).
# A run whose only jobs not green are ones GitHub gave no machine says nothing of the code (2026-12-27, #126): no
# issue is opened for it, and an open one is told that the night did not say.
#
#   REPO=owner/name RUN=id NAME=CI CONCLUSION=failure URL=… scripts/nightly-word.sh
#
# GH: the gh to call (the tests' own).
set -euo pipefail
gh="${GH:-gh}"
title="$NAME, by schedule: red"
open=$("$gh" api "repos/$REPO/issues?state=open&creator=github-actions%5Bbot%5D&per_page=100" \
  --jq "[.[] | select(.title == \"$title\" and .pull_request == null) | .number][0] // empty")
case "$CONCLUSION" in
  success)
    if [ -n "$open" ]; then
      "$gh" api -X POST "repos/$REPO/issues/$open/comments" -f body="Green again: $URL" > /dev/null
      "$gh" api -X PATCH "repos/$REPO/issues/$open" -f state=closed > /dev/null
      echo "closed #$open"
    else
      echo "green, and nothing open"
    fi
    exit
    ;;
  # (given up for a newer one, or never to run: says nothing of the code)
  cancelled | skipped | neutral)
    echo "$CONCLUSION: nothing to tell"
    exit
    ;;
esac
# each job not green, and its step that failed; `decisive` only says what the others came to
# shellcheck disable=SC2016 # (jq's own words)
jobs=$("$gh" api "repos/$REPO/actions/runs/$RUN/jobs?filter=latest&per_page=100" --jq '.jobs[]
  | select(.name != "decisive" and .conclusion != "success" and .conclusion != "skipped" and .conclusion != null)
  | "- [\(.name)](\(.html_url)): \(.conclusion)"
    + (if ((.runner_name // "") == "") then ", no runner given"
       else ([.steps[]? | select(.conclusion == "failure") | .name][0] // "" | if . == "" then "" else ", at `\(.)`" end) end)')
# (what is left of them, past those no machine took)
if [ -n "$jobs" ] && ! grep -qv ', no runner given$' <<<"$jobs"; then
  if [ -n "$open" ]; then
    "$gh" api -X POST "repos/$REPO/issues/$open/comments" -f body="GitHub gave no machine to what this run had left to say, twice: $URL

$jobs" > /dev/null
    echo "no machine given; said on #$open"
  else
    echo "no machine given to $(grep -c . <<<"$jobs") job(s): nothing to tell"
    echo "$jobs"
  fi
  exit
fi
body="$NAME ended $CONCLUSION: $URL

${jobs:-- no job of it is red}

Closed by itself when a scheduled run is green."
if [ -n "$open" ]; then
  "$gh" api -X POST "repos/$REPO/issues/$open/comments" -f body="$body" > /dev/null
  echo "told on #$open"
else
  n=$("$gh" api -X POST "repos/$REPO/issues" -f title="$title" -f body="$body" --jq .number)
  echo "opened #$n"
fi
