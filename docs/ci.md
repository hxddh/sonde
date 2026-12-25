# CI

A pull request gets one comment: the verdict, what changed against the base branch's run, and one link to the
report. The budget and the baseline are `sonde check`'s ([cli](cli.md#sonde-check)).

## The GitHub Action

```yaml
on:
  push: { branches: [main] }
  pull_request:
permissions: { contents: read, actions: read, attestations: read, pull-requests: write }
jobs:
  s3:
    runs-on: ubuntu-24.04
    steps:
      - uses: actions/checkout@v4
      - uses: hxddh/sonde@v46
        with:
          run: python etl.py --day 2
          run-args: --url ${{ vars.S3_URL }}
```

Runs on Linux and macOS (Apple silicon) runners; on Intel macOS ones, `@v46` is the last. Each push to `main` keeps its run as an artifact; a pull request is checked against
the newest one. The first push, with no run kept yet and no limit in `sonde.toml`, has nothing to be checked against:
it passes with a notice, and its run is kept as the baseline. To hold every run to limits from the first, commit the
`sonde.toml` that `sonde check RUN --init` writes.

With none kept (the pull request that adds the workflow, an artifact expired, a run in a format this sonde no longer
reads), the pull request's merge-base is recorded in the same job:

- It is `git merge-base origin/BASE HEAD` (a shallow checkout is fetched whole for it). For actions/checkout's default
  checkout (the pull request merged into its base), that is the base branch's newest commit when GitHub made the
  merge; for the pull request's own branch, where it left the base.
- It is checked out beside this checkout (a `git worktree`), `setup` run there, then the same command on the same
  runner, so its times compare. Its run is kept apart, in a folder and data folder of its own: never the run's "run
  before", nor in the runner's history.
- The job takes about twice as long, and the program runs twice against the store. When it cannot be recorded, a
  warning says why and the run is held to its budget alone.

This repository tests the Action against stand-ins on each pull request, and live (`action-live.yml`) after each
release and daily, against a real baseline, a merge-base and a real comment.

No store, no secrets: `run-args: -e demo` runs the program against the built-in store, so the check holds its
requests and findings. Its times are not meaningful: no check holds a demo run's waiting, nor the finding made of its
times alone (requests one after another).

To start, `sonde check RUN --init` writes a `sonde.toml` from a run, its findings known by count
([how](cli.md#writing-sondetoml)). A pull request that adds a finding, or more of one, then fails, with no baseline
yet; one that fixes a finding is told to tighten it. It prints this step with the run's own command and store, as
quoted strings. A variable the command sets to a secret is read from the repository's secrets (`env:`); any other
secret is written `…`, to replace (the app's Copy CI step alike).

| Step | Does |
|---|---|
| Install | The release binary of `version` (`install.sh`): SHA-256 checked; build provenance checked with `gh attestation verify` (the token signs gh in). `version: path` uses the `sonde` on `PATH`. |
| Record | `sonde run -o FILE RUN-ARGS [--name NAME] -- RUN` in `working-directory`; RUN with shell syntax (`&&`, `|`, `>`, `cd x &&`, `$`) is `bash -c RUN`, all of it recorded; a plain RUN (`docker run …`, `spark-submit …`, a glob expanded) is run itself, so sonde sets it up. The program is named by what runs (`etl` of `python etl.py`). The program's exit status fails the job, after the steps below. sonde's own 70 (requests not written, a full disk: the run `incomplete`, its program's exit 0) is not taken for the program's: it fails the job as sonde's. |
| Baseline | `auto`: the newest of the workflow's last 6 finished runs that kept the artifact `artifact` in a format this sonde reads (`gh run list`, `gh run download`): Keep decides what is a baseline. A pull request looks at push runs on its base branch; a push or a schedule at earlier runs of its own event and branch. None kept, on a pull request: its merge-base (above). None at all: a warning with why, and `--baseline auto` (held to sonde.toml's limits; with none, a first run: below), unless sonde.toml's `[check]` names a baseline. |
| Check | `sonde check -f github`: annotations on the run, findings on the code lines that sent them. Nothing to check (`auto`, the input's or sonde.toml's `baseline`, found no baseline, and sonde.toml has no limit: `nothing-to-check`): passes with a notice, a first run. An incomplete run that would pass, or one (or its baseline) whose every request failed, is unclear (exit 5): not passed, said in an annotation. Nothing to check with `baseline: none` or a run named, or another error: the step fails; the steps below still run. |
| Report | `sonde share BASE RUN` in `working-directory` (`--redact` with `redact: true`): one HTML file, the comparison first, then the run. Kept as the artifact `<artifact>-report`. |
| Keep | The run, as the artifact `<artifact>`, when the program exited 0, sonde wrote all its requests and the check passed (a first run nothing held passes), or on a push failed but was not unclear (the branch as merged: a change made slower on purpose is the measure from then on, red once): the next runs' baseline (the repository's artifact retention, 90 days by default). |
| Comment | `sonde check -f markdown` (the report's link from `SONDE_REPORT_URL`): the job's summary, and one pull-request comment found by `<!-- sonde: <artifact> -->` and edited in place: the token's own (the workflow's token: `github-actions[bot]`'s; a personal token: its user's; an app's token: a bot's), never another person's. |
| Verdict | Fails when the program failed, else when sonde did (its 70), else when the check failed or was unclear (an incomplete run, or every request failed; `fail: false` keeps the job green). |

| Input | Default | |
|---|---|---|
| `run` | (required) | The command, as typed; with shell syntax it is run by bash (`bash -c`). A folder goes in `working-directory`, not `cd x &&`: the annotations' file paths are taken from where the command starts. The run kept as the artifact `artifact` holds the command with values that may be secrets hidden (`--password=…`) and its folder, not the program's output ([security](security.md#runs-from-elsewhere)): a secret still goes in `env:`, not in the command. |
| `run-args` | | `sonde run` flags: `--url`, `--region`, `--path-style`, `--policy no-delete`, `-e demo`, `--trial` (the check fails a trial that broke; the program's exit stays its clean run's). Name the store (`--url`, `-e`): with none, and no endpoint configured, the run is refused (64). Words as a shell splits them (`'…'`, `"…"`, `\`), nothing run or expanded (`$VAR`, `$(…)` are text). |
| `name` | | The program's name (else `[program] name` in `sonde.toml` for the program it `runs`, else what the command runs). |
| `check-args` | | `sonde check` flags (`--config ci.toml`); the budget is `sonde.toml`'s `[check]` ([cli](cli.md#sonde-check)). Words as `run-args`'. |
| `config` | found upward | `sonde.toml`. |
| `baseline` | `auto` | `none` (no baseline, not sonde.toml's either), a run's path, or an https URL. |
| `setup` | | What the merge-base's checkout needs before RUN, run there in `working-directory` (`npm ci`, `pip install -r requirements.txt`): it has none of this checkout's untracked files. Neither it nor RUN is given `github-token`. Fails: held to the budget, said. |
| `artifact` | `sonde` | One per job (a matrix names each). |
| `comment` | `true` | Needs `pull-requests: write`. A fork's pull request has a read-only token: no comment (a warning), the summary still has it. |
| `redact` | `false` | Bucket and key names in the report become tokens. |
| `fail` | `true` | |
| `version` | the action's tag; at a branch, its own major; at a commit, its own version | `42.0.0`, `42`, `42.0` (the newest 41.0.x), `latest`, `path` ([below](#versions)). |
| `working-directory` | `.` | |
| `github-token` | `github.token` | Needs `actions: read` for the baseline. |

Outputs: `passed` (`true`/`false`; `false` when unclear), `file` (the run's), `report-url`, `comment-url`.

### Versions

Tag `@v46` installs the newest 46.x; `@v46.2.0` that release. At a branch (`@main`): the newest release of the major
its `Cargo.toml` says (none released yet fails the step). At a commit (`@<40-hex sha>`): the release its `Cargo.toml`
says. `latest` is refused at a branch or a commit.

## The comment

```markdown
### sonde: over its baseline ❌

[The report](https://github.com/o/r/actions/runs/1/artifacts/2): the run and what changed, on one page

**Against the baseline**

- **requests 52 → 72 (+38%)**, past the 57 it may use
- cost 0.00021 USD → 0.00022 USD (+5%)

| kind       | requests | waiting       |
| ---------- | -------: | ------------: |
| HeadObject |  0 → 20  | 0 ms → 118 ms |

**New findings**

- 20 objects were checked with HEAD and then read with GET: the GET alone answers both — `etl.py:19 load`

<details><summary>The fix, and how to see it work</summary>
…
</details>
```

| Part | When |
|---|---|
| Heading | Always: the verdict, as every format closes (`unclear: the run is incomplete …` for one that would pass). A run nothing held: `no baseline yet`, and how to hold the next. |
| The report | With `SONDE_REPORT_URL` set: its link, under the heading. |
| `> ❌ The program failed` | the run's program exited other than 0 (kept with the run): its status, and the first request the recording policy refused, if one was. |
| `> ⚠️ The run is incomplete` | sonde was stopped as it recorded it, or requests were not written: its figures stop where it was cut short, so no figure, kind or finding gone is said against the baseline, and no tightening. |
| Since | Over the baseline for several runs (needs the runs, so local history; not in a fresh runner). |
| `> ⚠️ no baseline yet` | A baseline asked for and none found. |
| Failed rows | Budget rows that failed; never a row that passed. Without a baseline, its failed rows too. |
| Findings past `[check.findings]` | Each finding `[check.findings]` holds the run to, with where it was sent and the line to set; said here alone, not again as new or as a warning now (each finding once, where it is said most). |
| `retried N times, throttled M` | When the run retried or was throttled (503 SlowDown, 429), against its baseline's when there is one. |
| `read A → B from the store` | What the run read moved past a tenth and a MiB against its baseline's: said, not held (`max-transfer` holds it). |
| Against the baseline | Requests, cost and errors that changed, waiting that moved past 10% and 50 ms; a figure over the baseline in bold with its limit. Kinds of request that changed. |
| New findings, Gone | Against the baseline, as `sonde show --since` says them (one under its threshold in the baseline is not new, one under it in the run is not gone); new first, with the code line that sent them. Not when either run failed. |
| Warnings now | A finding the baseline had as a note, a warning in this run (a baseline always holds the run to no new warning). |
| Trials | Those that broke or degraded; the survived counted. |
| Expected | Findings `[check.findings]` keeps on purpose, each with its reason (said here, not as new). |
| Tighten the budget | A run that sent fewer requests (or failed less) than its baseline, within a `max-requests` (`max-errors`) of its budget it is well under: the value it may be held to now, with a tenth of room as `check --init` gives. |
| The fix, and how to see it work | Each finding the change brought (new, past `[check.findings]`, a warning now; three at most), folded: its line, the fix for the program's SDK (its engine's setting first), then the command that records it again, `sonde run --verdict …` ([exit codes](cli.md#exit-codes)), its secrets hidden. |
| Findings | Without a baseline: the run's first five findings, folded. |

## Elsewhere

Three commands, in any CI:

```sh
sonde run --url "$S3_URL" -o run.sonde -- python etl.py   # name the store: none is 64 from a script, unless AWS_ENDPOINT_URL names it
SONDE_REPORT_URL="$URL" sonde check run.sonde --baseline main.sonde -f markdown > comment.md
sonde share main.sonde run.sonde -o report.html
```

Keep `run.sonde` from the main branch (an artifact, a bucket) and give it, or its https URL, as `--baseline`.
In GitLab CI:

```yaml
s3:
  image: python:3.14
  script:
    - curl -fsSL https://raw.githubusercontent.com/hxddh/sonde/main/install.sh | sh
    - export PATH="$HOME/.local/bin:$PATH"
    - sonde run --url "$S3_URL" -o run.sonde -- python etl.py
    # the newest run kept by the default branch's last green pipeline, if there is one
    - 'curl -fsSL -o main.sonde -H "JOB-TOKEN: $CI_JOB_TOKEN"
        "$CI_API_V4_URL/projects/$CI_PROJECT_ID/jobs/artifacts/$CI_DEFAULT_BRANCH/raw/run.sonde?job=$CI_JOB_NAME"
        || rm -f main.sonde'
    - sonde share $([ -f main.sonde ] && echo main.sonde) run.sonde -o report.html
    - sonde check run.sonde $([ -f main.sonde ] && echo --baseline main.sonde) -f markdown > check.md
  after_script:
    - cat check.md
  artifacts:
    when: always
    paths: [run.sonde, check.md, report.html]
```

Each run is kept as the job's artifact; the default branch's newest is the next runs' baseline (fetched with the job's
token, so a private project works too). `check` fails the job when the run is past its budget or baseline.
The first pipeline, with no baseline yet, is held to the committed `sonde.toml`'s `[check]` (`max-errors = 0`, or what
`sonde check --init` writes). With neither a budget nor a baseline, `check` has nothing to check and exits 64, failing
the job. Jenkins takes the same three commands.
