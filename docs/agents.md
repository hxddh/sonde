# For coding agents

sonde tells an agent what a program does to S3, where in its code, and what to change; then whether the change
worked. Two commands, no prompts, JSON on stdout.

## The loop

```sh
sonde run -o before.sonde -- python3 etl.py      # record (add --demo for the built-in store, no account)
sonde show before.sonde -f json                  # read: diagnoses[0] is the change to make
# apply each diagnoses[0].members[].fix (its setting, or its code) at its at[].file:line
sonde run --verdict -o before-2.sonde -- python3 etl.py   # recorded again (`verify`, which writes beside it):
                                                        # exit 0 better, 1 worse, 3 the same, 5 not told,
                                                        # 6 the program failed (show: run.exitCode)
sonde show before-2.sonde -f json               # since.findings[].state: what moved
```

`run` leaves stdout to the program and prints its summary on stderr; read `show -f json`, not text (text may change
in any release). `-o` keeps a handle on the run (`sonde runs` and the app list it too); without it, `show` takes the newest run of the program here, and refuses (64) when there is none ([which run](cli.md#which-run)).

## The fields

From `show -f json` ([schema](schemas/show.schema.json)):

| Field | What |
|---|---|
| `diagnoses[]` | The plan: findings that share a root cause as one change; what is wrong first (`obs.rmw`, a `trial` that broke), then the one that saves the most time. Empty: nothing found. `diagnoses[0]` is the next step, all in it: |
| `diagnoses[].kind`, `text` | What it is and what to change (`text`: display, in English). `kind` is one of the [kinds](cli.md#findings): `obs.hot` (a key read again and again), `obs.small` (small objects one PUT each), `obs.deletes` (deletes one at a time), `obs.rmw` (written back with no `If-Match`), `obs.polled` (a missing key polled), `obs.throttled`, … `trial` (a fault scenario it did not survive: `sonde run --trial`). `obs.rmw` and `trial` save nothing: a lost update to prevent, a fault to survive. `also`: its other findings, said. |
| `diagnoses[].level` | `warn` when one of its findings is a warning (not kept on purpose): what `sonde check` fails on when its baseline did not have it; else `info`. `--all`'s `findings[].level` likewise. |
| `diagnoses[].members[]` | Each of its findings, the headline first: `identity`, `kind`, `text`, its own `at` and its own `fix`. Make every member's fix: a diagnosis of small files written one PUT each and deleted one by one is a JSONL batch *and* a DeleteObjects. |
| `diagnoses[].at[]` | Where its requests were sent from: `file` (relative to `run.cwd`), `line`, `function`, `requests`, and `code`, the line itself. Python's boto3, the AWS SDK for JavaScript v3 (CommonJS or ES modules, any Node.js it runs on) and for Java 2 name callers. |
| `diagnoses[].fix.setting` | When the requests are an engine's or a tool's (SlateDB, DuckDB, rclone, s5cmd, Trino, Hadoop s3a): the one setting to change, `engine`, `key`, `value`, and `where` (`file:line` under `run.cwd`) when the program's folder sets it now. Set `key` to `value` there; no code to adapt. [Which](cli.md#engine-settings). |
| `diagnoses[].fix` | Otherwise the change for the run's SDK (`sdk`, `code`), with placeholders (`b` the bucket, `k` the key): adapt it to the code at `at[]`. Absent when an engine sent the requests and none of its settings acts on it. |
| `limit` | What limits the run (`kind`: `program`, `firstByte`, `roundTrips`, `concurrency`, `transfer`, `throttled`, `failed`, `unknown`) and its `share` of the run's time: where to look first ([how](cli.md#what-limits-a-run)). `ledger`: each caller's requests, bytes, time, cost and findings. |
| `diagnoses[].savesMs`, `savesCost`, `savesRequests` | What acting on it saves after the diagnoses above it, predicted (`savesMs`: time of the run, attributed; all its findings at once; `basis: derived`; the diagnoses' savings add up to all of them at once), and `simulated` (`low`–`high`, modelled: what the run replayed without them is shorter by, its chains of requests timed again; absent when they cannot be told). `atOnce`: its requests one after another, counted: `requests`, those its other findings leave; sent `concurrency` at once, those save `savesMs` (33.0: before, what all of them saved, the ones taken away too). |
| `diagnoses[].identities`, `expected`, `id` | Its findings' identities (the same finding across runs); `expected`: those the project keeps on purpose (`[check] expect` in `sonde.toml`), by identity, each with why: leave them alone, do not "fix" them. `id`: the same diagnosis across runs. |
| `verify` | The command that records the program again, in `run.cwd`, as it was run (its store, with `--path-style` and `--ca-file` for a `--url`; `--policy`, `--tls`; `-o` beside it), with `--fault S` for each scenario of its last trial that did not survive: run it after the change. |
| `signals` | The figures behind the app's charts: failures by kind (`errors.throttled`, `client`, `server`, `transport`, `injected`), `errors.retries` (by the SDK's attempt header where it sends one), `errors.gaveUp` (what `check`'s `max-errors` counts; `summary.errors` counts every failed attempt), the most in flight and when, the wait for the first byte against the rest by kind, body sizes and MiB/s, every status and when, each prefix's busiest second against S3's limit. |
| `since.findings[].state` | Against the program's run before (or the run `--since RUN` names), by counts: `fixed`, `less`, `more`, `new`, `open` (a `trial` finding: against the program's trial before); joined to a diagnosis by `identity`. A fixed or less one has `savedRequests` (its own requests the run did not send) beside `predicted` (as its plan said it), and `savedText`. The run's time is the run's: `since.change.wallMs`, with `withinNoise` when it moved by no more than the program's runs vary (`noiseMs`, [the band](cli.md#the-fix-loop)): not told from noise, run it again. `since.verdict` says it in a word (`better`, `same`, `worse`, `unclear`), as `run --verdict` exits. `since` is null on a program's first run. |
| `since.change.commandChanged`, `workloadChanged` | The command changed, or the workload grew or shrank ([cli.md](cli.md)): what moved is not counted as a fix. Check the job did the same work. |
| `since.change.sdkChanged` | The SDK, or the checksum headers it sends, changed ([cli.md](cli.md)): a store that refuses a new checksum is failing for that, not the program; `fix` is the setting. |
| `since.change.left` | There only when the run leaves other objects in the store than the run before: `fewer`, `more`, `absent` (of a kind it no longer writes at all) and one `key`. After a fix that only changes how the program reads, its presence means the fix changed what the program writes: look before keeping it. It says which objects stand, not what is in them. |
| `trials[]` | Verdicts under faults (`sonde run --trial -- …`): `standing` is `survived`, `degraded`, `broke`, `untested` or `refused` ([trials](trials.md)). What did not survive is a diagnosis (kind `trial`): why, the request and `at[]`, and the `fix` for the SDK. |

A failed `sonde check` (exit 1) says what to act on in `check -f json` ([schema](schemas/check.schema.json)):
`check.findings[].identity`, each joined to a diagnosis of `show -f json` by `diagnoses[].identities`; a diagnosis
kept on purpose (`expected`) comes after the others.

Times are to a tenth of a millisecond, other figures to six significant digits.

`--all` adds `findings[]` (each finding whole: its operations, each SDK's fix; `diagnoses[].findings` are places in it)
and every operation; it is large on a large run.

## Exit codes

| Code | |
|---|---|
| `run` | the program's own exit code; 64 a usage error; 70 when the command cannot start |
| `run --verdict` | against the program's run before: 0 better, 1 worse, 3 the same, 5 not told (a finding fixed and the run slower past its noise: run it again), 6 the program failed (its own code: `show -f json`'s `run.exitCode`) |
| `show` | 0; 64 no such run; 65 not a run |
| `check` | 0 within budget; 1 over budget or baseline, a new warning, a trial broke, or the program failed |
| `run --trial` | 1 when a trial broke |

All of them: [cli.md](cli.md#exit-codes).

In CI, `sonde check -f github` writes each finding as an annotation at its line ([ci.md](ci.md)).
