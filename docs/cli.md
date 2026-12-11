# CLI

`sonde` is the CLI. `sonde help <command>` lists every flag.

## Common

| | |
|---|---|
| Global options | `--config-dir` (`$SONDE_CONFIG_DIR`), `--data-dir` (`$SONDE_DATA_DIR`) |
| Store options | `--url` (an ad hoc endpoint, `adhoc`), `--region` (else an AWS URL's, `s3.<region>.amazonaws.com`; else `AWS_REGION`, `AWS_DEFAULT_REGION`; else us-east-1; `endpoints add` takes it so too), `--path-style`, `--ca-file`. Not on commands that only read files. |
| The demo store | `-e demo` wherever an endpoint is taken (`replay`, `bucket`, `layout`, `endpoints test`, `run`, `run --listen`): the built-in store, in sonde's process for the command's duration and fresh each time, with buckets `demo` (folders, versions, delete markers, stale uploads), `demo-large` (100 000 keys) and `demo-layouts` (SlateDB, Iceberg, lakeFS and Woodpecker layouts). No account; it answers as S3 does ([where not](probes.md#the-demo-store)); its times are indicative. An endpoint configured as `demo` is that one instead. |
| `-f`, `--format` | `text` (default) or `json`; `check` also writes `markdown` and `github`. A command that writes only text has none. JSON is indented on a terminal, one line otherwise. With `-f json` a command that fails writes `{"error": {"code", "message", "hint"}}` on stdout, with the same exit code ([error](schemas/error.schema.json); `code` is stable, `message` and `hint` are display text). |
| Confirmation | What changes a store or deletes runs (`runs prune`, `bucket abort-uploads`, `bucket lifecycle`, `replay`) is a dry run, exit 4; `--yes` does it. `bucket abort-uploads` and `bucket lifecycle` do what their dry run showed, and nothing without one ([below](#buckets)). |
| Streams | The answer on stdout; hints, progress and the summary of `run` and `import` on stderr. Ctrl+C cancels the running job. A failed request prints its error, request id and the request line from the log. Keys, commands and other text sonde did not write reach the terminal with their control characters written out (`\e`, `\x07`, `\u{9b}`): a key cannot set the window's title or move the cursor. JSON escapes them as JSON does (`\u007f`, `\u202e`). A closed standard output (`sonde check \| head`) ends the output, not the command: the exit code is the command's own. |
| A run argument | A path or a name, resolved in order: a file; `runs/<name>[.sonde]`; `runs/trials/<name>` (e.g. `20261108-073328-etl.slowdown`). Not found: usage error naming where it looked. |
| Which run | When none is named: [below](#which-run). |
| A program | `--name`, else `sonde.toml`'s `[program] name` for the program it `runs`, else what the command runs: the script an interpreter runs (`etl` for `python3 etl.py 5`), a module (`pytest` for `python -m pytest`), the command a shell is given (`aws` for `sh -c 'aws s3 cp …'`), a container's image (`aws-cli` for `docker run amazon/aws-cli …`), else the program (`load` for `./load --all`; `python3` for inline code, `python3 -c …`). Its arguments are not part of it: a run with others is another run of it, and the [fix loop](#the-fix-loop) says the command changed. Runs, baselines and trial verdicts go by it. |
| Size | Runs are streamed and analysed once; `show --since` reads one run at a time, so two cost what one does. Memory grows with the requests ([what a million cost](dev/performance.md#large-runs)). |
| `.index.jsonl` | All that is kept beside the runs, one file per runs folder: each run's counts, its trials' verdicts, its exit code and title; each program's baseline, findings and trial history; the files imported in the app; where each `import s3://` got to ([how](dev/architecture.md#a-recording-and-what-is-read-from-it)). A run that cannot be read is listed with `!` (`unreadable` in JSON). |

### Which run

When none is named, `show`, `share` and `check` take:

1. the newest run of `[program] name`;
2. else the newest recorded in this folder (the run's `cwd`).

None is a usage error (64), never another folder's run: name the run (`sonde runs` lists them).

Only runs from `run` count (never a replay, import or trial), in the runs folder or written elsewhere with
`-o` (as `sonde runs` lists them). `check` says which it took. A `sonde.toml` is applied only to its own program's
runs (by its name, else recorded in its folder or below): `check` of another's says so and leaves its `[check]` out
(one given with `--config` is applied).

## Record

| Command | Does |
|---|---|
| `sonde` | Three lines: the tour, a real run, where to read more. |
| `sonde run [-e E \| --demo] [--policy P] [--tls] [--no-callers] [--name N] [-o FILE [--force]] -- CMD…` | Runs `CMD` against a local endpoint that re-signs and records its S3 requests ([recording](recording.md)). A program's first run prints the summary as `show` does. A run again says what changed since the program's run before ([fix loop](#the-fix-loop)), not the whole plan: the head line, where the time went, the figures that moved, each finding fixed with what it saved, each diagnosis still there on a line with its first code line (`· open … (at etl.py:18 main) · and 2 findings beside it`; one of them that moved, less or more, a line too), each diagnosis with a new finding in full; then `run: FILE`, with `(the whole plan: sonde show)` when there is a plan. When nothing was sent, how to point the program's own client at sonde, that client first. Exits with the command's status (128 + signal; 143 when sonde is sent SIGTERM, said as such). With no endpoint configured and none given, on a terminal it goes where an AWS SDK would: the default credential chain and region (`AWS_REGION`, the profile's, else us-east-1; `AWS_ENDPOINT_URL` if set), said on stderr; from a script or an agent (stdin and stdout not a terminal) it is refused (64), naming `--demo`, `-e NAME` and `--url URL`, so no run reaches a store nobody named. The command is kept in the run with what reads as a secret replaced, as `share` does (`--password=…`). An unknown option before `--`, or no endpoint and no AWS credentials, is a usage error (64); a command that cannot start leaves no run (70). |
| ↳ `-o FILE` | Without it: `runs/<time>-<name>.sonde`, named by the program. With it: the run there. A file there is refused (64) unless `--force`. Recorded beside it and put in place at the end: two runs given one file each keep their own (the second under a fresh name, said). |
| ↳ `--verdict` | Exit with the run against the program's run before ([fix loop](#the-fix-loop)), not the command's status: 0 better (a finding fixed or less, or the time down past the [noise](#the-fix-loop); nothing worse), 1 worse (a finding new or more, a kind of failure too, or the time up past the noise), 3 the same, 5 not told (a first run, the command or the workload changed, nothing recorded, or a finding fixed while the time rose past the noise: said why on the next line), 6 the command failed (`verdict: none, the program failed (exit N); sonde exits 6`; its own status is `run.exitCode` in `show -f json`); said on stderr as `verdict: …`, and in `show -f json` as `since.verdict`. On the program's second run the noise is the room `check` allows one run (a tenth of its time and 50 ms). `show -f json`'s `verify` has it. Not with `--trial`, `--fault` or `--listen` (64). |
| ↳ `--demo` | `-e demo`, [the demo store](#common): a first run with no account, or a CI check of requests and findings with no secrets. Without a command, the tour: a small export job (written to `<data>/tour/export.py`) played by sonde as boto3 sends it, recorded and shown with its finding, the line that sent it and the fix; then the job with that fix (`export-fixed.py`) recorded again, ending `✓ fixed … (… attributed)`. Two runs of program `tour` (with `-o FILE`, the fixed one beside it as `FILE-fixed.sonde`, refused when there as `FILE` is). The app's welcome demo runs the same job (`sonde demo-job export.py`, played in the app), opens its run on the finding, and *Apply and run again* writes the fix into `export.py` and runs it again. |
| ↳ `--policy allow\|no-delete\|read-only` | What the program may do: [what each refuses, and which applies](recording.md#what-a-recorded-program-may-do). |
| ↳ `--tls` | Also serve TLS, with a certificate the program is told to trust (`[record] tls = true`). |
| ↳ `--no-callers` | Do not name the code line that sent each request (named by default where the language allows, [below](#which-code-sent-a-request)). |
| ↳ `spark-submit`, `flink run` | Given s3a's endpoint on their command line ([recording](recording.md#spark-flink-trino-and-hadoop-s3a)). |
| ↳ `docker run`, `podman run` | Given the host's network and sonde's variables ([recording](recording.md#what-the-program-is-given)). |
| `sonde run --trial [--fault S …] -- CMD…` | The clean run (its head line alone), then one per fault scenario, each with a verdict on a line ([trials](trials.md)); then what did not survive, each a finding in full (why, its line of code, the fix), and one line naming the trials' runs (`sonde show …/trials/<run>.<scenario>.sonde`). `{trial}` in the command and `SONDE_TRIAL` are `clean`, then the scenario's name. A program that writes with neither in its command nor `SONDE_TRIAL` in every key it wrote is not tried (77): every run would write to the same place ([what runs](trials.md#what-runs)). A failed or interrupted clean run is not tried. Ctrl-C / SIGTERM ends the trial (130 / 143), no verdict for the interrupted scenario. Exit: the command's status if not 0, else 1 if a trial broke. A run to a path that holds a run first removes that run's earlier verdicts and trials; the program's history of them is kept. |
| ↳ `--same-place` | Run the trial though every run writes where the clean run wrote (warned once); not on the demo store, which is not asked. Without `--trial` or `--fault`: a usage error (64). |
| ↳ `--fault S` | Repeatable: `slowdown`, `error`, `skew`, `lost-answer`, `fail-complete`, `complete-500`, `cut-body`, `slow-first-byte`, `lost-race`, `stale-list`, `slow`, `s3-limits`, or a `sonde.toml` scenario. `slowdown:N` / `error:N` (1–5) fail the first N attempts. |
| `sonde run --listen [ADDR] [--allow-remote] [-e E] [--policy P] [--tls] [-o FILE]` | No command: the same endpoint, standing (default `127.0.0.1:9000`), for a program started elsewhere: prints the variables to set, then each request; its summary at Ctrl-C. Loopback only unless `--allow-remote` (then anyone holding the printed keys; else 64). |
| `sonde import s3://B/PREFIX [-e E]` | Production from its S3 access logs or CloudTrail files (GET and LIST only, no proxy): what arrived since the last import of that prefix (the first, the last day's), a run of program `logs of s3://…` (history, baseline, `check`), then shown. Where it got to is kept; an upload not completed yet waits (up to a day of the logs' time) and is read with the import that completes it. Exit 70 when the logs cannot be listed, none could be read, the prefix holds no files or none is a log; nothing new since the last import is said, exit 0. |
| `sonde import FILE\|FOLDER [-o FILE [--force]]` | An S3 access log, CloudTrail (`{"Records": …}` or one event a line), HAR or OpenTelemetry trace (OTLP JSON: `{"resourceSpans": …}` or one a line; an SDK's S3 calls), gzipped or not, as a run. A folder is every file under it, in name order, as one run. Read as a stream, whatever its size ([how](recording.md#production-traffic-access-logs-cloudtrail-har-traces)); a gzip file of more than 64 GiB of text is refused, a line of more than 32 MiB counted as unreadable. Skipped lines and events (not requests, unreadable, a HAR's other hosts, another service's CloudTrail events, a trace's other spans) are counted on stderr. Named by the file (its stem; a folder's by the folder). Whole-second log times are spread evenly over their second (`wholeSeconds` in the header, a line in `show`), so in-flight counts, the waiting, "one after another" and a throttling finding's rate are not given. Times not recorded (CloudTrail) are "—". Upload parts with no create in the file are not "never completed". A HAR's `timings.wait` is the first byte; its status 0 (aborted, blocked) is no answer, and not priced. |
| `sonde replay RUN [-e E …] [--bucket A=B] [--prefix P] [--yes] [-o FILE] [-f json]` | A dry run (what it would send, where), then with `--yes` re-enacts a run on another endpoint (default: `--url`, or the only one configured) under a prefix of its own (never on the recorded keys; what the run read and had not written is written there first), compares every answer, lists what the program relies on with the store's verdict on each and whether the program fits the store (fits, caveats, breaks: one line, its reasons under it; `fit` in JSON), and each store's request cost; then removes what it wrote under its prefix (objects, unfinished multipart uploads, and on a versioned bucket every version and delete marker, each listing followed to its last page; exit 70 if anything remains). Exit 1 when the program will not run on the store as it is (its fit says so: the store refuses what it sends, or answers it otherwise; a check the store does not make, such as a checksum it does not verify, is a caveat), else 2 when an answer differs. Several `-e`: replayed on each at once, side by side; exit 70 for a store it could not replay on. [Recording](recording.md#replay-on-another-endpoint). |

## Read a run

| Command | Does |
|---|---|
| `sonde runs [-f json]` | Runs, newest first, with those written elsewhere with `-o` (by their path; never pruned): program (name, else command; cut in the middle to the terminal's width), the client that sent its requests (from their user agents: `boto3`, `Lance`, `Iceberg (pyiceberg)`; two when each sent a tenth), requests, duration, errors, the program's exit code (blank when not known: `run --listen`, a replay, an import; a table leaves the column out when none is known), worst trial verdict. |
| `sonde runs prune --keep N [--yes]` | Delete all but the newest N (baselines kept), each with its trials' files (each said, `with trials/NAME`): a dry run (exit 4 when it would delete any), then `--yes`. |
| `sonde show [FILE] [--since RUN] [--requests] [--errors] [--all] [--by DIM] [--app] [-f json]` | The summary, the whole plan (`run` says it on a program's first run): head line (requests, and operations when they are not nearly the requests; SDK, endpoint, duration, cost from a cent and [a month](#money-a-month), errors, not found); where the time went (`time 1.13 s: your program's own …`: the program's own, the round trips with their count and median, the bytes when moving them took most; said indicative on the demo store; a trial's requests sonde held or answered said apart; not for an import nor a run with no command, `--listen`); the diagnoses, what is wrong first (a warning that saves nothing: a lost update, a trial that broke), then those that save the most time, then money, then requests (on the demo store, whose times are indicative, money then requests, and requests one after another are no warning): a finding that shares a root cause with a diagnosis's headline (half of each one's objects the other's) is one with it, with one saving (time of the run, money beside it from a cent, a month's too) and one fix; diagnoses are taken greedily, the best first, and each saving is what it adds after those above it (`after the changes above`, when less than alone), so they add up to their total; requests one after another join the diagnosis that owns them (`and send the other N requests 8 at once`), unless at once saves more than its headline. The first in full (its saving, its other findings each with its first code line and its own fix, code lines `at file:line`, the fix for the detected SDK), the others a line each with their first code line (`--all`: each in full); with two diagnoses or more, their total, `in all (N findings): …`; one table by kind of request (requests, errors, p95, waiting and its share, cost share from a cent; `*` under 20 requests when others have more; none for a run of fewer than 10 requests but with `--all`); the change since the program's run before. First, [what limits the run](#what-limits-a-run); a busy prefix near throttling; with `--all`, the slowest requests and a table by caller. |
| ↳ `--all` | Each operation on its line first; the table with p50 and max and every kind; the four signals (rate, errors, latency, bytes), first byte, cost and the prefixes past half of S3's request limit. |
| ↳ `--requests` | Each request on its line, then the summary. Past 2,000 lines: the first and last hundred and a count (`--all` prints all). `-f json`: the requests whole, left out otherwise. |
| ↳ `--errors` | Only the operations (or `--requests`) that failed, no summary (JSON: `operations`, `requests`; the summary stays the run's). |
| ↳ `--since RUN` | The change since RUN in place of the run before: requests, waiting and cost; each kind of request that moved (unchanged ones counted); each finding fixed, less, more or new ([fix loop](#the-fix-loop)), read only (the program's kept findings are not changed). Two runs of different programs compare by figures only; a run that failed or recorded nothing, likewise (said). The endpoints named when they differ. `-f json`: `since`. |
| ↳ `--by kind\|prefix\|size\|caller\|key` | The requests split instead of the table by kind: requests, errors and share, p50, p95, p99, waiting share (not for an imported log, whose waiting is not known), cost per group (most waiting first; past 12, `other`); `-f json` adds each group's bytes sent and read (`bytesUp`, `bytesDown`). `caller`: the code that sent them; an imported log's, who sent them (the access log's requester, the CloudTrail identity). `key`: each object (bucket/key; a listing, its prefix), the hot keys first. Size bands: `0 B`, `< 64 KiB`, `64 KiB-1 MiB`, `1-8 MiB`, `8 MiB+` (the larger of sent and received). Then one sentence: where the slow requests (the slowest tenth, at or over p90; 3 at least) concentrate, narrowed by prefix, size or kind when one holds most of them, and where the cost does (`80% of the slow requests (over 120 ms) are under b/wal/, over 8 MiB.`). A group is named when it holds half of them and 1.5× its share of the requests. `-f json`: [show-by](schemas/show-by.schema.json). |
| ↳ `in all (N findings)` | The findings' total: the run recomputed without the requests they name (findings naming none are left out, and the line says which count). |
| ↳ `-f json` | What an agent acts on, its size not growing with the run: `run` (when, where, the command, its exit code and time), `summary`, `limit` (`kind`, `share`), `diagnoses` (each `id`, `kind`, `level`, `identities`, what it `savings`, `expected`, and `members`: each finding with its `text`, its code lines `at[]` (`file`, `line`, `function`, `code`, `requests`) and its `fix` for the run's SDK), `since` (null on a program's first run, `sinceMissing` then says why: `no run before of this program in <runs folder>`; each finding said once, in `since.findings`; the kinds and prefixes that moved with `--since`), `verify` (the command that records the program again and tells the verdict, as it was run: `--url URL`, `-e`, `--verdict`, `--data-dir`/`--config-dir` when not the platform's, a trial's `--same-place` and `--fault`s, and a run written with `-o` beside it under the next name), `trials`. No display phrases; times to 0.1 ms, other figures to 6 significant digits. `--all` adds the rest: `operationsTotal`, `waiting`, `cost`, `month`, `time`, `tail`, `headroom`, `ledger` ([what limits a run](#what-limits-a-run)), `whatIf`, `signals` (retries, throttling and the store's other signals), each diagnosis's `text` and readings of its saving, how the run was recorded, `findings` (each whole: its operations, each SDK's fix) and every operation; `--errors` the failed operations; `--requests` the requests, streamed. Every field: [show](schemas/show.schema.json); what an agent reads: [agents.md](agents.md). A trial's run says first that its faults were sonde's. |
| `sonde check [FILE] [options] [-f json\|markdown\|github]` | A run against a budget, a baseline and its trials. Exit 1 when its program failed, nothing reached sonde, over budget, over the baseline, or a trial broke. [Details](#sonde-check). |
| `sonde share [[BEFORE] FILE] [--baseline FILE\|auto\|URL] [-o FILE [--force]] [--redact]` | One HTML file (default `./<run>.html`; refused when there unless `--force`, as every `-o` file is): the app's views read-only — figures, findings, operations, output, the Time pane with every chart, a request in full — the viewer and the run in the file, nothing fetched (it opens from a disk as from a web server); it holds what the run holds, so share it as you would the run. Titled by the program. Two runs, or `--baseline` (as `check` takes it): it opens on what changed (the app's Compare: figures before and after, kinds and prefixes that changed, the two over time, latency, findings gone and new). `--redact`: bucket and key names become tokens (same name, same token; layout names, extensions, dates and short or zero-padded numbers kept, [an id made of digits not](security.md#shared-runs)); only the headers analysis reads kept, what names a thing in them a token (a copy's source, a caller, a call id) and a user agent its SDK or engine alone; other headers, bodies, URLs, request ids, output, arguments and the compared run's file name dropped. |

### sonde check

| Option | |
|---|---|
| `--max-requests N`, `--max-waiting T`, `--max-errors N`, `--max-transfer SIZE` | Budget. Times as `2s`, `250ms` or ms; sizes as `10GiB`, `500MB` or bytes (the bytes the store sent, a 5xx's aside). An error is a request that failed after its retries (a 503 retried into a 200 is none; a miss is none). |
| `--baseline FILE\|auto\|https://…\|none` | The run is held to its requests, waiting, cost and errors with `--tolerance` of room, and to no warning it did not have. `auto`: the baseline set for the run's program (in the index, shared with the app). A URL is fetched (CI artifact, presigned). `none`: no baseline, not sonde.toml's either. A file that is not there, or an `http://` URL: 64. |
| `--set-baseline` | Make this run its program's baseline, in the runs folder or written elsewhere with `-o` (refused for a run that failed: 64): it checks nothing, fetches no baseline, and says what it set (`baseline for `NAME`: FILE`). |
| `--tolerance PCT` | Growth allowed over the baseline (10; 0 or more). |
| `--config FILE` | Default: `sonde.toml` here or in a folder above, up to the repository root. Its `[check]` takes each option above by its name (`max-requests = 5000`, `max-waiting = "2s"`, `baseline = "auto"`); flags win. |
| `[check.findings]` | `sonde.toml` only (`check --init` writes it): the findings the project knows, each with its count (`"obs.hot\|data/conf.json" = 12`). A finding of another identity, or one whose count rose, fails the `findings` row (with the baseline's new warnings, said on this one row in text, markdown and GitHub output; JSON keeps both) (`check.findings` in JSON: each `identity`, `count`, and `known` when it grew); judged as a budget, by counts alone (to the unit under 100, past a hundredth from there), requests one after another and throttling past a fifth more (their count moves with the timing): a count the project wrote is held as written, not by the fix loop's chance between runs. Known findings the run has none of, or less of, are said (`2 known findings are gone or fewer: tighten [check.findings] (…)`, `check.loose` in JSON). |
| `expect` | `sonde.toml` only: findings kept on purpose, each with why, `{ "obs.hot\|data/conf.json" = "rewritten by the scheduler", "obs.listed" = "…" }`: a finding's `identity` (as `show -f json` and the app's "Copy as expected" give it) or a kind for all of it. An entry names a finding as the [fix loop](#the-fix-loop) does: one about several buckets by any bucket of it. Never a new warning; `show`, `run` and `check` say the reason with the finding (`expected` in JSON). |
| `SONDE_REPORT_URL` | `-f markdown`: the link the comment ends with (the HTML report), from the environment (the Action sets it). |
| `--init` | Write a `sonde.toml` (or `--config`'s file) this run passes: its program (`[program]`, so `check` holds that program's runs and no other's in the folder; a file imported is no program's, refused, 64, pointing to `import s3://`; nor is the tour's (`sonde run --demo` alone: refused, 64, and passed over when no run is named); a run of no command, a proxy left listening, is written with no `[program]` and no `baseline`, so `check` holds the folder's latest run, a proxy's recorded in the folder `run --listen` was started in), waiting commented out beside its measured value, `baseline = "auto"` (the run becomes its program's baseline when it has none, so requests, errors and cost are held against it with `--tolerance` of room, and no budget repeats it; a run of no program has no baseline, so it gets `max-requests` with `--tolerance` of room and `max-errors` the run's errors), and the run's findings with their counts (`[check.findings]`: a later run with another finding, or more of one, fails; a connection opened for each request, `obs.connections`, is there or not, counted 1), but a fault in what the program does (a read written back, `obs.rmw`): never known, said, so the check fails until it is fixed (`notKnown` in JSON). No trials. A run over the baseline its program has: the file is written, and said to fail (`over its baseline (requests, …)`, `overBaseline` in JSON), as `check` will. Refused (64) when the file is there, for a run that failed or sent nothing, or with a budget flag or `--baseline` (it writes the run's: edit the file). Prints the workflow step with the run's own command and store (`run-args: -e NAME`, `--url URL`, as the run was told it), `uses: hxddh/sonde@vN` at this sonde's major version; `-f json`: the same as JSON ([check-init](schemas/check-init.schema.json)). |

- Text and JSON say each figure `within` or `over` (by how much, `+23%`, over its limit or the baseline's figure);
  markdown says a figure over its baseline in bold, `past the N it may use`. A trial is `survived`, `degraded`,
  `broke`, `untested` or `refused`, as `run --trial` says it. Output names the run and program first.
- Closing verdict, in every format: `within budget`, `within its baseline`, `within budget and its baseline`,
  `over budget`, `over its baseline` or `over budget and over its baseline`, then `, and broke under a trial`.
  Trials alone: `broke under a trial`, `did not break under its trials`, or `nothing was tried`; nothing at all:
  `nothing checked`. A program that failed comes first: `the program failed (exit 3); within budget` (alone when
  nothing was checked). A run of no request fails as `nothing reached sonde`, against a budget or a baseline (its
  client went around sonde; `run` says so too).
- A run that retried or was throttled says so after its rows, against its baseline: `retried 3 → 15 times, throttled 0 → 12 (503 SlowDown, 429)`.
- No baseline set yet: the budget alone decides; said in every format: `no baseline yet` on stderr and in the verdict, `noBaseline` in JSON, a quoted line in markdown, a `::warning` with `-f github`. A baseline of another program is named on stderr.
- Over a baseline for several runs: since which run, and the commits around it (`git`, else `GITHUB_SHA`), once (`over the baseline since a1b2c3d, 2 runs ago; within at 9f8e7d6`; this run the first past: `the run before, at 9f8e7d6, was within it`).
- `-f json`: `run`, `program`, `programNamed` (it has a name of its own), `check` (rows, each with `ok`), `trials`, `passed` (whole check), `verdict`, and when they apply `reason`, `programExit`, `since`, `noBaseline`, `change`, `verify` (the command that records the program again, as `show`'s) ([every field](schemas/check.schema.json)). `-f markdown`: a pull-request comment ([what it says](ci.md#the-comment)). `-f github`: Actions annotations, findings on the line that sent their requests.
- `--baseline auto` with none set and no budget: nothing checked, exit 0. Usage error (64): nothing to check (no
  budget, baseline or trials); `--tolerance` without a baseline; a `sonde.toml` that does not parse or has an unknown key.

## Buckets

| Command | Does |
|---|---|
| `sonde bucket size -e E -b B [-p PREFIX]` | What a bucket holds and why it is so big: versions, classes, prefixes, sizes, incomplete uploads. |
| `sonde bucket uploads -e E -b B [-p PREFIX] [-f json]` | Incomplete uploads: bytes, age, cost (stale past 7 days), or that there are none; the lifecycle verdict; a `next:` line with the command that aborts them or adds the rule. |
| `sonde bucket abort-uploads -e E -b B [-p PREFIX] [--older-than-days N] [--yes [--plan ID]]` | A dry run: the uploads it would abort, kept as a plan; with `--yes` aborts those ([confirming](#confirming-a-dry-run); audited). |
| `sonde bucket lifecycle -e E -b B [-p PREFIX] [--days 7] [--yes [--plan ID]]` | Adds an AbortIncompleteMultipartUpload rule, the bucket's other rules kept: a dry run (its rules and the one to add, each in a line), then `--yes` writes that document ([confirming](#confirming-a-dry-run); audited). |
| `sonde layout -e E -b B [-p PREFIX] [--kind K] [--at RFC3339]` / `--dir PATH` | Detects and decodes a layout (`slatedb`, `iceberg`, `lakefs`, `woodpecker`, `turbopuffer`, `warpstream`, `generic`); `--kind` on a prefix that is not that layout says so, exit 4; `--at` gives the state at a time. |
| `sonde endpoints list` / `test [ID]` / `add ID [URL] [--profile P] [--replace]` / `remove ID` | Endpoints. `remove` takes one out of config.toml (its runs are kept). With none configured, `test` tests what `run` records through (the AWS default credentials and region). `add` refuses an id taken (64) unless `--replace`; it takes `--region`, `--path-style`, `--ca-file`; credentials from a profile or the default chain, never the command line. With `--profile` and no URL: the profile's `endpoint_url` and region, as an SDK reads them. `test` closes with a `next:` line: `run -e ID` and the probes when it answered; when it did not, by what failed (nothing answered: the address; the keys refused: the credentials; else the URL and `--path-style`). |
| `sonde endpoints test [ID] --probes BUCKET [-f json]` | The [compatibility probes](probes.md), each with its verdict next to AWS's: **pass**, **fail** (a guarantee broke), **differs**, **unsupported**, **error** (could not run), **skipped** (needs a bucket of its own); what did not pass says why in its row. Writes and deletes under `sonde-probe/` in BUCKET (naming it is consent) and removes what it wrote; audited; then a `next:` line to replay a run there. Exit 1 when one failed, 2 when one differs, 70 when they could not run. |

### Confirming a dry run

`--yes` runs the plan the same command's dry run kept ([why](security.md#one-safety-model)), so a script runs both:

```sh
sonde bucket abort-uploads -b B || [ $? -eq 4 ]   # the dry run: 4 when it lists uploads, 0 when none
sonde bucket abort-uploads -b B --yes             # aborts what it listed; nothing to abort, exit 0
```

- The same command: endpoint (and its URL), bucket, `-p`, `--older-than-days` or `--days`. The latest dry run of it
  is the plan; `--plan ID` (the id the dry run prints) refuses any other.
- Exit 77 and nothing changed when there is no dry run to confirm, it is older than 10 minutes, it already ran, or
  the bucket is not as it showed: a listed upload gone or with other parts, another lifecycle configuration. Run the
  dry run again.
- An upload the dry run did not list (begun or come of age since) is left, and said on stderr.

## More

| Command | Does |
|---|---|
| `sonde completions SHELL` / `sonde man DIR` | Shell completions (`bash`, `zsh`, `fish`, `powershell`, `elvish`) to stdout; the manual pages (`sonde.1`, one per command) into `DIR`. Neither is listed in `--help`. The CLI's archives carry both (`completions/`, `man/man1/`); `install.sh` puts the pages beside the binary (`share/man/man1`). |

## Exit codes

| Code | Meaning |
|---|---|
| 0 | Done; nothing to report |
| 1 | A probe failed (a guarantee broke), or a layout has errors; `check`: the program failed, nothing reached sonde, over its budget or baseline, or the run broke under a trial; `run --trial` when a trial broke; `run --verdict`: worse than the program's run before; `replay`: the program will not run on a store as it is (its fit) |
| 2 | Probes behaved differently from AWS (and none failed); a replay answered differently |
| 3 | `run --verdict`: the same as the program's run before |
| 4 | Findings worth attention: stale uploads or no abort rule, layout warnings, no layout found (`-f json`: `[]`), a dry run |
| 5 | `run --verdict`: not told against the program's run before (none, the command or the workload changed, nothing recorded, a finding fixed and the time up past the noise) |
| 6 | `run --verdict`: the command failed (its own status in `show -f json`'s `run.exitCode`) |
| 64 | Usage or configuration error (`run` with no store named from a script, an unknown command or option too, and a value sonde cannot take: `layout --at`, `--kind`, no `--bucket`; `replay --prefix /`; `--help` and `--version` exit 0) |
| 65 | Bad data: not a run (no header, another format version, a bad line in its middle), an imported CloudTrail document cut short (said where), or an import with nothing in it (an empty file or folder, a log of no S3 requests). A torn last line or a cut gzip stream is read up to the cut (said on stderr) |
| 70 | The operation failed (connection, credentials, permission); probes that could not run; a replay could not remove what it wrote; a change made whose outcome the audit log could not take (said on stderr); `show --app` could not open the app; `endpoints add` or `remove` could not write `config.toml` |
| 77 | Refused by sonde before anything was changed: an endpoint it protects; a `--yes` with no dry run to confirm (none, older than 10 minutes, already run), or whose bucket changed since its dry run; `run --trial` after its clean run, before any run under a fault, when every run would write to the same place |
| 130, 143 | `run --trial` interrupted by Ctrl-C or SIGTERM (`run` otherwise exits as its command did, but with `--verdict`) |

## In CI

[The GitHub Action, the comment, and the same in any CI](ci.md); `sonde.toml`'s tables:
[configuration](configuration.md#sondetoml). Without an artifact kept from the main branch: set a baseline with
`sonde check --set-baseline` (or in the app) and keep the data directory between jobs (a cache).

## Which code sent a request

sonde reads an `x-sonde-caller: file:line function` header (never forwarded), the SDK and version from the user
agent, and the trace from `traceparent`. `sonde run` adds the header before signing (off: `--no-callers`, or
`[record] name-callers = false` in `sonde.toml`), naming the program's first own frame and, when the frame after it is
the program's own in another file (a wrapper of the SDK's call), that one too (`lib/store.py:4 get < job.py:4 load_conf`);
work handed to a thread pool (boto3's transfer manager) is named by the line that handed it. A finding of requests made
again and again (`obs.hot`, `obs.serial`, `obs.small`, `obs.deletes`, `obs.headget`) names the wrapper's callers first,
the lines to edit, then the wrapper; others name the line that sent the request. A Java frame's file (`Job.java`) is
looked for under the run's folder and a build's sources (`src/main/java`, `src/main/kotlin`, …) to show its line:

| Language | SDK | How |
|---|---|---|
| Python | boto3 / botocore | a `sitecustomize` first on `PYTHONPATH` (a program's own still runs); it imports nothing until the program imports botocore |
| Node.js | AWS SDK for JavaScript v3 | `NODE_OPTIONS=--require …/sonde-caller.cjs`: a middleware on each client, in CommonJS and ES modules (`import`) alike, on any Node.js the SDK runs on (no flag but `--require`: Node.js loads the SDK as CommonJS either way); not in a program bundled into one file |
| Java | AWS SDK for Java 2 | `JAVA_TOOL_OPTIONS=-javaagent:…/sonde-agent.jar`: a global `ExecutionInterceptor`, only when the SDK is on the class path (not a Spring Boot jar's own loader) |

The Java hook's sources are in `hooks/java` (`build.sh` rebuilds its jars). Other SDKs can add the header with their
own request hook. The hooks are written whole (a file renamed into place) and only when changed, so runs at once
never load half of one.

## Findings

Each finding is one of these kinds (`kind` in JSON, what `[check] expect` names), with what it saves (requests, time,
money a month), the line that sent it and the fix. The time a finding saves is its requests' part of the waiting,
attributed (`≈273 ms of 739 ms attributed`; `basis: derived` in JSON), of the run's one time: its program's, start to
exit, as its head line, `since` and `runs` say it (a run sonde did not run, an import's or a replay's: its requests' span,
first to last, named so once on its head line). Each
moment with requests in flight split evenly among them (alone, a request's own time; one of eight at once, an eighth); a poll saves none, its loop waiting as long. Requests whose bytes are read still, in fewer requests (`obs.smallreads`), save their round trips alone: each one's part up to its first byte, not the time its body took to arrive (all of it when the run does not say when the first byte came). Small files written as fewer (`obs.small`) save at most their whole waiting: a PUT's first byte comes once its body is sent, so its upload is not told apart (for objects under 64 KiB, a small part).
Beside it, a modelled range of what the run would take without them ([replayed](#what-limits-a-run)).
The findings' fix: the [engine's setting](#engine-settings) when an engine sent its
requests, else the code for the SDK that sent them (boto3, Java, Go, JavaScript, Rust's object_store and AWS SDK;
each checked as code against its SDK, [tools/fix-check](../tools/fix-check/README.md)):

| Kind | Found when | Fix |
|---|---|---|
| `obs.hot` | a key read 10 times or more between its writes, each stretch answered the same (found, whole, one ETag), saving 1% of the run's requests or cost; of a key read by range, its HEADs alone when it is asked with HEAD again (its reads ranged, one ETag and size; a HEAD paired with the GET after it is `obs.headget`'s) | keep what was read: for the run, or until the program's own write when it writes the key after reading it (the fix then drops its copy on each write); of HEADs, what HEAD said (DuckDB: `enable_http_metadata_cache`) |
| `obs.listed` | a prefix listed (and answered) 5 times or more with nothing written under it between | list once |
| `obs.crawl` | 20 prefixes or more each listed fewer than 5 times (partition discovery, a tree walked folder by folder), saving 1% of the run's requests or cost (one finding of the run, `obs.crawl|<bucket>`) | a manifest, or the table format's metadata |
| `obs.rangeagain` | the same bytes of an object (however the range was written: `bytes=-8` and the offsets it answered are one) read 10 times or more past its first read with nothing written to it between (a Parquet footer read by each query), saving 1% of the run's requests or cost (one finding of the run) | keep each range once read (until the program's own write of the object, as `obs.hot`) |
| `obs.nearranges` | 10 ranged reads or more each under 1 MiB of one object in one pass over it (each read within 2 s of the one before), in groups of 3 or more whose next begins within 1 MiB of the last, a group spanning at most 8 MiB and skipping no more bytes than it reads (columns pruned far apart are no group), saving 1% of the run's requests or cost; ranges `obs.rangeagain` counts are not counted again. The saving is the group's requests past its first, their round trips, not their bytes (one finding of the run) | read each group in one request (object_store's `get_ranges`; one range from the first byte to the last, sliced) |
| `obs.wholeread` | objects of 1 MiB or more read whole that the run also reads by range (evidence it uses parts), what they read past their ranges 16 MiB or more and a tenth of the run's bytes out; saves bytes, and egress when charged (one finding of the run) | read the ranges used |
| `obs.smallreads` | 500 objects or more under 1 MiB each read whole one GET each, a fifth of the run's requests; the saving is the GETs left once they are shards of 64 MiB, not their bytes, which the shards still read, nor the time those bytes took to move (one finding of the run) | pack into larger files: JSONL for records, tar for media |
| `obs.headget` | HEAD then GET of the same object, 3 times or more (one object again and again said as that object) | GET alone |
| `obs.small` | 50 objects or more under 64 KiB written one PUT each, of a kind: ten or more in one folder, or of one shape of key whatever their folders (`out/part-{n}/rec.json`, what changes from one to the next taken out as in an [identity](#the-fix-loop)), a fifth of the run's cost; or 3 multipart uploads completed with one part under 5 MiB, where a PUT would do (one finding of the run, `obs.small|<bucket>`; the uploads in parts, `obs.small|`) | batch into fewer, larger objects (JSONL for records, tar for media); one PUT |
| `obs.deletes` | 20 objects or more deleted one request each, saving 1% of the run's requests | `DeleteObjects` (1,000 a request) |
| `obs.rmw` | a key read and written back (`PutObject`, `CompleteMultipartUpload`, `CopyObject`) with no `If-Match`, 3 times or more: a warning when two writers (user agents, a log's requesters) write it back or reads and writes of it interleave; one writer one at a time, a note (safe while nothing else writes it); of an import, said as not known whether | a conditional write |
| `obs.polled` | a key asked for 5 times or more while not there (404), saving 1% against backing off from a second to a minute; none when its waits already grow (each 1.4× the one before or more, or half a minute) | back off, a waiter, an event |
| `obs.throttled` | requests throttled (503, 429), with the rate per second their prefix was refused at (the median over them, from 3; a warning when one gave up after its retries or a tenth were throttled); or a prefix near S3's rate for reads or writes | adaptive retries, backoff with jitter; keys spread over prefixes |
| `obs.serial` | requests one after another of one line of code and one shape of key (a loop: each a finding of its own, `obs.serial\|b/in/{n}.json\|read`; another line's or shape's in the same chain are never sent at once with them) that 8 at once would finish 100 ms sooner, or that save a tenth of 100 ms or more that loops save together; not a HEAD `obs.headget` pairs with its GET, a key asked again while not there, a conditional write, nor one alone after what it needs (one reading, writing or listing what one before it wrote waits for that one only: those that need it go at once after it, the others around them; a listing's next page waits for the page before, an upload's parts for its start and its end for them, a copy's source is read) | at once, as the operation they are (listings, an upload's parts) |
| `obs.connections` | 20 requests or more, four in five of them each the first a new connection to sonde carried (not after 30 s with none in flight: an idle connection may have been closed); not said of a run recorded before 34.6.0, nor of an imported log (one finding of the run) | one client, made once |
| `obs.unfinished` | multipart uploads never completed or aborted | a lifecycle rule |
| `obs.orphans` | a table's files written with no commit after them | the table's cleanup |
| `obs.rename`, `obs.markers` | Hadoop s3a: commits by rename, directory markers deleted | the magic committer; keep markers |
| `trial` | a fault scenario the program did not survive (`trial\|cut-body`; broke: a warning): why, the request it turned on and its line ([trials](trials.md)); no saving | the SDK's retries, a per-attempt timeout, a body read to its end, or the rule itself |

### Engine settings

When a finding's requests are an engine's (its table format's files) or a tool's (its user agent), the fix is that
engine's own setting, its value, and the `file:line` in the program's folder that sets it now (`where`, when sonde
finds it there). No SDK code is offered for a program that does not call the SDK itself.

In the app, when `where` is a line of a settings file (TOML, YAML, INI, properties, `.env`, SQL, a shell script) that
sets the key to another plain value, and the only line of the folder's settings files that sets it, the finding's
*Change FILE:LINE…* shows that line's edit as a diff and writes it only on confirm, only as shown: that line alone, with
Undo while the line stands (nothing of the file is copied: the app keeps the line before and after), then Run again,
whose run says what changed since. A line sets the key when the key is its first word (after `export `, `SET `, a
YAML `- ` or `--`). A key set in two sections or two files, in a string, a comment, a list or an expression, in an
example's copy (`example`, `sample`, `template`, `.dist`, `.bak` in its name), in code, or a run recorded elsewhere's
folder is never edited: its fix stays advice. The CLI edits nothing: an agent sets `key` to `value` at `where` itself, and `run --verdict` says
whether it worked.

| Engine | Finding | Setting |
|---|---|---|
| SlateDB (`Db`, a writer; `DbReader`) | the manifest listed or read again and again, more often than its default | `manifest_poll_interval`: `1s` (`Settings`, `SlateDb.toml`) or `10s` (`DbReaderOptions`), with the period seen |
| SlateDB | small WAL files, flushed more often than every 500 ms | `flush_interval = 1s` (a write waits up to it to be durable) |
| DuckDB | HEAD before GET; a file asked with HEAD again and again while read by range | `SET enable_http_metadata_cache = true` |
| DuckDB | a file read again and again | `SET enable_external_file_cache = true` (1.3+, on by default there) |
| rclone | HEAD before GET; small files in parts; throttled | `--s3-no-head-object`; `--s3-upload-cutoff 200Mi`; `--tpslimit` half the peak a second |
| s5cmd | throttled | `--numworkers` half its most in flight (its one knob on the rate it sends) |
| Trino (`app/Trino` in its user agent) | throttled | `s3.retry-mode=ADAPTIVE` (native S3 file system) |
| Hadoop s3a (Spark too) | commits by rename; markers deleted | `fs.s3a.committer.name = magic`; `fs.s3a.directory.marker.retention = keep` (the default from 3.4.0) |
| Delta, Lance, Iceberg | orphans | `vacuum` (delta-rs; `VACUUM` in Spark), `cleanup_old_versions`, `remove_orphan_files`, on the table's own path |

Polars, pyiceberg and delta-rs (besides its `vacuum`) have no setting that acts on these findings, so they get none;
nor do Hudi and Paimon yet.

## What limits a run

`show` (and `run`) says first what limits the run: the one thing most of its time went to, and its share
(`limited by round trips one after another: 65% of the run's time in 91 requests, about one at a time`; `limit` in
JSON). The run's time is split by each request's part of the waiting ([attributed](#findings)), each part split at
its first byte: the program's own (no request in flight), waiting for first bytes, transfer, throttled, other
failures. Waiting for first bytes over many requests about one at a time (under 1.5 in flight on average) is
`roundTrips`; with the client at its most in flight (4 or more) half its waiting or more, `concurrency`. Under half
of the run's time, and another within a tenth of it, both are said (`no one limit`). A run timed to the second (an
imported log's) or with no time accounted for says it cannot tell. The line after it, where the time went, does not say the
program's own work again when it is the limit, and says once that the demo store's times are indicative.

Figures say what they rest on (`basis` in JSON): `measured` (counted or timed: requests, bytes, a run's time),
`derived` (from what was measured by a rule: the waiting attributed, a request's price) or `modelled` (a model of
what would happen, as a range `low`–`high`).

**Replayed** (modelled): the run replayed without a finding's requests, its chains of requests timed again. A
request follows, on its chain, one answered before it started (a worker sends its next when the last is answered and
its own work is done; an SDK's retry its first attempt, by `amz-sdk-invocation-id`); a chain is opened only when none is
free, as many as the most in flight; a chain's first request follows the last answered before it, and one started with
none in flight follows all. Each request starts as long after the one it follows as it did (the program's own work
kept), takes its time less what goes (of a request whose bytes are read still, its part up to its first byte), and the
run is shorter by what its last answer comes earlier by. Which free chain a request follows is read two ways (the one
answered last, the one free longest): `low`–`high`. When they are apart by more than half, the chains cannot be told
and only the attributed saving is said. Requests one after another sent 8 at once: at least the waiting less twice the
8-at-once time (half the concurrency won), at most the attributed saving. `replayed without them: the run in 466
ms–590 ms, not 739 ms` (`simulated` in JSON).

**The slowest** (`--all`; `tail` in JSON): of a run of 50 requests or more, the slowest hundredth (5 at least), their
time split as measured: up to the first byte (the connection, TLS and the store's own time, not timed apart), transfer,
failed attempts, and how many opened a new connection.

**A busy prefix** (`headroom` in JSON): of a prefix with 20 requests or more, the multiple of its load at which it
would reach S3's documented rate per prefix (5,500 reads, 3,500 writes a second): as its busiest second (`low`) to its
steady rate (`high`); throttled 3 times or more, the rate it was throttled at: the median, over its throttles, of
the requests of the throttled one's kind started in the second up to it. Modelled: S3 partitions keys as it sees fit and
does not say how, so a busy prefix hints at a hot partition, it does not prove one. Said when it is throttled or would
be under 10× (each with `--all`).

**Who sent what** (`--all`; `ledger` in JSON): each place in the program's code ([which code](#which-code-sent-a-request);
an imported log's requester) with its requests, bytes each way, attributed time, errors, cost and the findings naming
it: the busiest 12 (`show --by caller` splits them all).

## The fix loop

A finding keeps one identity across a program's runs: its kind and what it is about (key, prefix), never counts, and
never what changes from run to run in a key: the value of a `name=value` folder is `{v}`, a UUID `{uuid}`, a date
`{date}` (with a time `{time}`), a word of 6 or more hex letters and digits or a long mixed id `{id}`, every other run
of digits `{n}`. So `in/year=2026/month=11/day=13/hour=10/conf.json` is `obs.hot|b/in/year={v}/month={v}/day={v}/hour={v}/conf.json`,
`part-00000-<uuid>-c000.snappy.parquet` is `part-{n}-{uuid}-c{n}.snappy.parquet`, `job-3fa2b1c9` is `job-{id}`.
Two findings of one run that read the same so (`t00/` and `t01/` listed again and again, at any threshold) keep their
keys as they are; a one-off sibling (yesterday's `_SUCCESS` looked at once) tells nothing apart. A finding keeps the name
its program knows it by while it is there (`t00/`, its sibling gone since).
HEAD-then-GET is about the folder its objects are in. A read written back, deletes one at a time, small writes and
small reads, a crawl, a range read again and whole reads are about their bucket (`obs.rmw|data`): one finding a run,
whatever key or folder its text names as its counts move. With objects in several buckets it is about each of them,
sorted (`obs.small|data,logs`), and it is the same finding as one of its kind with a bucket in common: `data` cleaned
up, `obs.small|data,logs` is less, not fixed beside a new `obs.small|logs`.

These rules have a version (6: a finding about several buckets names each; 5 said `obs.small|/` for them, and named a
read written back by the bucket of the key written back the most), kept with each program's findings: findings kept
under older rules are made again by these when read; two that become one, and a `…|/` that names no bucket, are let go
(kept again with the next run). `[check] expect` and `[check.findings]` entries are read by the rules of now: one
written as `"obs.small|/"` names the finding of its kind, one that names a bucket the finding about that bucket.

Between a run and the program's run before it that did not fail, by its counts (times listed, read, throttled), never
by a threshold relative to the run's size: 6 polls of `_READY` under the threshold in a large run and over it in a small
one are open, `6 → 6`. Every count compared between runs (a finding's, a kind of failure's; `run --verdict` too)
is judged by one rule: it moved only when it moved past chance both as a count and against the
run's other requests, each by an exact test of two Poisson counts (given both counts, the later one is binomial; a move
as large has a chance under one in twenty, one way). So one more or fewer is chance (3 → 4, 0 → 1), 0 → 5, 12 → 30 or
10,000 → 10,400 moved; a run twice the size with twice the failures has as many, and a fix that cut the run's other
requests leaves another finding's unchanged count as it was. Requests one after another and throttling, whose counts move
with the timing, are new or fixed by the same rule, not by being there or not. (`[check.findings]` holds a count the
project wrote as a budget, [exactly](#sonde-check).)

| State | When | Says |
|---|---|---|
| fixed | gone at any threshold (over it in the run before, or under it and kept as less) | its own requests saved and the time its plan attributed to them: `40 fewer requests (1.5 s attributed)`; one that saved none, `2.9 s attributed`; nothing when neither |
| less | still there (at any threshold), fewer | the same, `· 92 → 41 · 51 fewer requests`; under its threshold now (no finding left to act on), said as the finding read |
| more | still there (at any threshold), more | `↑ more … · 92 → 216` |
| new | none of it in the run before, at any threshold (fixed then, or never seen); every finding of a program's first run | |
| open | as much in both, over its threshold or not | counted, `N still open, as above` (each is listed with its line and fix above); a run again: its diagnosis on a line, `· open … (at etl.py:18 main)` |

Each kind of failure (status and S3 code, `no answer`; throttling is its own finding) is compared too, of the requests
the program gave up on (a 500 its SDK retried into a 200 is the store's noise, not the run's): one whose count moved is a
finding of the change, `obs.errors|500 InternalError`, new, more, less or fixed.

A program whose command changed between the two runs (beyond a trial's place; `sh -c X` and `bash -c X` are `X`) says so first, once (`the command changed (--limit 200 → 20)`, `commandChanged` in JSON), and no finding fixed, less or more counts a saving: a smaller workload is not a fix. So does a workload that grew by half or more with the same command (`the workload grew (objects 120 → 402, 3.4×)`, `workloadChanged`), or shrank by a third or more (`the workload shrank`), judged by the objects asked of (each key, each prefix listed), less the objects the earlier run's findings fixed did away with (small files written as fewer, small reads packed into a shard; not a finding still there, less), and each finding's count is weighed against the rest of each run less the requests the other findings no longer send: a fix that read all 400 files, not 30, or 30 files, not 400, is not counted; the same files read in fewer requests, or written as fewer files, is.

An SDK that changed between the two runs (its name and version, from the User-Agent), or that sends another checksum header (as the AWS SDK names the request's checksum among its user agent's features, `m/U`), is said once (`the SDK changed: boto3 1.35 → 1.36, now sends x-amz-checksum-crc32`, `sdkChanged` in JSON, also in `check`'s comparison with its baseline and its pull-request comment); no other header counts. To a store that is not AWS, a checksum it now sends comes with the setting that sends one only where the operation needs it (`; should the store refuse it: AWS_REQUEST_CHECKSUM_CALCULATION=when_required (or …)`, the SDK's own setting when it is known; `sdkChanged.fix`).

**What the run leaves**: when the run leaves other objects in the store than the run before (the same command), a
line says so (`leaves 2 objects fewer, 1 of a kind it no longer writes than the run before (b/out/_SUCCESS)`,
`since.change.left` in JSON), and nothing when it leaves the same. Each key is followed to its last change and read
without what changes from run to run, as a trial reads it ([trials](trials.md#how-results-are-read)): which objects
stand, never what is in them. A fix that writes small files as fewer leaves fewer on purpose; one that reads
differently should leave the same.

**Time and noise**: the run's wall time is said once, on the `since` line (`time 4.51 s → 3.64 s (-19%)`), never as a
finding's saving. A program's runs vary: its runs before this one alike in command and findings (no fix between
them, up to 5; a count of 100 or more alike by its first two digits) say by how much (`its runs vary by 120 ms`, `noiseMs`
in JSON): the band two runs differ within 19 times in 20, read from how far apart those runs fall (2.77 × their range
over the range a sample of that many has: 1.19 × the range of five, 1.35 of four, 1.64 of three, 2.46 of two), so a time
that drifts 10 ms a run over five runs has a band of 48 ms, not 10. One such run: no band; the room `check` allows one run (a tenth of its time and 50 ms) stands in for it (`within 10% and 50 ms of one run: not told from noise`). Two: never
under what `check` allows a waiting over its baseline by default (a tenth of their time and 50 ms); three: never under
half of that. A change of the band or less is `within noise` (`withinNoise`): no time is said saved or lost. A trial's clean run of another command than its program's runs (`sonde run --trial -- etl.py 40` of a program
run as `etl.py`) is compared with none and is never the run another is compared with.

A finding of time alone (requests one after another) is judged by its requests, by the same rule, whatever their timing. A run that failed (its exit code is not 0) is not compared: `the run failed (exit 3);
not compared`, and nothing kept changes; the next run is compared with the last that did not. Nor is a run that recorded
no request (`nothing reached sonde: the run recorded no request; not compared`, `since.empty` in JSON): what did not reach
sonde is not fixed, and it is never the run before. Runs that end out of
order (several at once) each add their findings; an older run changes nothing a newer one said.

Measured, of a finding: of the requests it named, those the later run no longer sends (by kind and key:
`savedRequests`); predicted: the time its plan said acting on it saves (`predicted.ms`, and its replayed range
`predicted.low`–`high`). With fixes counted, the run's time moved is weighed against the prediction added up
(`predicted 120 ms–273 ms less for the 1 finding fixed (273 ms attributed); measured 190 ms less: within the prediction`,
`since.change.calibration` in JSON): within it, under, over, or within the runs' noise and not told apart; with no noise
band known (the program's second run), judged against the room `check` allows one run (a tenth and 50 ms), said
provisional (`provisional` in JSON). Each request gone is credited to one finding: a fixed one first, then the one
predicted to save most; a finding less is credited its share of the time.
Each program's findings (open, less, fixed with its saving) and its last runs' times are kept in its runs folder's index (a run written with `-o` in the runs folder's, as `sonde runs` lists it: its runs before are found the same way with `-o` or without; and the runs beside it, so a run written with `-o` under another data directory finds the one before in its folder), brought up
to date by `run`, `show` and the app when they read the program's newest run. `run`, `show` (`since` in JSON;
`--since` too) and `check -f markdown` say a run's findings the same way.

## Cost

A run's cost is its requests and its bytes out at its endpoint's prices: the vendor's list prices (AWS, GCS, OSS,
R2, B2, Wasabi, Tigris; a store of one's own is free) unless `[settings.prices]` says others ([configuration](configuration.md#configtoml)).
A request answered 5xx is not billed, nor are its bytes (S3 bills none: a 503 SlowDown retried into a 200 is one request).
Bytes out are billed as egress only when read from outside the store's region, which sonde cannot see: unless the
endpoint says (`egress = true` or `false`), they are said and not counted (`read 12 GiB ≈ 1.08 USD egress if read
from outside the region`). Apart, what the run wrote and left stored costs a month (`left 2.0 GiB stored ≈ 0.05 USD a
month`, at the vendor's storage price), and on a bucket that keeps versions (a write's answer has a version id), the versions its overwrites and
deletes made noncurrent, until a lifecycle rule expires them. JSON: `cost` (`requests`, `transfer`, `storage`); the
Time pane's "What did the run cost, and when?" draws the three over time. `check --max-transfer` holds the bytes out.

## Money a month

A run's cost is its requests and charged bytes out ([cost](#cost)). An imported log's is also said a month at the rate of its own
span (a minute at least): `≈ 37.58 USD a month at this rate`. A program's run is said a month when its `sonde.toml`
says how often it runs, `[program] runs-per-month = 200` (for the program `runs` names, or every program run in its
folder): `≈ 4.10 USD a month at 200 runs a month`. Each finding's saving and the findings' total are then a month too.
Without either, the cost is the run's own. JSON: `month` (`times`, `from`: `log` or `runs`, `cost`), each finding's
`savesCost` (times `month.times`: a month).
