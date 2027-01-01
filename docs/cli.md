# CLI

Every command and flag (`sonde help <command>` prints them too). Agents start at [agents.md](agents.md).

## Common

- **Global options**: `--config-dir` (`$SONDE_CONFIG_DIR`), `--data-dir` (`$SONDE_DATA_DIR`).
- **Store options** (not on commands that only read files): `--url` (an unsaved endpoint, `adhoc`), `--region`
  (else an AWS URL's, `AWS_REGION`, `AWS_DEFAULT_REGION`, us-east-1; `endpoints add` too), `--path-style`,
  `--ca-file`.
- **The demo store**: `-e demo` wherever an endpoint is taken (`run`, `run --listen`, `replay`, `bucket`;
  `endpoints test demo`). It lives in sonde's process, fresh each command, no account. Buckets: `demo` (folders, versions,
  delete markers, stale uploads) and `demo-large` (100 000 keys). It answers as S3 does
  ([where not](probes.md#the-demo-store)); its times are indicative. An endpoint configured as `demo` wins.
- **Formats**: `-f text` (default) or `json` (`check` also `markdown`, `github`), where a command has `-f`. JSON is
  indented on a terminal, one line otherwise. A failed command writes `{"error": {"code", "message", "hint"}}` on
  stdout, same exit code ([schema](schemas/error.schema.json)); `code` is stable, the rest display text.
- **Dry runs**: `runs prune`, `bucket abort-uploads`, `bucket lifecycle` and `replay` first say what they would do
  (exit 4); `--yes` does it ([confirming](#confirming-a-dry-run)).
- **Streams**: the answer on stdout; hints, progress and the summaries of `run` and `import` on stderr. Ctrl+C
  cancels the job. A failed request prints its error, request id and log line. A closed stdout (`sonde check |
  head`) ends the output; the exit code is the command's. Control characters in keys and commands are written out
  (`\e`, `\x07`, `\u{9b}`; in JSON `\u007f`, `\u202e`): a key cannot retitle the window or move the cursor.
- **A run argument** is a file, else `runs/<name>[.sonde]`, else `runs/trials/<name>`
  (`20261108-073328-etl.slowdown`); not found, a usage error naming where it looked.
- **Size**: a run is streamed and analysed once (`show --since`: one at a time). Memory grows with the requests
  ([what a million cost](dev/performance.md#large-runs)).
- **`.index.jsonl`**, one per runs folder, is all kept beside the runs: runs' counts, verdicts, exit codes, titles;
  programs' baselines, findings, trial history; the app's imports; where each `import s3://` got to
  ([how](dev/architecture.md#a-recording-and-what-is-read-from-it)). An unreadable run is listed with `!`
  (`unreadable`).

**A program** is what runs, baselines and trial verdicts go by. Its name is `--name`, else `sonde.toml`'s `[program]
name` for the program it `runs`. Else it is what the command runs: a script (`etl` for `python3 etl.py 5`), a module (`pytest` for
`python -m pytest`), a shell's command (`aws` for `sh -c 'aws s3 cp …'`), an image (`aws-cli` for `docker run
amazon/aws-cli …`), else the program (`load` for `./load --all`, `python3` for `python3 -c …`). Other arguments make
another run of it, and the [fix loop](#the-fix-loop) says the command changed.

### Which run

With none named, `show`, `share` and `check` take the newest run of `[program] name`, else the newest recorded in
this folder (its `cwd`), else the newest import; none is 64, never another folder's run. A replay or a trial is
named to be read. `show` and `check` say which they took, on stderr.

A `sonde.toml` applies only to its own program's runs (by name, else recorded in its folder or below). `check` of
another's says so and leaves its `[check]` out; one given with `--config` applies.

## Record

`sonde` alone prints three lines: the tour, a real run, where to read more.

### sonde run

`sonde run [-e E | --demo] [--policy P] [--tls] [--no-callers] [--no-output] [--name N] [--verdict] [--since RUN] [-o FILE [--force]] -- CMD…`
runs `CMD` against a local endpoint that re-signs and records its S3 requests ([recording](recording.md)).

| Option | |
|---|---|
| `-e E` | The endpoint (default: `--url`, or the only one configured). |
| `--demo` | `-e demo`: no account, no secrets (a first run, a CI check of requests and findings). No command: [the tour](#the-tour). |
| `-o FILE` | The run's file (default `runs/<time>-<name>.sonde`). A file there is refused (64) unless `--force`; a program that failed writes over none: its run goes beside it, said. |
| `--verdict` | Exit with the [verdict](#the-verdict), not the command's status. Where the time alone says it, the command runs again, twice at most. |
| `--once` | With `--verdict`: one run, whatever it says. |
| `--since RUN` | The run this one is compared with (a run's file, or a name in the runs folder): default the program's newest run before it in the same folder ([counts](#the-fix-loop)). `show`'s `verify` names it. Not with `--trial` or `--listen` (64). |
| `--policy allow\|no-delete\|read-only` | What the program may do ([which applies](recording.md#what-a-recorded-program-may-do)). |
| `--tls` | Also serve TLS, with a certificate the program is told to trust (`[record] tls`). |
| `--no-callers` | Do not name the [code line](recording.md#which-code-sent-a-request) that sent each request. |
| `--no-output` | Do not keep what the program [prints](recording.md#what-the-program-prints) in the run (`[record] output`). |
| `--name N` | The [program](#common)'s name. |
| `--live` | Say as it runs what it is at: its requests, how many a second, the last one, the line it is at. Without it, only that nothing has happened for 10 s, and [where it is stuck](#what-the-program-was-doing). |
| `--latency MS` | With `-e demo`: the demo store answers each request after MS (S3 in its own region: about 25), so the run's times are ones a store gives. |

- A program's first run prints the summary, as `show` does. A run again says what changed
  ([fix loop](#the-fix-loop)): the head line, where the time went, the figures that moved, each finding fixed and
  its saving. A diagnosis still there is a line (`· open … (at etl.py:18 main) · and 2 findings beside it`), and a
  member that moved another; one with a new finding is said in full. Then `run: FILE` (`(the whole plan: sonde
  show)`).
- Nothing sent: it says how to point the program's own client at sonde.
- Exit: the command's status (128 + signal; 143 when sonde gets SIGTERM, said). An unknown option before `--`, or no
  endpoint and no AWS credentials: 64. A command that cannot start: 70, no run. Requests not written (a full disk)
  of a program that exited 0: 70, the run kept `incomplete` (`run.exitCode` 0).
- **No endpoint** configured or given: at a terminal it goes where an AWS SDK would (the default credential chain;
  `AWS_REGION`, else the profile's, else us-east-1; `AWS_ENDPOINT_URL_S3` or `AWS_ENDPOINT_URL` if set), said on
  stderr. From a script or an agent (stdin and stdout not a terminal) it is refused (64), naming `-e demo`, `-e NAME`
  and `--url URL`, unless `AWS_ENDPOINT_URL_S3` or `AWS_ENDPOINT_URL` names the store.
- The command is kept with its secrets replaced, as `share` does (`--password=…`); as typed only on this machine,
  beside the runs, to run it again (`verify`, Run again, a trial). A run from elsewhere that hides a value is not run
  again ([D-586](dev/decisions.md)).
- `-o FILE` is written beside its target and put in place at the end; a second run given the same file gets a fresh
  name.
- `spark-submit` and `flink run` get s3a's endpoint on their command line
  ([recording](recording.md#spark-flink-trino-and-hadoop-s3a)); `docker run` and `podman run` get the host's network
  and sonde's variables ([recording](recording.md#what-the-program-is-given)).

#### The verdict

`run --verdict` exits with the run against the program's run before, says `verdict: …` on stderr, and is
`since.verdict` in `show -f json`. Not with `--trial` or `--listen` (64).

| Exit | `since.verdict` | When |
|---|---|---|
| 0 | `better` | a finding fixed, or less with fewer requests, or the time down clearly past the noise; nothing worse |
| 1 | `worse` | a finding (or kind of failure) new, or more with more requests, or the time up clearly past the noise |
| 3 | `same` | neither (`obs.pool` new or fixed is neither: the time says whether a larger pool worked) |
| 5 | `unclear` | a first run; another program's run named; the command or workload changed; nothing recorded; the time past the noise but not clearly ([how](#time-and-noise)). The next line says why. |
| 6 | | the program failed: `verdict: none, the program failed (exit N); sonde exits 6`; its status is `run.exitCode` |

**Said by the time alone, it is confirmed first** (43.0): the command runs again as it ran, on the same store with the
same policy, and is judged by the nearer of its times; still so, once more. A machine busy for a moment is no change,
a program slower each time is. Those runs are not kept; `show` says their time (`run again 505 ms`, `againMs`). Not
after 5 minutes of a program, nor when it did other work the second time (said); `--once` does not, for a command that
must run once. How often a verdict is still wrong: [accuracy](accuracy.md#a-program-that-did-not-change).

A finding's count moving while the run's requests do not (more polls in as many requests) moves no verdict. The noise
is the program's [band](#time-and-noise); on its second run, the room `check` allows one run (`sonde.toml`'s
`tolerance` of its time, else a tenth, + 50 ms).

#### The tour

`sonde run --demo` alone plays a small export job as boto3 sends it (`<data>/tour/export.py`), records it, and shows
its finding, the line that sent it and the fix. Then it records the fixed job (`export-fixed.py`), ending `✓ fixed …
(… attributed)`: two runs of program `tour`. With `-o FILE`, the fixed one is `FILE-fixed.sonde`, refused when there
as `FILE` is. The app's welcome demo plays the same job (`sonde demo-job export.py`); *Apply and run again* writes
the fix into `export.py` and runs it.

### sonde run --trial

The clean run's head line, a verdict line per scenario ([trials](trials.md)), each scenario not survived as a finding
in full, and the trial runs' path (`sonde show …/trials/<run>.<scenario>.sonde`).

- `--trial` alone: the scenarios chosen from what the clean run did (or `sonde.toml`'s). `--trial=S,…` names them:
  `slowdown`, `error`, `skew`, `lost-answer`, `fail-complete`, `complete-500`, `cut-body`, `slow-first-byte`,
  `lost-race`, `stale-list`, `late-object`, `slow`, `s3-limits`, `denied`, `crash`, `two-copies`, `other-writer`, `new-file`, or a `sonde.toml` scenario.
  The last two (49.0) run only when named, on the demo or a store of this machine: [what it rests on](trials.md#what-it-rests-on).
  `slowdown:N` and `error:N` (1–5) fail the first N attempts; `crash:N` (1–100) kills after N of the writes, `denied:N` refuses N
  kinds of request for good. `denied`, `crash` and `two-copies` look at [the data left](trials.md#its-data-after-a-crash-and-of-two-at-once).
- `{trial}` in the command and `SONDE_TRIAL` are `clean`, then the scenario. A program that writes with neither (nor
  `SONDE_TRIAL` in every key it wrote) is tried all the same, warned: every run writes to the same place
  ([what runs](trials.md#what-runs)).
- A failed or interrupted clean run is not tried. Ctrl-C or SIGTERM ends it (130, 143), no verdict for that scenario.
- Exit: the command's status if not 0, else 1 if a trial broke.
- A run to a path that holds a run first removes its verdicts and trials; the program's history keeps them.

### sonde run --listen

`sonde run --listen [ADDR] [--allow-remote] [-e E] [--policy P] [--tls] [-o FILE]`: the endpoint alone (default
`127.0.0.1:9000`). It prints the variables to set, then each request, and the summary at Ctrl-C. An address other
machines reach needs `--allow-remote` (else 64); anyone with the printed keys can then use it.

### sonde import

`sonde import FILE|FOLDER [-o FILE [--force]]` reads an S3 access log, CloudTrail (`{"Records": …}` or one event a
line), a HAR or an OpenTelemetry trace (OTLP JSON), gzipped or not; a folder's files, in name order, as one run.
Named by the file's stem or the folder. Skipped lines are counted on stderr
([each source](recording.md#production-traffic-access-logs-cloudtrail-har-traces)).

`sonde import s3://B/PREFIX [-e E]` reads what arrived under a prefix of access logs or CloudTrail files since its
last import (the first time, the last day's), with GET and LIST only. It is a run of program `logs of s3://…`
(history, baseline, `check`), then shown. Exit 70 when the logs cannot be listed, none could be read, or the prefix
holds no logs. Nothing new: said, exit 0.

#### A log beside the one before

`show LOG --since EARLIER`: who no longer sends what they sent to a folder, who began to, whose requests fail or take longer
there, size for size, and who sends three times as many or a third (30 requests at least, by the hour; the 12 that matter
most). JSON: `since.change.senders`. A run of several services has no limit, critical path or time to save: no one
program's time is in it.

### sonde replay

`sonde replay RUN [-e E …] [--bucket A=B] [--prefix P] [--yes] [-o FILE] [-f json]` re-enacts a run on another
endpoint (default: `--url`, or the only one configured) under a prefix of its own (default `replay-<time>/`)
([how](recording.md#replay-on-another-endpoint)).

- A dry run first (exit 4; with `-f json`, its plan); `--yes` replays, compares every answer, then removes what it
  wrote.
- It says what the program relies on, the store's verdict on each, and whether what was tried holds there: fits,
  caveats, breaks, or untried where nothing could be compared (`fit` in JSON). Then how uploads were framed, what was not
  tried, each with why (`tried`), and each store's request cost.
- Several `-e`: replayed on each at once, side by side; a store that failed is in `-f json`'s `stores[]` with its
  `error`.
- Exit 1 when the program will not run on the store as it is: the store refuses what it sends, or answers it
  otherwise. A check the store does not make (a checksum) is a caveat. Else 2 when an answer differs. 70 when a store
  could not be replayed on, or anything written remains.

## Read a run

### sonde runs

`sonde runs [-f json]` lists runs newest first, `-o` ones by path, from this folder, `~` or a folder or two up (whole in JSON; never pruned). Columns: the program (name, else
command, cut in the middle); the client from its user agents (`boto3`, `Lance`, `Iceberg (pyiceberg)`; two when each sent a tenth); requests; duration;
errors; exit code (blank when unknown: `run --listen`, a replay, an import; `incomplete` for a run that did not end
whole: [why](recording.md#a-runs-file)); worst trial verdict.

`sonde runs trend [RUN] [-f json]` ([schema](schemas/runs-trend.schema.json)) reads a program over its runs, 30 at most
up to RUN (else [the newest of this folder's](#which-run)): the requests **one** commit, one read of a table, one
upload takes, how many a run made of calls that are one request each, the program's own time, the share of requests
that read what was read before. A run's totals move with how much work it was given; these move when the program, or
its data, does. `!` is worse, with the run and commit it began at: every run since is past all five before it (by a
fifth and 2 requests; own time by half and 100 ms), or a little more every run. `+` is more calls, which may be more work.

```text
! requests for 1 commit to demo/orders: 12 → 31, worse since 3 runs ago
    from runs/20261220-091502-etl.sonde at 4be1f0a
· the program's own time: 545 ms, no worse
```

`sonde runs prune --keep N [--yes]` deletes all but each program's newest N (by when the file was written; an
incomplete, failed or empty run counts for none), each with its trials (`with trials/NAME`) and the app's shared
page; baselines are kept.
Exit 4 when the dry run would delete any.

### sonde show

`sonde show [FILE] [--since RUN] [--requests] [--errors] [--all] [--by DIM] [-f json]` prints the whole plan (as
`run` does on a program's first run):

1. The head line: requests (and operations, when far fewer), SDK, endpoint, duration, cost (from a cent;
   [a month](#money-a-month)), errors, not found.
2. The [diagnoses](#diagnoses) (51.1: before the time): the first in full, the others a line each; with two or more, `in all (N findings):
   …`. None: that its requests were checked and not whether its data is right, and the [review](#sonde-review) that can tell.
3. [What limits the run](#what-limits-a-run), and where the time went (`your program ran 960 ms: its own work 250 ms (26%) · waiting on
   the store …`): the program's own, the round trips (count, median), the bytes when moving them took most. A trial's requests sonde
   held or answered are apart. Not for an import or `--listen`, nor when the program's own work is what limits the
   run (said already).
   The run from its start to its exit as one bar, each part named, and which functions its requests were for; what the
   run would take on a store that answers in 25 ms, as S3 does from its own region ([how](#what-the-program-was-doing)).
4. What it takes for granted, and a busy prefix near throttling.
5. A table by kind: requests, errors, p95, waiting and share, cost share. A latency and the waiting are the store's time
   here and everywhere: what a request waited for the program (its body, its taking of the answer) is the program's own. `*`: under 20 requests when others have
   more. None under 10 requests, but with `--all`.
   Then a table by what the requests were for ([operations](#what-the-program-was-doing)).
6. The change since the program's run before.
7. With `--all`: the slowest requests and a table by caller.

| Option | |
|---|---|
| `--all` | Each operation first; each diagnosis in full; the table with p50, max and every kind; the four signals (rate, errors, latency, bytes), first byte, cost, the prefixes past half of S3's request limit. |
| `--requests` | Each request, then the summary. Past 2,000 lines: the first and last hundred (`--all`: all). |
| `--errors` | Only the operations (or requests) that failed, no summary. |
| `--since RUN` | The change since RUN, in place of the run before: requests, waiting, cost, each kind that moved (the others counted), each finding fixed, less, more or new. |
| `--by path` | The ways through the program that led to its requests, from its entry: each function's requests, time, bytes and cost. |
| `--by state` | The whole of its time by what it was doing, at which lines, and each of its processes. |
| `--by critical` | What decided how long it took: from its end back, each request the next one waited for (read from the times), and the program's time between them. A request not on it can be made faster with no gain. |
| `--by retry` | What its retries cost: the time the run stood still for them, the calls, attempts, bytes and money, by operation and line. |
| `--by data` | What became of the bytes: read once, read again, copied to another key, left unread; written new, the same as was there, replaced, failed. Each folder and line its own row (`--all`: every one). |
| `--by order` | Requests sent one after another: what each loop takes now and 8 at once, in how many rounds, and what the rest wait for. Modelled. |
| `--by publish` | The order it published in: what it wrote, its markers and pointers (`_SUCCESS`, `latest.json`) and what it deleted, with the stretches in which a crash leaves less than there was, or a marker of data not there yet; and each table's versions (54.0): what each brought, how long its files waited for the commit, and whether a condition, a lock or a catalog held it. |
| `--by history` | What a few of its objects went through: each version of those written more than once, from its write until it was replaced, and how many reads saw it. |
| `--by origin` | Where its keys came from (47.0): its requests by kind and folder, what gave each its keys (a listing, an object read before, a write of its own, nothing it shows), the most in flight at once, and the most had each been sent as soon as its key was known. Modelled. |
| `--by failure` | What became of each call that failed (48.0): sent again and answered, or never answered, and then the program ended with an error or went on and ended with exit code 0. |
| `--by overwrite` | Which of its writes took the place of another (48.0): the line that wrote first, the line that wrote over it, and whether what is gone was ever read. |
| `--by premise` | What must hold for the run to be right, and nothing in it makes sure of (49.0): each with its lines, what breaks it and what makes sure; and how long each had to hold. [Premises](#premises). |
| `--by arrival` | What came to the folders it lists while it ran (49.0): when each object came, when it was asked for, and those that never were though later ones were. |
| `--by listing` | How much of what it took it used (49.0): the names its listings gave and the objects of them asked for, the bytes downloaded and those downloaded before. |
| `--by lineage` | What each output was made of (50.0): the reads it came of, whether each still stood when it was written, and whether the output was ever read before it was gone. Modelled: from the order of the requests and their names. |
| `--by kind\|prefix\|size\|caller\|key` | The requests split one way ([below](#split-by)). Like the ones above, not with `--errors`, `--requests`, `--all` or `--since`. |
| `-f json` | What an agent acts on ([below](#show--f-json)). |

`--since` only reads: kept findings do not change. Runs of different programs, or a run that failed or recorded
nothing, compare by figures only (said). Endpoints are named when they differ.

#### Diagnoses

A diagnosis is a finding with those that share its root cause (half of each one's objects are the other's): one
saving (time; money from a cent, a month's too) and one fix.

- Order: what is wrong (a warning that saves nothing: a lost update, a broken trial), then time, money, requests
  saved. On the demo store, money then requests, and requests one after another are no warning.
- Each saving is what it adds after those above (`after the changes above`), so they add up.
- A saving in time counts the program's own work beside those requests (45.0): the client's call, the file written for it. How near that
  comes is [measured](accuracy.md#from-the-problem-to-its-end).
- Requests one after another join the diagnosis that owns them (`and send the other N requests 8 at once`), unless
  that saves more than its headline.
- In full: its saving, each finding with its first code line (`at file:line`) and its fix for the detected SDK.
- `in all (N findings)`: the run recomputed without their requests (findings naming none are left out, said).

#### What the program was doing

- **Its whole time** (45.0). From its start to its exit, every moment is one of: starting, loading modules, making S3 clients (Python, 46.1), computing,
  waiting for the store, for a thread or an event, sleeping, waiting for its processes, on the network outside its requests,
  waiting for what is not known, exiting, not known. They add up to the run; the lines each was at are beside it, and a second or more
  with nothing done is said. What cannot be told is said so, never guessed. A run of several processes has each on its own.
- **Which programs.** Python (any library) in full. Node.js: computing, loading, a synchronous child process, by V8's own
  profile, read a second at a time or longer; what its event loop waited for V8 does not know. Any other: computing or waiting, by its
  processes' CPU. Not of a program in a container, an import or `--listen`.
- **Who sent the requests** (45.0). Python's boto3 and the AWS SDK for JavaScript v3 say every function of yours that led to a request; the
  others of Python the line and its callers when it was sent. A helper's requests are each caller's own.
- **While it runs.** After 10 s with no request, no line passed and nothing computed: `nothing has happened for 10.0 s: the program
  is waiting for a thread or an event at etl.py:5 join`. `--live` says it all along.
- **Two runs, step by step** (45.0). Against the run before (or `--since`), each operation and each part of the program's own time:
  faster, slower, new, gone, by how much.
- **Its operations.** A commit to a table, a read of one (its log, its files' footers, its data, as one), an upload, or
  requests of one kind under one folder: how many, the requests each took, the median time, the part that went to the
  table's log and metadata rather than its data, the part that read what the run had read before. Where each takes more
  than the one before (six or more, near a line, by half at least), that is said with where it leads: `11 at first, 31 at
  the last of 12; the 100th would take about 210 (modelled)`.
- **At a store's latency.** The run's requests timed again as if each first byte took 25 ms, what waits for what kept
  ([replayed](dev/architecture.md#how-the-figures-are-reckoned)), and what the first change saves there. Modelled: it is
  what the demo store's own times cannot say; not said of a store already 5 ms away or more. Of a run with requests at once, two
  figures: each waiting for those it waited for here, or as many at once all through as at its most. `--latency 25` measures it.
- `-f json`: `why` (`whole`, `paths`, `own`, `lines`, `operations`, `atStore`; with `--all`, `timeline`, the run in 120 slices by line and
  operation, and each operation's `series`), `since.change.steps`. The app's and the shared page's *Time* open on them: where the time
  went, the run over time, who sent the requests, which step moved, what the changes would save. Press a part, a line or a function
  and the rest shows what is its.

#### Split by

`--by` splits the requests by `kind`, `prefix`, `size`, `caller` or `key`. Sizes: `0 B`, `< 64 KiB`,
`64 KiB-1 MiB`, `1-8 MiB`, `8 MiB+` (the larger way). A caller is the code; of an imported log, its requester or
CloudTrail identity. A key is bucket/key (a listing's prefix), hot keys first. Each group: requests, errors and share, p50, p95, p99,
waiting share (not for an import), cost. Most waiting first; past 12, `other`. Then where the slow requests and the cost
concentrate: `80% of the slow requests (over 120 ms) are under b/wal/, over 8 MiB.` The slow are the slowest tenth
(at or over p90, 3 at least). A group is named when it holds half of them and 1.5× its share of requests. JSON
([show-by](schemas/show-by.schema.json)) adds `bytesUp` and `bytesDown`.

#### show -f json

What an agent acts on, not growing with the run ([the fields](agents.md#the-fields),
[schema](schemas/show.schema.json)): `run`, `summary`, `limit`, `diagnoses`, `since` (null on a first run, with
`sinceMissing`), [`why`](#what-the-program-was-doing), `verify` (`-o` under the next name, `--force`: run again, it writes over the run it wrote; null
with `verifyMissing` for a run from elsewhere whose command hides a value), `trials`. Display phrases (English, not stable) only in `text`, `savedText` and `since.change.calibration.text`;
times to 0.1 ms, other figures to 6 significant digits. A trial's run says first that its faults were sonde's.

`--all` adds `operationsTotal`, `waiting`, `cost`, `month`, `time`, `tail`, `headroom`, `ledger`, `whatIf`,
`signals`, each diagnosis's `text` and saving's readings, how the run was recorded, `findings` (whole) and every
operation. `--errors`: the failed `operations` (the summary stays the run's). `--requests`: `requests`, streamed.

### sonde review

`sonde review [RUN] [--with COMMAND | --answer FILE] [--since RUN] [--code FOLDER] [--redact] [--prove] [-f json]` (50.0) has an
agent look for mistakes the rules cannot know, and holds what it says to the recording. sonde has no model and no key of its own, and
sends nothing over the network: the case goes to the standard input of the command you name, or is printed.

```sh
sonde review run.sonde --with "claude -p"        # any command that reads a prompt on stdin and prints its answer
sonde review run.sonde > case.txt                # or carry it yourself:
sonde review run.sonde --answer answer.json      # `-` reads standard input
sonde review run.sonde --with "claude -p" --prove   # and run the trials the claims name
sonde review new.sonde --since run.sonde --with "claude -p"   # the program changed and run again: which claims are gone
```

**The case** is a text: how to answer, the run's requests by number (all of a small run; of a large one, the first and last of each
kind at each line), the program's code where it sent them, the end of [its output](recording.md#what-the-program-prints), what the
rules found and the trials' verdicts. Before it goes, a line on stderr says what it holds, what it lacks (no code, no output), and
how many values that read as [secrets](security.md#secrets) were masked. The code is followed through its imports to the project's own
files (Python, JavaScript, TypeScript, Go; 52.0), and a file there is no room for is named. A run recorded elsewhere, or of a program
that names no line, has its code from `--code FOLDER`, in any language. `--redact` turns names into tokens and leaves out code and output.

**An answer** is JSON: claims, each with its requests and facts about them (`lost-write`, `stale`, `unlisted`, `many`, `code`, …;
the case lists them). sonde checks each fact against the recording. Where some do not hold, or the answer cannot be read, the
command is asked once more, told which (51.0). An agent that has not answered in `--timeout SECONDS` (600) is ended. Each claim
stands as:

| Standing | When |
|---|---|
| **proven** | a trial broke the data it speaks of, or the run itself shows a write lost |
| **evidence** | the facts it rests on hold: all, or all but one of four or more, that one shown (51.0). What the recording cannot tell (`?`) counts neither way |
| **unproven** | its facts do not hold, there is none about a request, or the trial that would show it survived and it rests on no request that failed in the run itself (51.1) |

*Evidence* is not proof: the facts are true, and unless one of them is itself data gone wrong, that harm comes of them is the agent's
word (it says so; JSON `shown: false`). `--prove` runs the program again under the trial each claim names (`crash`, `two-copies`,
`denied`), as `run --trial` does, with its [conditions](trials.md#its-data-after-a-crash-and-of-two-at-once).

**After the fix**, run the program again and give the earlier run as `--since`: each claim that stood is **gone**, **still** there or
**unknown**. A trial it named tells first, then this run, where it shows data gone wrong as before; the rest an agent is asked, and
only an answer whose facts hold in this run counts. Both runs are given whole: requests, bytes, time (51.1). Without `--with` or `--answer`, what the recording and its trials tell.

`check` never fails for a review. The last one is kept with the run: `show` prints it, and a [shared page](#sonde-share) holds it. In
the app, **Ask an agent…** on a run does the same: it finds the agents installed, shows the case before it is sent, and draws each
claim's requests, before and after the fix. How often it is right: [accuracy](accuracy.md#with-an-agent-sonde-review). JSON:
[review](schemas/review.schema.json).

### sonde check

`sonde check [FILE] [options]` holds a run to a budget, a baseline and its trials. Exit 1 when its program failed,
nothing reached sonde, it is over budget or baseline, or a trial broke; 5 when it would pass but is incomplete
(`run.incomplete` in JSON; an incomplete `--baseline` is refused, 64).

| Option | |
|---|---|
| `--baseline FILE\|auto\|https://…\|none` | The [baseline](#the-baseline). |
| `--set-baseline` | Make this run its program's baseline. |
| `--config FILE` | The `sonde.toml` (default: here or above, up to the repository root). |
| `--init` | Write a `sonde.toml` this run passes ([below](#writing-sondetoml)). |
| `-f json\|markdown\|github` | JSON, a pull-request comment, or Actions annotations. |

#### The budget

`sonde.toml`'s `[check]` only (36.0: no flags):

| Key | |
|---|---|
| `max-requests` | Requests. |
| `max-waiting` | Waiting for the store: `"2s"`, `"250ms"` or ms. |
| `max-errors` | Requests failed after their retries (a 503 retried into a 200, or a miss, is none). |
| `max-transfer` | Bytes the store sent, a 5xx's aside: `"10GiB"`, `"500MB"` or bytes. |
| `tolerance` | Growth allowed over the baseline, a percent (10; 0 or more). |
| `baseline` | As `--baseline`, which wins. |
| `[check.findings]` | Findings the project knows, each with its count or why it is kept. |

`[check.findings]` (`"obs.hot|data/conf.json" = 12`; `check --init` writes it) is a budget of counts, held as
written; the table there but empty knows none (any finding fails). A finding of another identity fails the `findings` row. So does a count up by one under 100, or by a
hundredth from 100. Requests one after another and throttling fail past a fifth more (their counts move with
timing). The
baseline's new warnings share the row (JSON keeps both: `check.findings`, each `identity`, `count`, `known` when it
grew). Known findings now fewer or gone are said (`tighten [check.findings]`; `check.loose`).

A reason in place of a count (`"obs.hot|data/conf.json" = "rewritten by the scheduler"`, `"obs.listed" = "…"`) keeps
a finding on purpose: its `identity` (as `show -f json` and the app's "Copy as expected" give it), or a kind for all of
it; one about several buckets is named by any of them. It never keeps a new warning. `show`, `run` and `check` give
the reason with the finding (`expected` in JSON). A table of reasons alone holds no other finding. 38.0's `[check]
expect = { … }` is refused (64), naming this table: move its entries here as they are.

#### The baseline

The run is held to the baseline's requests, waiting, cost and errors, with `tolerance` of room, and to no warning
the baseline did not have. Waiting past its room (`tolerance` + 50 ms) fails only past half of it again; between, the
row is `unclear` (`unclear` in JSON) and passes: one run's timing.

- `auto`: the one set for the run's program (in the index; the app's too). None, and no limit in `sonde.toml`:
  nothing checked, 64 (as `none` with no limit; `-f json`: `nothing-to-check`, its hint `check --init`).
- A URL is fetched (a CI artifact, presigned). `http://`, or a missing file: 64. `none`: no baseline at all.
- `--set-baseline` sets this run (`baseline for NAME: FILE`) and checks nothing. A run that failed: 64.
- No baseline yet: the budget alone decides, said in every format (`no baseline yet` on stderr and in the verdict,
  `noBaseline`, a quoted line in markdown, a `::warning` in `github`). A baseline of another program is named on
  stderr.

#### Writing sonde.toml

`check --init` writes a `sonde.toml` (or `--config`'s) this run passes: `[program]`; the waiting, commented out;
`baseline = "auto"` (this run, when the program has none); `max-requests` and `max-errors` (the run's, or its
baseline's, plus `tolerance` rounded up: one request of room at least, but none over a baseline of 0 requests), so a CI without the baseline still holds a limit; `[check.findings]`
(`obs.connections` counted 1). What puts data at risk (`obs.rmw`, `obs.deletedfirst`,
`obs.earlymarker`, `obs.mixedread`, `obs.siblings`, `obs.firstpage`, `obs.latekeys`, `obs.leftover`, `obs.metalost`, 48.0's but `obs.tagged`, `obs.neverread`, 50.0's,
a `trial` that broke) is never known: it fails until fixed
(`notKnown`). No
trials.

- A run of no command (`run --listen`) gets no `[program]` or baseline: `check` holds the folder's latest run (a
  proxy's is in the folder it started in). It gets `max-requests` the run's (plus `tolerance`) and `max-errors` the
  run's.
- An imported file (no program; use `import s3://`) or the tour (`sonde run --demo`, also passed over when no run is
  named): refused, 64.
- A run over its program's baseline: written, and said to fail (`over its baseline (requests, …)`, `overBaseline`).
- Refused (64): the file is there; the run failed or sent nothing; `--baseline` or `--set-baseline` given.

It prints the workflow step with the run's command as typed (no value made a secret that was not one) and store (`run-args: -e NAME`, `--url URL`) and `uses:
hxddh/sonde@vN` at this major. JSON: [check-init](schemas/check-init.schema.json).

#### What check says

- The run and program first. Each figure `within` or `over`, by how much (`+23%`); markdown bolds one over its
  baseline, `past the N it may use`. Trials as `run --trial` says them.
- The verdict: `within` or `over` `budget`, `its baseline`, or both, then `, and broke under a trial`. Trials alone:
  `broke under a trial`, `did not break under its trials`, `nothing was tried`. Nothing: `nothing checked`.
- A failed program first: `the program failed (exit 3); within budget`. No request: `nothing reached sonde` (the
  client went around sonde), a failure.
- Retries and throttling after the rows: `retried 3 → 15 times, throttled 0 → 12 (503 SlowDown, 429)`.
- Over a baseline for several runs: since when, with commits (`git`, else `GITHUB_SHA`): `over the baseline since
  a1b2c3d, 2 runs ago; within at 9f8e7d6`, or `the run before, at 9f8e7d6, was within it`.
- JSON ([check](schemas/check.schema.json)): `run`, `program`, `programNamed`, `check.rows` (each `ok`), `trials`,
  `passed`, `since` (`show`'s comparison with the baseline: `verdict`, `change`, `findings`), `pastSince`, and
  `reason`, `programExit`, `noBaseline`, `verify` when they apply.
- `-f markdown`: a pull-request comment ([what it says](ci.md#the-comment)), ending with `SONDE_REPORT_URL`'s link.
  `-f github`: annotations, findings on the line that sent them.
- 64: nothing to check (no budget, baseline or trials; also `auto` with none set: `nothing-to-check`); a `sonde.toml` that does not parse or has an unknown key.

### sonde share

`sonde share [[BEFORE] FILE] [-o FILE [--force]] [--redact]` writes one HTML file
(default `./<run>.html`; refused when there unless `--force`, as every `-o` file is): the app's views,
read-only (figures, findings, operations, output, every chart, a request in full). Nothing is fetched; it opens from
a disk. It holds what the run holds, gzipped (the browser unpacks it): share it as you would the run. Titled by
the program. A browser opens a page of up to about 180 MB of the run unpacked: some 100k requests of a boto3 run,
250k of few headers. Past it nothing is written, exit 70: send the `.sonde` file.

- Two runs: it opens on what changed, as the app's Compare. BEFORE is as `check --baseline` takes it: a run,
  `auto` (the program's baseline) or an https URL.
- What an agent said of the run ([review](#sonde-review)) is on the page (51.0).
- `--redact`: bucket and key names become tokens; only the headers analysis reads are kept; bodies, URLs, request
  ids, output, arguments, the review and the compared run's file name go ([what stays](security.md#shared-runs)).

## Buckets

| Command | Does |
|---|---|
| `sonde bucket size [-f json]` | What a bucket holds and why: versions, classes, prefixes, sizes, incomplete uploads. |
| `sonde bucket uploads [-f json]` | Incomplete uploads (bytes, age, cost; stale past 7 days), or none; the lifecycle verdict; a `next:` command. |
| `sonde bucket abort-uploads [--days 7] [--yes]` | Aborts stale uploads: a dry run, then `--yes`. Audited. |
| `sonde bucket lifecycle [--days 7] [--yes]` | Adds an AbortIncompleteMultipartUpload rule, other rules kept: a dry run (the rules, a line each), then `--yes`. Audited. |
| `sonde endpoints list [-f json]` | Configured endpoints, never their credentials. |
| `sonde endpoints add ID [URL] [--profile P] [--replace]` | Adds one. |
| `sonde endpoints remove ID` | Removes one from `config.toml` (its runs stay). |
| `sonde endpoints test [ID] [-f json]` | Lists buckets and, where the vendor has it, asks STS whose the keys are; a test that fails says what failed (`failure`: no credentials, nothing answered, keys refused, other) and its next step. The app tests an endpoint as it is saved. |
| `sonde endpoints test [ID] --probes BUCKET [-f json]` | The [compatibility probes](probes.md). |

- Each `bucket` command takes `-e E -b B [-p PREFIX]`.
- `add` refuses a taken id (64) unless `--replace`. It takes `--region`, `--path-style`, `--ca-file`; credentials
  come from a profile or the default chain, never the command line. `--profile` with no URL: the profile's
  `endpoint_url` and region.
- `test` with none configured tests what `run` records through (the AWS defaults). Its `next:` line: `run -e ID` and
  the probes, or what to check: the address (nothing answered), the credentials (keys refused), else the URL and
  `--path-style`.
- `--probes` gives each probe's verdict next to AWS's, with why. Verdicts: **pass**, **fail** (a guarantee broke),
  **differs**, **unsupported**, **error** (could not run), **skipped** (needs its own bucket). Then a `next:` line to
  replay a run there. It writes under `sonde-probe/` in BUCKET (naming it is consent) and removes it; audited. Exit 1
  when one failed, 2 when one differs, 70 when they could not run.

### Confirming a dry run

`--yes` runs the plan the same command's dry run kept ([why](security.md#one-safety-model)):

```sh
sonde bucket abort-uploads -b B || [ $? -eq 4 ]   # the dry run: 4 when it lists uploads, 0 when none
sonde bucket abort-uploads -b B --yes             # aborts what it listed; nothing to abort, exit 0
```

- The same command: endpoint (and URL), bucket, `-p`, `--days`. Its latest dry run is the plan.
- Exit 77, nothing changed: no dry run, one older than 10 minutes or already run, or the bucket changed (an upload
  gone or with other parts, another lifecycle configuration). Run the dry run again.
- An upload the dry run did not list is left, said on stderr.

## More

`sonde completions SHELL` (`bash`, `zsh`, `fish`, `powershell`, `elvish`) prints shell completions; `sonde man DIR`
writes the manual pages (`sonde.1`, one per command). Neither is in `--help`. The archives carry both
(`completions/`, `man/man1/`); `install.sh` puts the pages in `share/man/man1` beside the binary.

## Exit codes

| Code | Meaning |
|---|---|
| 0 | Done; nothing to report (`--help`, `--version` too). |
| 1 | Worse than asked: a probe failed; `check` failed; a trial broke; `run --verdict` worse; `replay`: the program won't run on the store. |
| 2 | Only different: probes differ from AWS (none failed); replayed answers differ. |
| 3, 5, 6 | `run --verdict`: the same; unclear; the program failed ([the verdict](#the-verdict)). 5 too: `check` of an incomplete run. |
| 4 | Worth attention: stale uploads or no abort rule; a dry run. |
| 64 | Usage or configuration: an unknown command or option; a value sonde cannot take (`replay --prefix /`); `run` from a script with no store; `check` with nothing to hold the run to (`nothing-to-check`: `sonde check RUN --init` writes a sonde.toml), or an incomplete run as a baseline or `--init`'s source. |
| 65 | Bad data: not a run (no header, another format version, a bad line inside); a CloudTrail document cut short (said where); an import of nothing (an empty file or folder, no S3 requests). |
| 70 | The operation failed: connection, credentials, permission; `run`'s requests not written (a full disk); probes could not run; a replay left objects; the audit log could not take a change's outcome (said); `endpoints add` or `remove` could not write `config.toml`. |
| 77 | Refused before anything changed: an endpoint sonde protects; a `--yes` with nothing to confirm. |
| 130, 143 | `run --trial` interrupted (Ctrl-C, SIGTERM). Otherwise `run` exits as its command did, but with `--verdict`. |

A torn last line or a cut gzip stream is read up to the cut, said on stderr (no 65).

## In CI

[The GitHub Action, the comment, and any CI](ci.md); `sonde.toml`: [configuration](configuration.md#sondetoml).
With no artifact kept from the main branch, set a baseline (`sonde check --set-baseline`, or the app) and keep the
data directory between jobs.

## Findings

Each finding has a kind (`kind` in JSON, what `[check.findings]` may name for all of it), what it saves (requests, time, money a
month), the line that sent it, and the fix.

**Time saved** is its requests' part of the waiting, attributed (`≈273 ms of 739 ms attributed`; `basis: derived`),
of the run's one time: the program's, start to exit (an import's or replay's: its requests' span, said on its head
line). Beside it: a [replayed](#what-limits-a-run) range. How both are reckoned:
[architecture](dev/architecture.md#how-the-figures-are-reckoned).

**The fix** is the [engine's setting](#engine-settings) when an engine sent the requests, else code for the SDK
(boto3, Java, Go, JavaScript, Rust's object_store and AWS SDK), each compiled against it
([tools/fix-check](../tools/fix-check/README.md)).

*1%*: it saves 1% of the run's requests or cost. *One a run*: one finding of the run, about its bucket
([identity](#the-fix-loop)).

| Kind | Found when | Fix |
|---|---|---|
| `obs.hot` | a key read 10+ times between writes, answered the same (found, whole, one ETag); 1% | keep what was read (for the run, or until the program writes it) |
| `obs.commits` | 8+ commits to one table that add under 1 MiB each; a twentieth of requests | one commit for the rows at hand; compaction |
| `obs.relog` | a table's log or metadata read again each time the table is opened | open it once, and pass it on |
| `obs.listed` | a prefix listed 5+ times, nothing written under it between | list once |
| `obs.crawl` | 20+ prefixes each listed under 5 times (partition discovery, a tree walk); 1%; one a run | a manifest, or the table format's metadata |
| `obs.pages` | a listing gone through in pages under 1,000 keys, 10+ requests more than S3 needs; 1% | no `MaxKeys`, no page size |
| `obs.rangeagain` | the same bytes read 10+ times past the first, nothing written between (a Parquet footer per query); 1%; one a run | keep each range read (until the program writes it) |
| `obs.nearranges` | 10+ ranged reads under 1 MiB of one object in one pass, in groups; 1%; one a run | one request a group (object_store's `get_ranges`, or one range sliced) |
| `obs.wholeread` | objects of 1 MiB+ read whole that are also read by range, 16 MiB+ past their ranges and a tenth of bytes out; one a run | read the ranges used |
| `obs.smallreads` | 500+ objects under 1 MiB read whole one GET each, a fifth of requests; one a run | pack into larger files (JSONL, tar) |
| `obs.deletedfirst` | objects read and deleted before what was made of them was written; a warning | write, then delete |
| `obs.earlymarker` | a marker (`_SUCCESS`, `done`) or a pointer (`latest.json`, `current.json`) written while the data it speaks for was still on its way; a warning | the marker last |
| `obs.mixedread` | ranges side by side of one object from two versions of it, with no `If-Match`; a warning | `If-Match` with the first answer's ETag |
| `obs.siblings` | a prefix listed with no slash at its end, and other names' keys (`job-1`, `job-10`) deleted by it (a warning) or read (a note) beside its own | the slash |
| `obs.firstpage` | a listing cut short whose next page was never asked for; a note where the program chose the page's size | the SDK's paginator |
| `obs.latekeys` | 2+ objects written after a folder was listed, whose names sort before the key its next listings go on from (`StartAfter`), and that nothing read; a warning | remember what was done, not the last key |
| `obs.clockkeys` | 2+ writes lost: objects named by the second they were written in, another of the same second taking the name with other contents, nothing having read the first; a warning | a name no other write makes (a UUID, nanoseconds, a count) |
| `obs.nameorder` | a listing followed by a read of the last by name of numbered objects, though another has a greater number (`v9` after `v10`); a warning | the greatest number, or numbers of one width |
| `obs.raced` | a key two looked for at once, both told it was missing, and both wrote, with no condition; a warning | `If-None-Match: *` |
| `obs.passedover` | objects that came while a round was at work, which the next round, going on from a time taken when the last was done, never read; a warning | the time taken before the listing |
| `obs.neverread` (49.0) | 2+ objects that came to a folder it lists, were there for a listing after to name, and were never asked for, though others that came later were: missed, however it was; a warning | go by the names done, not by a place, a count or a time |
| `obs.nameinuse` (50.0) | a numbered name taken for free after a look at its folder, though an object stood there that nothing had read; a warning | the highest number plus one, and `If-None-Match: *` |
| `obs.staleround` (50.0) | 3+ objects of a folder waited for and read again, unchanged, for a second result, and written anew only after; a warning | a folder of its own for each round |
| `obs.ownoutput` (50.0) | 2+ objects made from what the same line had made (`preview_preview_a.jpg`); a warning | results outside the folder that is listed |
| `obs.misspelt` (50.0) | a key not found though it stands there under its other spelling: percent-encoded, `+` for a space, a slash or its bucket before it; a warning | decode an event's key once |
| `obs.deletedinuse` (50.0) | objects of a set deleted while another part of the program was half way through reading it; a warning | keep the set before for longer than a read takes |
| `obs.tagslost` (50.0) | 2+ objects whose tags a later `PutObjectTagging` left out, unread; a warning | read the tags, put them all |
| `obs.renewed` (50.0) | an old object read as the newest of its folder: a copy onto itself had renewed its `LastModified`; a warning | the version in the name, or a pointer |
| `obs.notstored` (50.0) | 2+ bodies refused by `If-None-Match: *` where an object of another size stood, and sent nowhere else; a warning | read what stands there and merge, or another name |
| `obs.partlost` (50.0) | 2+ numbered Parquet, ORC or Avro files written 3+ times by the same process, each over the one before with another content, unread, at least one smaller; a warning | a name of its own for each batch |
| `obs.emptied` (50.0) | a file stored with 0 bytes, of a format that has none empty (`.gz`, `.parquet`, `.zip`, `.png`, `.pdf`…), and left so; a warning | send the bytes, or rewind the stream |
| `obs.sweptunread` (50.0) | 2+ objects that came after the listing a job read by, deleted by a later one with those it had read; a warning | delete the names that were read |
| `obs.offsetlost` (50.0) | a file read before answers 416 to an offset past its end, as it is shorter now, and is not read from its start again; a warning | start from 0 when it is shorter |
| `obs.abortedinuse` (50.0) | an upload found by `ListMultipartUploads` and aborted, whose sender's next part is refused; a warning | abort by age, or a lifecycle rule |
| `obs.classlost` (50.0) | 2+ objects of another class than STANDARD moved by a copy that names none; a warning | name the class |
| `obs.metaignored` (50.0) | a copy sent with `x-amz-meta-*` and no `x-amz-metadata-directive: REPLACE`: S3 keeps the source's; a warning | `MetadataDirective="REPLACE"` |
| `obs.storedasked` (50.0) | 10+ objects asked for with HEAD by who had just stored them, 1% of the requests or cost; information | no waiter: an answered write is there |
| `obs.mirrored` (50.0) | 2+ copies the run made, then listed and deleted unread, their sources still there; a warning | hold what a target should have to all of its sources |
| `obs.stoppedatgap` (50.0) | reads that count up and end at the first 404, with 2+ higher numbers there and never read; a warning | list the prefix |
| `obs.elsewhere` (50.0) | 5+ names answered 404, half or more of what the function asks for, that stand in another folder and are never read; a warning | one way to work out the folder, the same in each process |
| `obs.movedfirst` | inputs copied away and deleted, and only then read and made into something; a warning | make it first, move what is done |
| `obs.overlap` | ranges of one object each beginning at the byte the one before ended with, 3+ joints: that byte is read twice, and joined, the copy is longer; a warning | `bytes=0-99`, then `100-199`: a range's end is its last byte |
| `obs.laterlook` | a write held to the ETag of a HEAD the same function sent just before, when the object had changed since it was read; a warning | the ETag of the read it was made from |
| `obs.deletednewer` | an object read, sent anew by another, then deleted by its name, among others of its folder that were not; a warning | `If-Match` on the delete, or the version read |
| `obs.untyped` | a web site's files stored with no `Content-Type`: a browser downloads them; a warning | the type, by the file's name |
| `obs.cachedlong` | an object written 3+ times with other contents, each told to be kept by caches for a week or longer; a warning | `no-cache`; a long life for names that never change |
| `obs.failed` (56.0) | writes refused for good and never made good, by any code, under any name; or reads (an object, a listing) never answered, while the program went on; a warning | keep what failed, and end with an error while any is left; take only a 404 for "not there" |
| `obs.slower` (56.0) | of a log: one sender's requests to one folder take twice as long or more, size for size, from a moment on; a warning | none: what changed at that moment |
| `obs.unusednames` (49.0) | a folder being written to, listed whole 10+ times, 1,000 names or more, and at most one in 50 of them asked for; a warning | ask for the one by its name (HEAD), or list it once |
| `obs.readagain` (49.0) | 10+ GETs of ranges, and three quarters or more of all it downloaded, 16 MiB at least, bytes it had downloaded before: ranges that overlap; a warning | a range that ends where what is used ends |
| `obs.tagged` | 10+ objects written, then tagged by a request each; 1% | `Tagging` on the write |
| `obs.leftover` | parts written over, fewer of them, and those left of the longer write before read with the new ones; a warning | delete what the new write did not make |
| `obs.metalost` | a copy with `MetadataDirective` REPLACE that does not say again what the object had (content type, encoding, metadata…); a warning | say it again, from a HEAD |
| `obs.coldsmall` | 10+ objects written to STANDARD_IA, ONEZONE_IA or GLACIER_IR that are under 64 KiB, or deleted in the same run: each billed as 128 KiB for 30 days (90) at least; a warning | STANDARD, and a lifecycle rule |
| `obs.piecemeal` | an object read whole and written back whole 8+ times by one writer, no larger at its end (or three or more of them: an array's chunks); 1% | gather the changes, write each once |
| `obs.headlisted` | 10+ HEADs of keys a listing had just named; 1% | what the listing said |
| `obs.growing` | a key written whole 8+ times as it grew, 4 MiB in all going up again, and ended 4× as large | an object for each addition |
| `obs.copied` | 3+ objects read whole and written as they were to another key | `CopyObject`: the store copies |
| `obs.unread` | 5+ GETs left before their end, a tenth of the body or more unsent; no saving said | HEAD for what the object is; a range for a part of it |
| `obs.rewritten` | 10+ writes of what their key held already; 1% | keep a hash of what was last written |
| `obs.headget` | HEAD then GET of one object, 3+ times | GET alone |
| `obs.small` | objects under 64 KiB of a kind, each written alone, in 50+ requests (50 PUTs, 17 uploads of one part), or 30+ of a table's files (Parquet, ORC, Avro, Arrow), a fifth of cost; or 3 multipart uploads of one part under 5 MiB; one a run | batch into fewer, larger objects; one PUT |
| `obs.deletes` | 20+ objects deleted one request each, not on a condition; 1% of requests | `DeleteObjects` (1,000 a request) |
| `obs.rmw` | a key read and written back with no `If-Match`, 3+ times, or once when two of them were seen to overlap | a conditional write |
| `obs.polled` | a key asked for 5+ times while missing (404); 1% against backing off from 1 s to 1 min | back off, a waiter, an event |
| `obs.throttled` | requests throttled (503, 429), or a prefix near S3's rate | adaptive retries, jittered backoff; keys over more prefixes |
| `obs.serial` | requests one after another, one code line and key shape, that 8 at once would finish 100 ms sooner | send them at once, as the operation they are; keys written again and again, a round at a time |
| `obs.connections` | 20+ requests, four in five on a new connection; or those of one line of a program that keeps its client everywhere else (48.0); one a run | one client, made once; each body read to its end |
| `obs.checksum` | uploads a non-AWS store refused for a checksum the SDK added unasked; a warning | `when_required`, or `AWS_REQUEST_CHECKSUM_CALCULATION=when_required` |
| `obs.pool` | the limit is `concurrency` and more at once got more done, or it cannot be told (`obs.pool.untold`) | a pool twice the most at once ([what limits a run](#what-limits-a-run)) |
| `obs.unfinished` | multipart uploads never completed or aborted | a lifecycle rule |
| `obs.orphans` | a table's files no commit of the run came after, or written again under other names before it ([which](recording.md#operations-not-requests)) | the table's cleanup |
| `obs.rename`, `obs.markers` | Hadoop s3a: commits by rename, directory markers deleted | the magic committer; keep markers |
| `trial` | a fault scenario not survived (`trial\|cut-body`; broke: a warning): why, the request, its line ([trials](trials.md)); no saving | the SDK's retries, a per-attempt timeout, a body read to its end, or the rule |

- `obs.hot` of 4+ keys of one folder is one finding, the folder's (a chunked array read row by row).
- `obs.hot` (56.0): of several processes, each keeps its own copy, and the saving is what is left then. Of a program that
  waits between its looks (0.2 s, in most of them with nothing else sent; or a steady second) it is none: it looks for a
  change. Reads that go on for over a minute are saved but for one a minute, and the fix keeps a copy that long.
- `obs.failed`: not a condition not met (a lock, `If-None-Match`), a HEAD, a delete of what is gone, a copy another took first, nor
  anything sent again or elsewhere and answered; nor of a program that ended with an error, which said so itself. Three
  writes or more refused on one ETag are one (`If-Match` sent again as it was). It says from when, and until when.
- Of a log (56.0), one file of many senders: `obs.failed`, `obs.throttled` and `obs.slower` name the sender (a role, not each of its
  sessions), the folder and the time. Failures count where an hour had 5 or more, one in 20 of what was asked; `obs.hot`,
  `obs.unfinished` say since when, where it began midway. `obs.smallreads` is not said of reads under one a second: they come as they are asked for.
  A sender that stops without an error is found only [beside another log](#a-log-beside-the-one-before).
- `obs.hot`: of a key read by range (one ETag and size), its HEADs asked again; the fix keeps what HEAD said
  (DuckDB: `enable_http_metadata_cache`). A HEAD paired with its GET is `obs.headget`'s. The fix drops its copy when
  the program writes the key.
- `obs.rangeagain`: a range is its bytes (`bytes=-8` and the offsets it answered are one).
- `obs.nearranges`: a pass is reads within 2 s of each other. A group is 3+ reads each within 1 MiB of the last, at
  most 8 MiB, skipping no more than it reads (not `obs.rangeagain`'s). It saves the round trips past each group's
  first.
- `obs.wholeread` saves bytes (egress when charged); `obs.smallreads`, the GETs left once objects are 64 MiB shards.
- `obs.small`: of a kind is ten or more in one folder, or one key shape (as in an identity) across folders
  (`out/part-{n}/rec.json`).
  Identity `obs.small|<bucket>`; the one-part uploads, `obs.small|`.
  Not counted (47.0): an object with metadata of the program's own or a page's file (an image, a script, a style), one the
  run deletes again, one read by the name another object gave.
- `obs.rmw`: writes back by `PutObject`, `CompleteMultipartUpload` or `CopyObject`. A warning for two writers (requesters,
  or SDKs by product and version, not their `m/` features) or interleaved reads and writes (reads overlapping in time,
  a read written back twice, a write before its read ended, as threads do); one writer one at a time (GET, GET, PUT
  included), a note (safe while alone). An import's: not known which.
  A key read by one function five times or more for each time another writes it is looked at, not written back (46.2),
  nor is a pointer (`latest.json`, `current`) its one publisher reads for what it published last (47.0).
- `obs.deletedfirst`, `obs.earlymarker` go by the order requests were sent and answered in, and by names. Nothing is said
  of a delete with any write between it and the reads (that may be the replacement), nor of data that follows a marker
  by more than 5 s (another job's).
- `obs.mixedread`: a read of a log's end after it grew is none. `obs.siblings`: not where every key goes on
  from the prefix (`part-0001`: a stem, and meant). `obs.firstpage`: not a page of under 100 keys, nor one whose keys
  are deleted once done with (a queue).
- `obs.rangeagain`, `obs.nearranges` (47.0): not a Parquet or ORC file's end read twice by one scan, nor a download split in
  parts sent at once.
- `obs.clockkeys`, `obs.nameorder`, `obs.raced`, `obs.passedover`, `obs.laterlook` and `obs.deletednewer` (48.0) are said of what happened in the run, not of what could:
  two writes of one second that did not meet, a race that one copy won, are none.
- 50.0's go by what became of the data, however the program came to it, and each needs the whole of it in the run: the write
  that stood there, the one that took its place, and nothing that read the first. `obs.notstored` is not said of a body under
  512 bytes (a lock is meant to lose), nor `obs.deletedinuse` of who deletes what it has read (a queue).
- A batch of deletes whose `Errors` nobody reads is no finding: a run where every key was deleted does not show it.
  [`--trial=denied`](trials.md#its-data-after-a-crash-and-of-two-at-once) does.
- `obs.untyped`: only of a folder with a page (`.html`) in it, and of a program that says no type of any of them.
- `obs.latekeys` is what a run shows of itself; [`--trial=late-object`](trials.md#scenarios) tries it of a program whose
  data all came in time.
- `obs.polled`: none when its waits already grow (1.4× each, or half a minute).
- `obs.throttled` says the rate its prefix was refused at (the median, from 3); a warning when a request gave up after
  its retries or a tenth were throttled.
- `obs.serial`: one a loop (`obs.serial|b/in/{n}.json|read|job.py load`); loops under 100 ms count when together they save it,
  each a tenth. Each chain's saving is its own. A loop whose requests are already 8 or more at once somewhere in the
  run is none. Not: a HEAD paired with its GET, a missing key asked again, a conditional write, a request that must
  wait ([what waits](dev/architecture.md#how-the-figures-are-reckoned)). A loop the program's run before found is found
  down to 50 ms (`heldFindings`); one under 200 ms is `nearThreshold`, and `check` fails no run for it (`check.near`)
  nor says it gone. In a diagnosis, a loop its other findings' fix leaves under 2 requests of (a key read 40 times,
  cached) is no member: nothing is left to send at once.
- `obs.copied`, `obs.rewritten` go by the ETag, the store's own word for a content; where it says none, nothing is
  said. `obs.unread` is a lower bound: an object small enough to be in the sockets whole was sent, read or not.
- A fix is in the program's own calls (46.1): asyncio for a program that awaits aiobotocore itself (no code where a
  package does, as s3fs), boto3's `TransferConfig` for its transfers (boto3 1.38 on: an older one's requests do not say they are a transfer's).
- `obs.connections`: not after 30 s idle (it may have closed); not of a run recorded before 34.6.0, nor an import.
- `obs.pool` (38.0): of the run's timing alone, `nearThreshold` always: `check` fails no run for it. Its saving,
  `modelled`, is half the time the pool was full when more at once got more done (were the store to keep up with
  twice as many); otherwise not known (0, said so). Its fix is `limit.fixes`'. Judged against the program's run
  before (`run.poolBefore`, 39.0): a larger pool than its that made the run no faster by a tenth is the store's limit,
  said so, with no larger pool; a run before that read more at once not to help is held so until a run reads that it
  does.
- `obs.checksum`: uploads only (`PutObject`, `UploadPart`, `CompleteMultipartUpload`, a POST); refused is a 501, or a 400 about the checksum; the SDK adds one unasked from boto3 1.36, Java 2.30,
  Go v2 and JS v3 of 2025 (by its user agent).

**Seen, or could be** (50.0). A finding of something wrong says whether it `happened` in this run or `could`, and then what it
needs (`needs`: another writer, a crash, a reader at that moment). `show` prints *not seen in this run: it needs …* under it.

### Premises

What must hold for a run to be right, and nothing in it makes sure of (49.0). No mistake was seen: these are not findings,
and `check` does not fail on them. `sonde run` says up to three; `sonde show --by premise` and the app's *Data* charts, all.

| Kind | What must hold | What makes sure |
|---|---|---|
| `oneWriter` | no one else commits to the table meanwhile: its commits went with no condition, or took no lock (54.0) | said for its format: a commit service (`S3DynamoDBLogStore`), a catalog, a lock provider |
| `alone` | no one else writes an object between its read and the write back | `If-Match` with the ETag read |
| `stillMissing` | no one else makes it between the look that found nothing and the write | `If-None-Match: *` |
| `oneVersion` | no one writes an object while it is read in pieces | `If-Match` with the first answer's ETag |
| `sameDeleted` | no one writes an object between its read and its delete | `If-Match` on the delete |
| `takenAsDone` | an object already there (412) holds all this write would have | read it and compare |
| `inOrder` | each new name sorts after the last one seen | go on from some way before it, skip the names done |
| `nothingAfter` | what comes after the last listing is another run's to read | list until nothing new is there |
| `noOnesInUse` | what was stored within the hour is no one's in use when it is deleted | delete only what is older |

- A table's own files, and names no one else would write (a UUID's, a temporary folder's), rest on nothing said here: the
  table's commits do, once. `show` says of each table that several writers are safe, where a condition, a lock or its
  catalog makes them so.
- One a finding says broke in this run is the finding's, not said again.
- Read from the requests: a lock, or one writer by design, is not seen. [`--trial=other-writer,new-file`](trials.md#what-it-rests-on)
  shows what the run is worth when one does not hold.

### Engine settings

When an engine (by its table format's files) or a tool (by its user agent) sent a finding's requests, the fix is its
setting and value. `where` is the `file:line` that sets it now, when sonde finds one. No SDK code is offered for a
program that does not call the SDK.

| Engine | Finding | Setting |
|---|---|---|
| SlateDB (`Db`, a writer; `DbReader`) | the manifest listed or read more often than its default | `manifest_poll_interval`: `1s` (`Settings`, `SlateDb.toml`) or `10s` (`DbReaderOptions`), with the period seen |
| SlateDB | small WAL files, flushed more often than every 500 ms | `flush_interval = 1s` (a write waits up to it to be durable) |
| DuckDB | HEAD before GET; a file asked with HEAD again while read by range | `SET enable_http_metadata_cache = true` |
| DuckDB | a file read again and again | `SET enable_external_file_cache = true` (1.3+, on by default there) |
| rclone | HEAD before GET; small files in parts; throttled | `--s3-no-head-object`; `--s3-upload-cutoff 200Mi`; `--tpslimit` half the peak a second |
| s5cmd | throttled | `--numworkers` half its most in flight (its one knob on rate) |
| Trino (`app/Trino` in its user agent) | throttled | `s3.retry-mode=ADAPTIVE` (native S3 file system) |
| Hadoop s3a (Spark too) | commits by rename; markers deleted | `fs.s3a.committer.name = magic`; `fs.s3a.directory.marker.retention = keep` (default from 3.4.0) |
| Delta, Lance, Iceberg | orphans | `vacuum` (delta-rs; `VACUUM` in Spark), `cleanup_old_versions`, `remove_orphan_files`, on the table's path |

**A Python data tool** (pandas, Polars, pyarrow, deltalake, pyiceberg, Lance, s3fs, Zarr) is told what to change in its
own calls, not in an SDK the program does not call: one commit for the batches, `DeltaTable` opened once and passed on,
`pl.scan_parquet` of the folder, `allow_delayed_open`. Each was made in a program of that tool, and its requests counted
([how often it is right](accuracy.md#from-the-problem-to-its-end)).

Each finding says who can make its change (`mend.who`): `code` (the program's own calls), `setting` (of the engine or
table `mend.of`, else the bucket's), or `library`: the requests are the engine's own (Hudi listing its folders, Iceberg
reading its metadata again) and no change to the code or a setting is known to leave them out. Those are said without
advice and count in no saving; `show` folds them into one line, `--all` says each. Absent where sonde does not know.

The CLI edits nothing: an agent sets `key` to `value` at `where`, and `run --verdict` says whether it worked. The
app's *Change FILE:LINE…* shows the edit as a diff and writes that line alone on confirm, with Undo; Run again says
what changed. Only for a plain settings line set once ([when](dev/architecture.md#how-the-figures-are-reckoned)).

## What limits a run

Of the time, `show` (and `run`) says first the one thing most of the run's time went to, and its share (`limited by round trips
one after another: 65% of the run's time in 91 requests, about one at a time`; `limit`). The time is split by each
request's [attributed](#findings) part at its first byte: the program's own (nothing in flight), waiting for first
bytes, transfer, throttled, other failures.

- First bytes over many requests about one at a time (under 1.5 in flight): `roundTrips`. With the client at its
  most in flight (4+) half its waiting or more: `concurrency`, when a larger pool is offered; else (more at once read
  not to help) the store's, `firstByte` with its `atOnce` (40.0: one verdict, not both).
- Every request failed: why, in place of the limit (the store never reached, the keys refused, no bucket, the codes).
- `concurrency` (38.0) says whether more at once got more done (`limit.atOnce`, the app's *More at once, more
  done?* read over 6+ slices): `rises` (a larger pool should finish sooner), `flat` (from about `from` at once
  requests held near `rate` a second: the store or the network, no fix), `narrow` (about as many throughout: too
  little change to tell). Unless `flat` (or the run before says otherwise: `obs.pool`), `limit.fixes` give a pool
  twice the most at once, a diagnosis of its own too (`obs.pool`): DuckDB's
  `http_client_pool_capacity` (and `async_threads` only where its default, 4 × cores, is lower; `threads` before 2.0)
  for DuckDB's requests, else boto3's
  `max_pool_connections`, Java's `maxConcurrency`, JS's `maxSockets`, Go's `MaxIdleConnsPerHost`, the run's SDK first.
- Under half the time with another within a tenth: both, `no one limit`.
- Timed to the second (an import), sent by several services (56.0), or no time accounted for: it cannot tell.

The next line (where the time went) does not repeat the program's own time when it is the limit, and says once that
the demo store's times are indicative.

Figures say what they rest on (`basis`): `measured` (counted or timed), `derived` (by a rule from what was measured:
the waiting attributed, a price) or `modelled` (a range, `low`–`high`).

**Replayed** (modelled; `simulated`): the run without a finding's requests, its chains of requests timed again, read
two ways for `low`–`high` (`replayed without them: the run in 466 ms–590 ms, not 739 ms`). When the two are more
than half apart, or the same as the saving said above it, only the attributed saving is said. Requests one after another sent 8 at once: at least the waiting
less twice the 8-at-once time, at most the attributed saving
([the model](dev/architecture.md#how-the-figures-are-reckoned)).

**The slowest** (`--all`; `tail`): of 50+ requests, the slowest hundredth (5 at least): up to the first byte
(connection, TLS, the store), transfer, failed attempts, new connections.

**A busy prefix** (`headroom`): of a prefix with 20+ requests, the multiple of its load that reaches S3's rate per
prefix (11,000 reads, 3,500 writes a second). It runs from its busiest second (`low`) to its steady rate (`high`).
Throttled 3+ times: the median rate it was throttled at (that kind's requests in the second up to each). Modelled: S3
partitions keys as it sees fit, so this hints at a hot partition. Said when throttled or under 10× (all with
`--all`).

**Who sent what** (`--all`; `ledger`): each [code place](recording.md#which-code-sent-a-request) (an import's requester) with its
requests, bytes each way, attributed time, errors, cost and findings. The busiest 12; `show --by caller` has all.

## The fix loop

A finding's **identity** across runs is its kind and what it is about (key, prefix), without counts or what changes
between runs. In a key, a `name=value` folder's value is `{v}`, a UUID `{uuid}`, a date `{date}`
(with a time, `{time}`), a word of 6+ hex digits or a long mixed id `{id}`, any other digits `{n}`. So
`in/year=2026/month=11/day=13/hour=10/conf.json` is `obs.hot|b/in/year={v}/month={v}/day={v}/hour={v}/conf.json`,
`part-00000-<uuid>-c000.snappy.parquet` is `part-{n}-{uuid}-c{n}.snappy.parquet`, `job-3fa2b1c9` is `job-{id}`.

- Two findings of one run that would read the same (`t00/` and `t01/` listed again) keep their keys. A one-off
  sibling (yesterday's `_SUCCESS`, read once) does not count.
- HEAD-then-GET is about its folder. A read written back, deletes one at a time, small writes and reads, a crawl, a
  range read again and whole reads are about their bucket (`obs.rmw|data`). That is one a run, whatever key its text names.
- Several buckets: each, sorted (`obs.small|data,logs`), the same finding as one of its kind sharing a bucket (with
  `data` cleaned up, it is less, not fixed beside a new `obs.small|logs`).
- Requests one after another: one a loop, `obs.serial|<key shape>|<read or write>|<file function>` where the code is
  known (`job.py load` of `job.py:10 load`): a line moved by an edit above it is the same loop, and loops of one
  function asking the same of one key shape are one.
- The rules have a version (7), kept with the findings; older findings are remade by these when read
  ([versions](dev/architecture.md#how-the-figures-are-reckoned)). `[check.findings]` is read
  by today's rules (`"obs.small|/"` names the finding of its kind).

**Counts**: a run is compared with the run named by `run --since`, else the program's last run that did not fail,
recorded in the same folder (another checkout's runs of `etl.py` are not this one's). It goes by counts (times listed, read,
throttled), not thresholds: 6 polls, under the threshold in one run and over it in the other, are `6 → 6`, open. A
count (a finding's, a failure's, `run --verdict`'s) moves only past chance, alone and against the run's other
requests ([the test](dev/architecture.md#how-the-figures-are-reckoned)). So 3 → 4 and 0 → 1 are chance; 0 → 5,
12 → 30 and 10,000 → 10,400 moved. Twice the run with twice the failures is as many. Requests one after another and
throttling too, by their requests, whatever their timing.

| State | When | Says |
|---|---|---|
| fixed | gone at any threshold (over it before, or under it and kept as less) | its requests saved and the time its plan attributed (`40 fewer requests (1.5 s attributed)`), or either alone |
| less | still there (at any threshold), fewer | the same, `· 92 → 41 · 51 fewer requests`; under its threshold now, said as the finding read |
| more | still there, more | `↑ more … · 92 → 216` |
| new | none of it before (fixed then, or never seen); every finding of a first run | |
| open | as much in both | `N still open, as above`; a run again: its diagnosis on a line, `· open … (at etl.py:18 main)` |

Each kind of failure the program gave up on (status and S3 code, `no answer`; throttling is its own finding) is
compared too: one that moved is `obs.errors|500 InternalError`. A 500 retried into a 200 is the store's noise.

Not compared: a run that failed (`the run failed (exit 3); not compared`; the next is compared with the last that did
not); a run of no request (`nothing reached sonde: the run recorded no request; not compared`, `since.empty`), never
the run before either. Runs ending out of order each add their findings; an older one changes nothing a newer said.

**When the work changed**, savings do not count: a smaller workload is not a fix. It is said first, once. The
command changed: `the command changed (--limit 200 → 20)` (`commandChanged`; not a trial's place; `sh -c X` and
`bash -c X` are `X`). Or, same command, the workload grew by half (`the workload grew (objects 120 → 402, 3.4×)`,
`workloadChanged`) or shrank by a third (`the workload shrank`), in objects asked for
([how](dev/architecture.md#how-the-figures-are-reckoned)). Reading 400 files, not 30, is no fix; the same files in
fewer requests is.

**The SDK changed** (name and version, from the User-Agent), or sends another checksum header (its `m/U` feature): said
once (`the SDK changed: boto3 1.35 → 1.36, now sends x-amz-checksum-crc32`; `sdkChanged`, also in `check` and its
comment). No other header counts. To a store not AWS, a new checksum comes with the setting that limits it (`;
should the store refuse it: AWS_REQUEST_CHECKSUM_CALCULATION=when_required (or …)`, the SDK's own when known;
`sdkChanged.fix`).

**What the run leaves**: other objects than the run before (same command) are said (`leaves 2 objects fewer, 1 of a
kind it no longer writes than the run before (b/out/_SUCCESS)`; `since.change.left`), read as a trial reads them
([trials](trials.md#how-results-are-read)): which stand, never their content. A batching fix leaves fewer on purpose;
one that only reads differently should leave the same.

### Time and noise

The wall time is said once, on the `since` line (`time 4.51 s → 3.64 s (-19%)`), never as a finding's saving. It is
from the first request to the program's end (`wallMs` in `show`, `check` and `since`), so a hook's or an
interpreter's start does not count; the whole of it is said after (`970 ms → 1.35 s in all`, `programMs`). The
program's noise comes from its earlier runs in the same folder alike in command and findings (up to 5, no fix between; counts of 100+
alike to two digits): `its runs vary by 120 ms` (`noiseMs`). It is the band two runs differ within 19 times in 20
([how](dev/architecture.md#how-the-figures-are-reckoned)). A change within it is `within noise` (`withinNoise`): no
time saved or lost.

- One such run: `check`'s room for one run stands in (`tolerance`, else a tenth, + 50 ms: `within 10% + 50 ms of one run: not
  told from noise`). Two: the band is never under that room; three, never under half of it.
- The time alone says worse or better only clearly past the band: 1.5 × a band of 3 runs or more (`noiseRuns`), 3 × a
  band of fewer or the room. Past the band and short of that: `unclear`, `run it again`.
- A trial's clean run of another command than the program's runs (`etl.py 40` of a program run as `etl.py`) is
  compared with none, and none with it.

**Measured and predicted**: a finding fixed or less has `savedRequests` (its requests no longer sent) and
`predicted` (`ms`, `low`–`high`): its share of its diagnosis's `savesMs`, so the predictions add up to what the plan
said, each request's time once. The time moved is weighed against the predictions added up: within, under, over
(past the range by the noise; inside the noise it is said `more than predicted, within the runs' noise`), or within noise (`predicted 120 ms–273 ms less for the 1 finding fixed (273 ms attributed); measured 190 ms less:
within the prediction`; `since.change.calibration`). With no band yet, against `check`'s room, `provisional`: in JSON only, not in text. Each
request gone is credited to one finding.

**Kept**: each program's findings (open, less, fixed with its saving) and recent times are in its runs folder's index
([where](dev/architecture.md#how-the-figures-are-reckoned)); `run`, `show` and the app update it on reading the
newest run. `run`, `show` (`since`) and `check -f markdown` say findings the same way.

## Cost

A run's cost is its requests and bytes out at the vendor's list prices (AWS, GCS, OSS, R2, B2, Wasabi, Tigris; one's
own store is free), unless `[settings.prices]` says others ([configuration](configuration.md#configtoml)). JSON:
`cost` (`requests`, `transfer`, `storage`). The Time pane stacks what was spent over time (requests and bytes out,
the bytes as egress only where that is known); storage is a month's price, said, not stacked.

- A request answered 5xx is not billed, nor its bytes (a 503 retried into a 200 is one request).
- Bytes out are egress only when read from outside the region, which sonde cannot see: unless the endpoint says
  (`egress = true` or `false`), they are said, not counted (`read 12 GiB ≈ 1.08 USD egress if read from outside the
  region`). `[check] max-transfer` holds them.
- Apart: what the run left stored, a month (`left 2.0 GiB stored ≈ 0.05 USD a month`), and on a versioned bucket the
  versions it made noncurrent, until a lifecycle rule expires them.

## Money a month

An imported log's cost is also said a month at its own rate (over a minute at least): `≈ 37.58 USD a month at this
rate`. A program's, when `sonde.toml` says how often it runs (`[program] runs-per-month = 200`, for the program
`runs` names or every program in the folder): `≈ 4.10 USD a month at 200 runs a month`. Savings are then a month too.
Without either, the cost is the run's. JSON: `month` (`times`, `from`: `log` or `runs`, `cost`); a finding's
`savesCost` times `month.times`.
