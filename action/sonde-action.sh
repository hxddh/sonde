#!/usr/bin/env bash
# The steps of the sonde GitHub Action (action.yml), one per argument:
# install, record, baseline, check, report, comment, verdict. Each reads its
# inputs from SONDE_* variables and GitHub's own, and writes its outputs to
# $GITHUB_OUTPUT. docs/ci.md says what each does.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
work="${RUNNER_TEMP:-${TMPDIR:-/tmp}}/sonde"
mkdir -p "$work"

# An output, whatever its value holds: GitHub's `name<<delimiter` form, the
# delimiter one no value has (a `name=value` line ends at the value's first
# newline, and what follows it would be read as outputs of its own).
out() {
  local delim="sonde_${RANDOM}${RANDOM}${RANDOM}"
  while [[ "$2" == *"$delim"* ]]; do delim="sonde_${RANDOM}${RANDOM}${RANDOM}"; done
  printf '%s<<%s\n%s\n%s\n' "$1" "$delim" "$2" "$delim" >>"${GITHUB_OUTPUT:-/dev/null}"
}
note() { echo "::notice title=sonde::$*"; }
warn() { echo "::warning title=sonde::$*"; }
fail() {
  echo "::error title=sonde::$*"
  exit 1
}

# The release binary, its checksum checked and, where gh is signed in (it is
# with GH_TOKEN), its build provenance (install.sh).
install() {
  local version="${SONDE_VERSION:-}"
  if [ "$version" = path ]; then
    command -v sonde >/dev/null || fail "version: path, and no sonde on PATH"
    sonde --version
    return
  fi
  local ref="${GITHUB_ACTION_REF:-}"
  if [[ "$ref" =~ ^v[0-9]+(\.[0-9]+(\.[0-9]+(-[0-9A-Za-z.]+)?)?)?$ ]]; then
    # a release's tag (v34.0.0) is that release; a major's (v34) the newest
    # of it, a major and minor (v34.0) the newest of that (install.sh)
    [ -n "$version" ] || version="${ref#v}"
  else
    # a branch, a commit or a local checkout (`uses: ./`): its scripts are
    # of the version its Cargo.toml says, and run with a sonde of that
    # major, never with whatever release is the newest; a commit (its 40
    # hex digits) does not move, so it runs with exactly that version
    local own major
    own="$(sed -n 's/^version = "\([0-9][^"]*\)"$/\1/p' "$here/../Cargo.toml" 2>/dev/null | head -n 1)"
    [ -n "$own" ] || fail "no version in the action's Cargo.toml: set the version input (34, 34.0.0)"
    major="${own%%.*}"
    case "$version" in
      latest) fail "version: latest with the action at ${ref:-a local checkout} (sonde $own's scripts): latest may be of another major; set version: $major, or use the action at a release's tag (@v$major)" ;;
      "")
        if [[ "$ref" =~ ^[0-9a-f]{40}$ ]]; then
          version="$own"
          note "the action at commit ${ref:0:7} is sonde $own's: installing $own"
        else
          version="$major"
          note "the action at ${ref:-a local checkout} is sonde $own's: installing the newest $major.x"
        fi
        ;;
    esac
  fi
  local dir="$work/bin"
  SONDE_VERSION="$version" SONDE_INSTALL_DIR="$dir" sh "$here/../install.sh" ||
    fail "sonde $version could not be installed (said above); a major with no release yet has nothing to install: set the version input, or use the action at a release's tag"
  echo "$dir" >>"${GITHUB_PATH:-/dev/null}"
}

# The words of $1 in WORDS, split as a shell splits them, with no shell:
# blanks part words, '…' and "…" keep theirs (in "…", \ escapes " \ $ `),
# \ escapes one character; nothing is run or expanded. Fails on an open
# quote. For what a shell would have expanded: PATTERNS has each word as a
# glob pattern (its quoted and escaped characters escaped) and GLOBS whether
# it has an unquoted *, ? or [; GLOB is 1 when any has; SHELL_WORDS is 1
# when only a shell says what a word is (an unquoted {, a leading ~).
split_words() {
  local s="$1" c q="" w="" p="" g=0 have=0 i
  WORDS=()
  PATTERNS=()
  GLOBS=()
  GLOB=0
  SHELL_WORDS=0
  # a character kept as itself in the word's pattern
  lit() {
    case "$1" in '*' | '?' | '[' | ']' | "\\") p+="\\$1" ;; *) p+="$1" ;; esac
  }
  word() {
    WORDS+=("$w")
    PATTERNS+=("$p")
    GLOBS+=("$g")
    w="" && p="" && g=0 && have=0
  }
  for ((i = 0; i < ${#s}; i++)); do
    c="${s:i:1}"
    if [ "$q" = "'" ]; then
      if [ "$c" = "'" ]; then q=""; else w+="$c" && lit "$c"; fi
    elif [ "$q" = '"' ]; then
      case "$c" in
        '"') q="" ;;
        "\\")
          case "${s:i+1:1}" in
            '"' | "\\" | '$' | '`') w+="${s:i+1:1}" && lit "${s:i+1:1}" && i=$((i + 1)) ;;
            *) w+="$c" && lit "$c" ;;
          esac
          ;;
        *) w+="$c" && lit "$c" ;;
      esac
    else
      case "$c" in
        "'" | '"') q="$c" && have=1 ;;
        "\\") w+="${s:i+1:1}" && lit "${s:i+1:1}" && i=$((i + 1)) && have=1 ;;
        ' ' | $'\t' | $'\n') [ "$have" = 0 ] || word ;;
        *)
          case "$c" in
            '*' | '?' | '[') g=1 && GLOB=1 ;;
            '{') SHELL_WORDS=1 ;;
            '~') [ "$have" = 1 ] || SHELL_WORDS=1 ;;
            # a comment (`python etl.py  # nightly`): bash's to leave out
            '#') [ "$have" = 1 ] || SHELL_WORDS=1 ;;
          esac
          w+="$c" && p+="$c" && have=1
          ;;
      esac
    fi
  done
  [ -z "$q" ] || return 1
  [ "$have" = 0 ] || word
}

# WORDS with each unquoted glob expanded as a shell expands it (the files it
# names, sorted; the word as typed when it names none), in EXPANDED. No word
# is read as shell again: a file's name, or a word like `[0]=x`, is one
# argument whatever it holds.
expand_globs() {
  local i f
  EXPANDED=()
  for ((i = 0; i < ${#WORDS[@]}; i++)); do
    if [ "${GLOBS[i]}" = 1 ]; then
      local found=()
      while IFS= read -r f; do found+=("$f"); done < <(compgen -G "${PATTERNS[i]}" | LC_ALL=C sort)
      if [ "${#found[@]}" -gt 0 ]; then
        EXPANDED+=("${found[@]}")
        continue
      fi
    fi
    EXPANDED+=("${WORDS[i]}")
  done
}

# `sonde run -o FILE` of the program, as the inputs give it, in this
# folder: its exit status. A command with shell syntax (`cd job && make`,
# `etl | tee log`, `etl > out`) is bash's, as typed, all of it under sonde,
# the program named by what bash is given to run; a plain command (`docker
# run …`, `spark-submit …`) is run itself, so sonde sets up what it knows
# (a container's network, a JVM engine's endpoint).
run_to() {
  local file="$1" args=() cmd=() status=0
  split_words "${SONDE_RUN_ARGS:-}" || fail "run-args: a quote is not closed: ${SONDE_RUN_ARGS:-}"
  args=(${WORDS[@]+"${WORDS[@]}"})
  [ -z "${SONDE_NAME:-}" ] || args+=(--name "$SONDE_NAME")
  # a variable set for the command (`FOO=1 python3 etl.py`) is bash's to set,
  # as `cd …` is: run itself, `FOO=1` would be the program
  local shell="$SONDE_RUN"
  [[ $SONDE_RUN =~ ^[[:space:]]*[A-Za-z_][A-Za-z0-9_]*= ]] && shell="cd $SONDE_RUN"
  case "$shell" in
    *[\;\&\|\<\>\(\)\$\`]* | *$'\n'* | cd\ *) cmd=(bash -c "$SONDE_RUN") ;;
    *)
      split_words "$SONDE_RUN" || fail "run: a quote is not closed: $SONDE_RUN"
      if [ "$SHELL_WORDS" = 1 ]; then
        # braces and ~ are the shell's to expand: bash's, as typed
        cmd=(bash -c "$SONDE_RUN")
      elif [ "$GLOB" = 0 ]; then
        cmd=("${WORDS[@]}")
      else
        # a glob (data/*.csv) expands to the files it names, and the program
        # is still run itself; the command's text is never given to eval
        expand_globs
        cmd=("${EXPANDED[@]}")
      fi
      ;;
  esac
  rm -f "$file"
  sonde run -o "$file" ${args[@]+"${args[@]}"} -- "${cmd[@]}" || status=$?
  return "$status"
}

# The program under `sonde run`, its run kept apart; its exit status is
# the verdict's, after the report and the comment. sonde's own failure
# (70: requests not written, a full disk) is not the program's: `lost`.
record() {
  [ -n "${SONDE_RUN:-}" ] || fail "the run input is empty"
  local file="$work/run.sonde" status=0
  run_to "$file" || status=$?
  [ -f "$file" ] || fail "sonde run wrote no run (exit $status)"
  # with --trial, 1 is a trial that broke (`check` fails the run for it), not
  # the program's: trials run only after a clean run that exited 0. (Read
  # with no jq: its JSON's blanks gone, a key `"trials"` with an object in
  # its list is the only place `"trials":[{` can be, a quote in a string
  # being escaped.)
  if [ "$status" = 1 ]; then
    local json
    json="$(sonde show "$file" -f json 2>/dev/null | tr -d '[:space:]')" || json=""
    [[ "$json" != *'"trials":[{'* ]] || status=0
  fi
  # 70 is sonde's when the run it kept is incomplete and its program exited
  # 0 (`run.exitCode`): requests were not written. The program's own 70
  # leaves a run whole, or one whose exit code is 70.
  if [ "$status" = 70 ]; then
    local json
    json="$(sonde show "$file" -f json 2>/dev/null | tr -d '[:space:]')" || json=""
    if [[ "$json" == *'"incomplete":true'* && "$json" =~ \"exitCode\":0[,}] ]]; then
      status=0
      out lost true
    fi
  fi
  out exit "$status"
  out file "$file"
}

# The pull request's merge-base, recorded here: the base branch's code at
# `git merge-base origin/BASE HEAD`, checked out beside this one (a git
# worktree). Of actions/checkout's default checkout, the pull request merged
# into its base (refs/pull/N/merge), that is the merge's first parent: the
# base branch's newest when GitHub made the merge; of the pull request's
# branch checked out, where it left the base. Then `setup` run in it, and
# the same command, on the same runner (so its times compare). Its run in $work/merge-base-run/, a
# folder of its own, as its data is: it is never "the run before" this
# run's program (`sonde run` says what changed since the run before it in
# the same folder), nor in the runner's history. On failure, why in WHY.
merge_base() {
  local base="$1" dir="$work/merge-base" file="$work/merge-base-run/merge-base.sonde" deep=() commit prefix status=0
  WHY=""
  git rev-parse --git-dir >/dev/null 2>&1 || { WHY="not a git checkout"; return 1; }
  # the base branch, and this checkout's history down to where it left it
  [ "$(git rev-parse --is-shallow-repository)" != true ] || deep=(--unshallow)
  git fetch --no-tags --quiet ${deep[@]+"${deep[@]}"} origin "+refs/heads/$base:refs/remotes/origin/$base" ||
    { WHY="git could not fetch $base"; return 1; }
  commit="$(git merge-base "origin/$base" HEAD)" || { WHY="no merge-base of $base and this commit"; return 1; }
  # the working directory, as far down the repository as here
  prefix="$(git rev-parse --show-prefix)"
  git worktree remove --force "$dir" >/dev/null 2>&1 || rm -rf "$dir"
  git worktree add --quiet --detach "$dir" "$commit" || { WHY="git could not check out $commit"; return 1; }
  echo "::group::sonde: the merge-base ${commit:0:7} of $base, recorded"
  local why="$work/merge-base.why"
  rm -f "$why"
  rm -rf "$work/merge-base-run" "$work/merge-base-data"
  mkdir -p "$work/merge-base-run"
  (
    export SONDE_DATA_DIR="$work/merge-base-data"
    # the token is the action's, never the program's nor its setup's (the
    # Record step's program has none either)
    unset GH_TOKEN
    cd "$dir/$prefix" 2>/dev/null || { echo "the working directory is not in the merge-base's checkout" >"$why"; exit 1; }
    if [ -n "${SONDE_SETUP:-}" ] && ! bash -ec "$SONDE_SETUP"; then
      echo "setup failed in the merge-base's checkout" >"$why"
      exit 1
    fi
    run_to "$file"
  ) || status=$?
  echo "::endgroup::"
  git worktree remove --force "$dir" >/dev/null 2>&1 || true
  if [ "$status" != 0 ] || [ ! -f "$file" ]; then
    if [ -f "$why" ]; then
      WHY="$(cat "$why")"
    else
      WHY="the merge-base's program exited $status: what its checkout needs (dependencies) goes in the setup input"
    fi
    return 1
  fi
  MERGE_BASE="$commit"
}

# The workflow file this run is of: `.github/workflows/ci.yml` of
# `owner/repo/.github/workflows/ci.yml@refs/heads/main`.
workflow_file() {
  local ref="${GITHUB_WORKFLOW_REF:-}"
  ref="${ref%@*}"
  echo "${ref##*/}"
}

# The run the latest earlier run of this workflow kept on the base
# branch (a pull request's) or on this branch (a push); for a pull request
# with none, its merge-base recorded here ([merge_base]); when there is
# none, `auto` (no baseline yet: held to its budget, else a first run that
# passes, kept as the baseline [check]), or nothing when
# sonde.toml's `[check] baseline` applies. `none` (no baseline at all,
# `check --baseline none`) and another input are passed on as they are.
baseline() {
  case "${SONDE_BASELINE:-auto}" in
    auto) ;;
    *)
      out baseline "$SONDE_BASELINE"
      return
      ;;
  esac
  local base="${GITHUB_BASE_REF:-}" artifact="${SONDE_ARTIFACT:-sonde}" event=push
  # a pull request against its base branch's pushes; any other run against
  # this branch's earlier runs of its own kind (a push's, a schedule's)
  if [ -z "$base" ]; then
    base="${GITHUB_REF_NAME:-}"
    event="${GITHUB_EVENT_NAME:-push}"
  fi
  [ -n "$base" ] || fail "no branch to take a baseline from (GITHUB_BASE_REF, GITHUB_REF_NAME)"
  local workflow ids id dir="$work/baseline"
  workflow="$(workflow_file)"
  # every finished run: the Keep step decides what is a baseline (the
  # program succeeded, the run whole and clear; a push's that its check
  # failed too, so a change merged on purpose moves the baseline on)
  ids="$(gh run list -R "$GITHUB_REPOSITORY" --workflow "$workflow" --branch "$base" \
    --event "$event" --status completed --limit 6 --json databaseId --jq '.[].databaseId' 2>/dev/null || true)"
  for id in $ids; do
    # (a push's own run is not its baseline)
    [ "$id" != "${GITHUB_RUN_ID:-}" ] || continue
    rm -rf "$dir"
    if gh run download "$id" -R "$GITHUB_REPOSITORY" -n "$artifact" -D "$dir" >/dev/null 2>&1; then
      local file
      file="$(find "$dir" -name '*.sonde' | head -n 1)"
      # (a run of a format this sonde cannot read is skipped: the next one
      # back, else none; one an earlier major wrote that it reads is a
      # baseline as any is)
      if [ -n "$file" ] && ! sonde show "$file" -f json >/dev/null 2>&1; then
        note "baseline: the run kept by run $id is not one this sonde reads (an older format's); looking further back"
        continue
      fi
      if [ -n "$file" ]; then
        note "baseline: the run of $base kept by ${GITHUB_SERVER_URL:-https://github.com}/$GITHUB_REPOSITORY/actions/runs/$id"
        out baseline "$file"
        return
      fi
    fi
  done
  # a pull request with none kept: its merge-base, recorded in this job
  if [ -n "${GITHUB_BASE_REF:-}" ]; then
    if merge_base "$base"; then
      note "baseline: the merge-base ${MERGE_BASE:0:7} of $base, recorded in this job (no run of $base kept the artifact $artifact)"
      out baseline "$work/merge-base-run/merge-base.sonde"
      return
    fi
    warn "no baseline: no $event run of $workflow on $base kept the artifact $artifact, and its merge-base could not be recorded ($WHY); this run is held to sonde.toml's limits (and its baseline, if it names one), if it has any"
    none_found
    return
  fi
  warn "no baseline: no $event run of $workflow on $base kept the artifact $artifact (none yet, or it expired); this run is held to sonde.toml's limits (and its baseline, if it names one), else it is the first baseline"
  none_found
}

# No baseline found: `auto` (no baseline yet: held to its budget, else a
# first run [check]),
# unless sonde.toml names one, which then applies.
none_found() {
  toml_names_baseline || out baseline auto
}

# Whether the project's sonde.toml (`config`, else found from here up) has
# a `baseline` in its `[check]`.
toml_names_baseline() {
  toml_baseline >/dev/null
}

# The project's sonde.toml's `[check] baseline` (`config`, else the
# sonde.toml found from here up), unquoted: none when it has none.
toml_baseline() {
  local file="${SONDE_CONFIG:-}" dir="$PWD"
  while [ -z "$file" ]; do
    if [ -f "$dir/sonde.toml" ]; then
      file="$dir/sonde.toml"
    elif [ "$dir" = / ] || [ -z "$dir" ]; then
      return 1
    else
      dir="$(dirname "$dir")"
    fi
  done
  [ -f "$file" ] || return 1
  awk '
    { sub(/\r$/, "") }
    /^[ \t]*\[/ { t = $0; sub(/#.*/, "", t); gsub(/[][ \t]/, "", t); next }
    t == "check" && /^[ \t]*baseline[ \t]*=/ {
      v = $0
      sub(/^[ \t]*baseline[ \t]*=[ \t]*/, "", v)
      if (v ~ /^"/) { sub(/^"/, "", v); sub(/".*/, "", v) }
      else if (v ~ /^\047/) { sub(/^\047/, "", v); sub(/\047.*/, "", v) }
      else { sub(/[ \t]*#.*/, "", v); sub(/[ \t]+$/, "", v) }
      found = 1
    }
    END { if (found) print v; exit !found }
  ' "$file"
}

# `sonde check`'s flags, as the step's inputs give them, in ARGS.
check_args() {
  ARGS=("$SONDE_FILE")
  [ -z "${SONDE_BASELINE:-}" ] || ARGS+=(--baseline "$SONDE_BASELINE")
  [ -z "${SONDE_CONFIG:-}" ] || ARGS+=(--config "$SONDE_CONFIG")
  split_words "${SONDE_CHECK_ARGS:-}" || fail "check-args: a quote is not closed: ${SONDE_CHECK_ARGS:-}"
  ARGS+=(${WORDS[@]+"${WORDS[@]}"})
}

# Annotations on the run and the diff; whether it passed. An incomplete
# run that would pass is unclear (`sonde check` exits 5): it did not pass
# (`unclear`), and its comment is still written. A first run, with
# no baseline kept yet (`auto`, the step's or sonde.toml's, found none) and
# no limit in sonde.toml, has
# nothing to hold it to (`sonde check` exits 64, `nothing-to-check`): it
# passes, said, and a push's run is kept as the baseline of the runs that
# follow (38.0: it failed, nothing was kept, and every push failed again).
# `baseline: none` or a run named with nothing to check is the step's failure.
check() {
  local status=0
  check_args
  sonde check "${ARGS[@]}" -f github || status=$?
  case "$status" in
    0) out passed true ;;
    1) out passed false ;;
    5)
      out passed false
      out unclear true
      ;;
    *)
      if [ "$status" = 64 ] && baseline_is_auto && nothing_to_check; then
        out passed true
        out nothing true
        if [ -z "${GITHUB_BASE_REF:-}" ]; then
          note "no baseline yet: this run is kept as the baseline of the runs that follow, and passes; nothing else held it. To hold every run to limits, commit the sonde.toml \`sonde check RUN --init\` writes"
        else
          note "no baseline and no limit: nothing held this run, and it passes. To hold pull requests to limits, commit the sonde.toml \`sonde check RUN --init\` writes"
        fi
        return
      fi
      fail "sonde check could not check the run (exit $status)"
      ;;
  esac
}

# Whether the baseline `sonde check` takes is `auto`: the step's, else
# (none passed) sonde.toml's `[check] baseline = "auto"`.
baseline_is_auto() {
  case "${SONDE_BASELINE:-}" in
    auto) return 0 ;;
    "") [ "$(toml_baseline 2>/dev/null)" = auto ] ;;
    *) return 1 ;;
  esac
}

# Whether `sonde check`, with the step's flags, has nothing to hold the run
# to: its JSON error's code (read with no jq, its blanks gone).
nothing_to_check() {
  local json
  json="$(sonde check "${ARGS[@]}" -f json 2>/dev/null | tr -d '[:space:]')" || true
  [[ "$json" == *'"code":"nothing-to-check"'* ]]
}

# The comment of a run nothing held (no baseline yet, no limit).
nothing_md() {
  echo "### sonde: no baseline yet"
  echo
  if [ -n "${SONDE_REPORT_URL:-}" ]; then
    echo "[The report]($SONDE_REPORT_URL): the run, on one page"
    echo
  fi
  if [ -z "${SONDE_PR:-}" ]; then
    echo "Nothing held this run: no earlier run kept a baseline, and sonde.toml has no limit. It is kept as the baseline the runs that follow are checked against."
  else
    echo "Nothing held this run: no baseline was found, and sonde.toml has no limit."
  fi
  echo
  echo "To hold every run to limits, a pull request's first too: \`sonde check RUN --init\` writes a \`sonde.toml\` from a run (its requests, errors and findings); commit it."
}

# The HTML report: the run against its baseline when there is one
# (`sonde share BEFORE RUN`).
report() {
  local args=("$SONDE_FILE") file="$work/report/sonde-report.html"
  mkdir -p "$(dirname "$file")"
  case "${SONDE_BASELINE:-}" in
    "" | none) ;;
    *) args=("$SONDE_BASELINE" "$SONDE_FILE") ;;
  esac
  [ "${SONDE_REDACT:-false}" != true ] || args+=(--redact)
  if sonde share "${args[@]}" -o "$file" --force; then
    out file "$file"
  else
    warn "no report: sonde share failed"
  fi
}

# The comment: on the job's summary, and one comment on the pull request,
# found by its marker and edited in place.
comment() {
  local md="$work/comment.md" status=0
  check_args
  if [ "${SONDE_NOTHING:-}" = true ]; then
    nothing_md >"$md"
  else
    # (sonde check reads SONDE_REPORT_URL, the link the comment ends with)
    sonde check "${ARGS[@]}" -f markdown >"$md" || status=$?
    if [ "$status" != 0 ] && [ "$status" != 1 ] && [ "$status" != 5 ]; then
      warn "no comment: sonde check could not check the run (exit $status)"
      return
    fi
  fi
  cat "$md" >>"${GITHUB_STEP_SUMMARY:-/dev/null}"
  if [ -z "${SONDE_PR:-}" ] || [ "${SONDE_COMMENT:-true}" != true ]; then
    return
  fi
  local marker="<!-- sonde: ${SONDE_ARTIFACT:-sonde} -->" body id url who mine
  body="$(printf '%s\n%s' "$marker" "$(cat "$md")")"
  # whose comment is this action's: the token's own account. The workflow's
  # token writes as github-actions[bot]; a personal token as its user (who
  # `gh api user` names); an app's installation token, which `user` refuses,
  # as the app's bot, whose name no endpoint gives it: then any bot's comment
  # with the marker. Never another person's comment, whoever may edit it.
  if [ "${SONDE_WORKFLOW_TOKEN:-}" = true ]; then
    who="github-actions[bot]"
  else
    who="$(gh api user --jq .login 2>/dev/null || true)"
  fi
  if [ -n "$who" ]; then
    mine='(.user.login // "") == env.SONDE_WHO'
  else
    mine='(.user.type // "") == "Bot" and ((.user.login // "") | endswith("[bot]"))'
  fi
  id="$(SONDE_MARKER="$marker" SONDE_WHO="$who" gh api --paginate "repos/$GITHUB_REPOSITORY/issues/$SONDE_PR/comments" \
    --jq ".[] | select($mine and ((.body // \"\") | startswith(env.SONDE_MARKER))) | .id" 2>/dev/null | head -n 1 || true)"
  if [ -n "$id" ]; then
    url="$(gh api -X PATCH "repos/$GITHUB_REPOSITORY/issues/comments/$id" -f body="$body" --jq .html_url)" ||
      { warn "the comment could not be updated (the token needs pull-requests: write)"; return; }
  else
    url="$(gh api -X POST "repos/$GITHUB_REPOSITORY/issues/$SONDE_PR/comments" -f body="$body" --jq .html_url)" ||
      { warn "no comment: the token cannot write one (pull-requests: write; a fork's pull request has a read-only token)"; return; }
  fi
  out url "$url"
}

# The program's own failure first, then sonde's, then the check's.
verdict() {
  local status="${SONDE_EXIT:-0}"
  [ "$status" = 0 ] || fail "the program exited $status"
  [ "${SONDE_LOST:-}" != true ] ||
    fail "sonde failed as it recorded the run (exit 70): requests were not written (a full disk?), so the run is incomplete; the program exited 0"
  if [ "${SONDE_PASSED:-true}" = false ] && [ "${SONDE_FAIL:-true}" = true ]; then
    [ "${SONDE_UNCLEAR:-}" != true ] ||
      fail "the check is unclear: the run is incomplete, or every request failed; record the program again"
    fail "the check failed: see the annotations and the job's summary"
  fi
}

case "${1:-}" in
  install | record | baseline | check | report | comment | verdict) "$1" ;;
  *)
    echo "usage: $0 install|record|baseline|check|report|comment|verdict" >&2
    exit 64
    ;;
esac
