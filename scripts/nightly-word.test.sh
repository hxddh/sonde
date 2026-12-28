#!/usr/bin/env bash
# scripts/nightly-word.sh against a gh that answers from files: what it asks to have written.
set -euo pipefail
cd "$(dirname "$0")/.."
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
cat > "$tmp/gh" <<'G'
#!/usr/bin/env bash
# gh api: reads from $FAKE, writes a line per change to $FAKE/said
shift
method=GET path="" jq="" body=""
while [ $# -gt 0 ]; do
  case "$1" in
    -X) method="$2"; shift 2 ;;
    --jq) jq="$2"; shift 2 ;;
    -f) body+="$2|"; shift 2 ;;
    *) path="$1"; shift ;;
  esac
done
if [ "$method" != GET ]; then
  printf '%s %s %s\n' "$method" "$path" "$body" >> "$FAKE/said"
  [ -z "$jq" ] || echo 7
  exit
fi
case "$path" in
  *issues*) jq -r "$jq" "$FAKE/issues" ;;
  *jobs*) jq -r "$jq" "$FAKE/jobs" ;;
esac
G
chmod +x "$tmp/gh"
export FAKE="$tmp" GH="$tmp/gh" REPO=o/r RUN=1 NAME=CI URL=https://x/1
say() { : > "$tmp/said"; CONCLUSION="$1" bash scripts/nightly-word.sh > "$tmp/out"; }
fail() { echo "nightly-word: $1"; cat "$tmp/said" "$tmp/out"; exit 1; }
cat > "$tmp/jobs" <<'J'
{"jobs":[
 {"name":"java","html_url":"https://x/j","conclusion":"failure","runner_name":"r","steps":[{"name":"mvn","conclusion":"failure"}]},
 {"name":"ui (macos)","html_url":"https://x/m","conclusion":"cancelled","runner_name":"","steps":[]},
 {"name":"decisive","html_url":"https://x/d","conclusion":"failure","runner_name":"r","steps":[]},
 {"name":"lint","html_url":"https://x/l","conclusion":"success","runner_name":"r","steps":[]}]}
J
echo '[{"number":3,"title":"CI, by schedule: red of another","pull_request":null}]' > "$tmp/issues"
say failure
grep -q "^POST repos/o/r/issues title=CI, by schedule: red|" "$tmp/said" || fail "no issue opened"
# shellcheck disable=SC2016 # (markdown's)
grep -qF -- '- [java](https://x/j): failure, at `mvn`' "$tmp/said" || fail "the failed step is not said"
grep -qF -- "- [ui (macos)](https://x/m): cancelled, no runner given" "$tmp/said" || fail "a job no runner took is not said so"
! grep -q "decisive\|lint" "$tmp/said" || fail "a job that says nothing is said"
say success
[ ! -s "$tmp/said" ] || fail "green with nothing open wrote"
echo '[{"number":5,"title":"CI, by schedule: red","pull_request":null}]' > "$tmp/issues"
say failure
grep -q "^POST repos/o/r/issues/5/comments " "$tmp/said" || fail "nothing said on the open issue"
! grep -q "^POST repos/o/r/issues title" "$tmp/said" || fail "a second issue"
say success
grep -q "^PATCH repos/o/r/issues/5 state=closed" "$tmp/said" || fail "not closed when green"
say cancelled
[ ! -s "$tmp/said" ] || fail "a run given up is told"
# only jobs no machine took: no red of the code's
cat > "$tmp/jobs" <<'J'
{"jobs":[
 {"name":"unit (macos-26)","html_url":"https://x/m","conclusion":"cancelled","runner_name":"","steps":[]},
 {"name":"decisive","html_url":"https://x/d","conclusion":"failure","runner_name":"r","steps":[]}]}
J
say failure
grep -q "^POST repos/o/r/issues/5/comments body=GitHub gave no machine" "$tmp/said" || fail "an open issue is not told of a night with no machine"
echo '[]' > "$tmp/issues"
say failure
[ ! -s "$tmp/said" ] || fail "an issue for want of a machine"
echo "nightly-word: ok"
