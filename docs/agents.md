# For coding agents

sonde tells an agent what a program does to S3, where in its code, and what to change; then whether the change
worked. Two commands, no prompts, JSON on stdout.

## The loop

```sh
sonde run -e demo -o before.sonde -- python3 etl.py   # record (-e demo: the built-in store, no account;
                                                     #  -e NAME or --url URL for yours)
sonde show before.sonde -f json                      # read: diagnoses[0] is the change to make
# make every diagnoses[0].members[].fix (its setting, or its code) at its at[].file:line
sonde run --verdict -e demo -o before-2.sonde --force --since before.sonde -- python3 etl.py   # `verify`: 0 better,
                                                     # 1 worse, 3 the same, 5 unclear, 6 the program failed
                                                     # (may run it again to confirm a time; --once: never)
sonde show before-2.sonde -f json                    # since.verdict, since.findings[].state: what moved
```

One rule: make **every member's fix of `diagnoses[0]`**, each at its own `at[]`, then run `verify` as it is written.
`verify` is the whole next command: sonde (by its path when no `sonde` is on PATH), the store, `--verdict`, `-o` beside the run with `--force` (run again, it writes over the run it wrote), `--since` the
run it is of, and `--data-dir` (and `--config-dir` for `-e NAME`) when they are not the platform's. After a trial that
did not survive, `verify` (and `run --trial`'s `next:` line, the same command) names the scenarios with `--trial=S,…`
instead of `--verdict` and `--since`, and exits as `run --trial` does: 0 survived, 1 broke. A fix out of your
reach (the input's layout, another team's service, the store's setting): leave it, say it in your report, and act on
the next diagnosis; a finding the project keeps on purpose goes in `sonde.toml`'s `[check.findings]`, with why (`"identity" = "the reason"`).

`run` leaves stdout to the program and prints its summary on stderr; read `show -f json`, not text (text may change
in any release). `-o` keeps a handle on the run (`sonde runs` and the app list it too); without it, `show` takes the
newest run of the program here, and refuses (64) when there is none ([which run](cli.md#which-run)). The run before
is the one `--since RUN` names (as `verify` does), else the program's newest run recorded in the same folder, in the
data directory or beside the `-o` file; when there is none, `since` is null and `sinceMissing` (and `run --verdict`
on stderr) says where sonde looked.

The demo store has the buckets `demo` and `demo-large`; a program that uses another creates it first (CreateBucket
works there). Each command starts it afresh.

From a script (no terminal on stdin or stdout) with no endpoint configured, `run` refuses (64) rather than record
through the AWS account its default chain finds: give `-e demo`, `-e NAME` or `--url URL`.

JSON on a pipe is compact (one line), pretty on a terminal. A command asked for `-f json` that fails writes
`{"error": {"code", "message", "hint"}}` on stdout with its exit code ([schema](schemas/error.schema.json)); `code` is
a stable slug (`no-such-run`, `not-a-run`, `bad-flag`, `no-endpoint`, …).

**To judge a program, not only its requests** (50.0): `sonde review RUN` prints a case (its requests by number, code, output);
answer it as it says and hold your answer to the run with `sonde review RUN --answer FILE -f json`
([review](cli.md#sonde-review)). Report `proven` and `evidence` claims; drop the `unproven`, or look again. After
changing the program, run it again and answer `sonde review NEW --since RUN`: which claims are gone (51.0).

A skill file for agents that read them (Codex, Gemini, Claude Code): [`.agents/skills/sonde/SKILL.md`](../.agents/skills/sonde/SKILL.md).

## The fields

From `show -f json` ([schema](schemas/show.schema.json)):

| Field | What |
|---|---|
| `diagnoses[]` | The plan: findings that share a root cause as one change; what is wrong first (`obs.rmw`, a `trial` that broke), then one with a `fix` or an `at` before one with neither, then the one that saves the most time (on the demo store too, its times indicative). Empty: nothing found. `diagnoses[0]` is the next step, all in it: |
| `diagnoses[].kind` | What it is (its headline's; what to change is each member's `text`, display, in English). `kind` is one of the [kinds](cli.md#findings): `obs.hot` (a key read again and again), `obs.small` (small objects one PUT each), `obs.commits` (a table committed to a few rows at a time), `obs.relog` (its log read again at each opening), `obs.deletes` (deletes one at a time), `obs.rmw` (written back with no `If-Match`), `obs.deletedfirst` (deleted before its replacement was written), `obs.earlymarker` (a marker before its data), `obs.polled` (a missing key polled), `obs.throttled`, … `trial` (a fault scenario it did not survive: `sonde run --trial`). Those of data at risk (`obs.rmw`, `obs.deletedfirst`, `obs.earlymarker`, `obs.mixedread`, `obs.siblings`, `obs.firstpage`, `obs.latekeys`, `obs.leftover`, `obs.metalost`, `obs.neverread`, 50.0's) and `trial` save nothing: a loss to prevent, a fault to survive. |
| `diagnoses[].level` | `warn` when one of its findings is a warning (not kept on purpose): what `sonde check` fails on when its baseline did not have it; else `info`. `--all`'s `findings[].level` likewise. |
| `diagnoses[].members[]` | Each of its findings, the headline first: `identity`, `kind`, `text`, `at` and `fix`. Make every member's fix: a diagnosis of small files written one PUT each and deleted one by one is a JSONL batch *and* a DeleteObjects. Requests one after another that the other members' fix leaves fewer than 2 of are no member (38.0). |
| `members[].at[]` | Where its requests were sent from: `file` (relative to `run.cwd`), `line`, `function`, `requests`, and `code`, the line itself; of requests made again and again, the caller of a wrapper in another file first, then the wrapper. Python's boto3, the AWS SDK for JavaScript v3 (CommonJS or ES modules, any Node.js it runs on) and for Java 2 name callers. A caller that is no place in code (an imported log's requester) is `place`. |
| `members[].mend` | Who can make the change (54.0): `who` is `code` (yours to edit), `setting` (of the engine or table `of`, else the bucket) or `library` (`of`'s own requests: nothing to change, no `fix`; leave it) |
| `members[].fix.setting` | When the requests are an engine's or a tool's (SlateDB, DuckDB, rclone, s5cmd, Trino, Hadoop s3a): the one setting to change, `engine`, `key`, `value`, and `where` (`file:line` under `run.cwd`) when the program's folder sets it now. Set `key` to `value` there; no code to adapt. [Which](cli.md#engine-settings). |
| `members[].fix` | Otherwise the change for the run's SDK (`sdk`, `code`), with placeholders (`b` the bucket, `k` the key, `deadline` the program's own wait in seconds): adapt it to the code at `at[]`. Absent when an engine sent the requests and none of its settings acts on it. |
| `why` | What the program was doing: `whole` (45.0: the run from start to exit by `parts[]`, each a `state` with its `ms` and `lines[]`; `quiet`, its longest stretch with nothing done; `processes[]`), `paths` (45.0: `nodes[]`, each function that led to requests under its caller, `requests`, `storeMs`, `ownMs`, `bytes`, `cost`), `own` (its time with no request in flight: `computingMs`, `waitingMs`), `lines[]` (each line's time in flight and its own), `operations[]` (a commit, a read of a table, an upload: `medianRequests` each, `metadata`, `againRequests`, `growth` when each takes more than the one before), `atStore` (what the run, and the first change, come to on a store 25 ms away: `modelled`), `data` (46.1: what became of the bytes read and written, `idleBytes` those that bought nothing), `order` (46.1: what of the requests one after another could go at once, and what has to wait: `modelled`). Read it when no diagnosis explains the time, or to say what a change does past this run ([how](cli.md#what-the-program-was-doing)). Over the program's runs: `sonde runs trend -f json`. |
| `limit` | What limits the run (`kind`: `program`, `firstByte`, `roundTrips`, `concurrency`, `transfer`, `throttled`, `failed`, `unknown`) and its `share` of the run's time: where to look first ([how](cli.md#what-limits-a-run)). With `concurrency`, and with `firstByte` whose requests queued for the pool (40.0: more at once read not to help, the store the limit): `atOnce` (did more at once get more done: `rises`, `flat`, `narrow`); with `concurrency` alone, `fixes` that give the client a larger pool, the fix of an `obs.pool` diagnosis too. |
| `diagnoses[].savesMs`, `savesCost`, `savesRequests` | What acting on it saves after the diagnoses above it, predicted (`savesMs`: time of the run, attributed, the program's own work beside those requests in it (`workMs`, 45.0); all its findings at once; the diagnoses' savings add up to all of them at once). `--all` adds how it was read: `basis`, `simulated` (`low`–`high`, the run replayed without them), `atOnce` (its requests one after another, counted). |
| `diagnoses[].identities`, `expected`, `id` | Its findings' identities (the same finding across runs); `expected`: those the project keeps on purpose (`[check.findings]` in `sonde.toml`), by identity, each with why: leave them alone, do not "fix" them. `id`: the same diagnosis across runs. |
| `verify` | The command that records the program again, in `run.cwd`, as it was run (its store, with `--path-style` and `--ca-file` for a `--url`; `--policy`, `--tls`; `-o` beside it with `--force`, so run again it writes over its own run; `--verdict`; `--data-dir` and `--config-dir` when not the platform's), with `--trial=S,…` naming each scenario of its last trial that did not survive: run it after the change. A secret given as an argument is not kept in the run's file (`…`); `verify` has it as typed only on the machine that recorded the run, and is null elsewhere, said in `verifyMissing`. `verifyArgv`: the same as words, to run with no shell, in `run.cwd` (the working directory the program's own paths are of; run elsewhere, it fails before any request, and writes over no run). |
| `since.findings[].state` | Against the program's run before (or the run `--since RUN` names), by counts: `fixed`, `less`, `more`, `new`, `open`, `gone` (not found, and the run did other work: no fix claimed) (a `trial` finding: against the program's trial before); joined to a diagnosis by `identity`. A fixed or less one has `savedRequests` (its own requests the run did not send) beside `predicted` (its share of its diagnosis's `savesMs`: the fixed ones add up to the plan's), and `savedText`. The run's time is the run's: `since.change.wallMs`, with `withinNoise` when it moved by no more than the program's runs vary (`noiseMs`, [the band](cli.md#the-fix-loop)): within the noise, run it again. `since.verdict` says it in a word (`better`, `same`, `worse`, `unclear`), as `run --verdict` exits. `since` is null on a program's first run, and `sinceMissing` says where sonde looked for the run before. |
| `run.incomplete` | The run did not end whole: sonde was killed as it recorded it, or requests were not written. It gets no verdict and is never the run another is compared with; record it again. |
| `elsewhere[]` | S3 clients of a Python or Node.js program that sent to a store that is not sonde (52.0): `client`, `host`, `place` (the line) and `text`, with how to point it at sonde. What they did is not in the run: no figure or finding covers it. Change the client, and record again. |
| `since.change.commandChanged`, `workloadChanged` | The command changed, or the workload grew or shrank ([when](cli.md#the-fix-loop)): what moved is not counted as a fix. Check the job did the same work. |
| `since.change.sdkChanged` | The SDK, or the checksum headers it sends, changed ([when](cli.md#the-fix-loop)): a store that refuses a new checksum is failing for that, not the program; `fix` is the setting. |
| `since.change.limit` | Where each run's time went, earlier then this run: `programMs` (of it, in requests that waited for the program: `programInMs`), `firstByteMs`, `transferMs`, `throttledMs`, `failedMs` (as `limit.parts`; they add up to its `wallMs`). Which part a fix moved. There only when both runs' times are known. |
| `since.change.steps[]` | The two runs step by step (45.0), what moved the most first: `kind` (an operation's, or a state of `why.whole`), `on`, `before`, `after`, `ms`, `moved` (`faster`, `slower`, `new`, `gone`). |
| `since.change.left` | There only when the run leaves other objects in the store than the run before: `fewer`, `more`, `absent` (of a kind it no longer writes at all) and one `key`. After a fix that only changes how the program reads, its presence means the fix changed what the program writes: look before keeping it. It says which objects stand, not what is in them. |
| `trials[]` | Verdicts under faults (`sonde run --trial -- …`): `standing` is `survived`, `told` (data missing, exit 0, but it printed of it), `leftovers` (whole, with objects more it never reads), `degraded`, `broke`, `untested`, `unclear` (what it left could not be compared) or `refused` ([trials](trials.md)). `data` (of `denied`, `crash` and `two-copies`): what the store was left with against a clean run's, `wrong[]` each try that left it otherwise. What did not survive is a diagnosis (kind `trial`): why and the request (its member's `text`), `at[]`, and the `fix` for the SDK. |

A failed `sonde check` (exit 1) says what to act on in `check -f json` ([schema](schemas/check.schema.json)):
past `[check.findings]`, `check.findings[].identity`; past its baseline, `since.findings[]` whose `state` is `new` or
`more`; each joined to a diagnosis of `show -f json` by `diagnoses[].identities`; a diagnosis kept on purpose
(`expected`) comes after the others. `check` with nothing to hold the run to (no baseline in this data folder, and no
limit in `sonde.toml`) exits 64: `sonde check --init` writes the limits.

Times are to a tenth of a millisecond, other figures to six significant digits.

`--all` adds `findings[]` (each finding whole: its operations, each SDK's fix; `diagnoses[].findings` are places in
it), every operation, how the run was recorded (`run.url`, `policy`, …), each diagnosis's `also` and its headline's
`text`, and the figures behind the app's panes: `signals` (failures by kind, retries, the most in flight, first byte,
sizes, statuses, prefixes' busiest seconds), `waiting`, `time`, `tail`, `headroom`, `ledger` (each caller's requests,
bytes, time, cost and findings), `whatIf`, `month`, `cost`. It is large on a large run.

## Exit codes

Every code, in one table: [cli.md](cli.md#exit-codes). `run` exits as its program did; with `--verdict`, as the loop
above says.

In CI, `sonde check -f github` writes each finding as an annotation at its line ([ci.md](ci.md)).
