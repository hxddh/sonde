# Performance

Measured on a Linux x86_64 VM, 4 vCPU (Xeon @ 2.10 GHz), no GPU, release builds. A baseline, not a benchmark:
rerun the commands to compare on your machine.

## How to reproduce

```sh
cargo build --release -p sonde-cli
bash scripts/ui-tests.sh perf                                   # headless UI: 100k rows, 500 scroll frames
cargo run --release -p sonde-proxy --example overhead           # proxy overhead (OVERHEAD_URL, OVERHEAD_BUCKET, AWS keys)
cargo run --release -p sonde-analysis --example scale -- 1000000   # a synthetic run of a million requests
```

The size budgets, each in a process of its own as CI runs them (a test's peak memory is then its own):

```sh
for t in $(cargo test --release -p sonde-analysis --test budgets -- --ignored --list --format terse | sed -n 's/: test$//p'); do
  cargo test --release -p sonde-analysis --test budgets -- --ignored --nocapture --exact "$t"
done
```

The UI measures use the built-in demo endpoint (bucket `demo-large`, 100 000 keys), so they measure sonde, not the
network.

## Recording proxy

The same 1 KiB GET against a local RustFS, 2 000 times direct and 2 000 through sonde (interleaved):

| | p50 | p90 | p99 |
| --- | --- | --- | --- |
| direct | 0.478 ms | 0.694 ms | 1.047 ms |
| through sonde | 0.684 ms | 0.812 ms | 1.108 ms |
| **overhead** | **+0.21 ms** | **+0.12 ms** | **+0.06 ms** |

Covers parsing, re-signing, the record and the extra loopback hop. CI runs it in the `record` job.

**The program's sockets send at once** (`TCP_NODELAY`, as the store-facing ones always did). Without it an answer of
a few pieces (8–64 KiB) waited ~40 ms on Nagle and the program's delayed ACK, a wait no record could see
(`crates/proxy/tests/timing.rs`: 44 ms a GET through sonde against 0.1 ms direct, the record saying 1.1 ms; now
1.1–1.6 ms, the record within 0.5 ms). `footer_v1.py` (91 serial requests, boto3, moto behind 25 ms), measured 2026-11-22: 4.3–4.5 s
through 29.0, "your program's own 1.5–1.6 s"; 2.9–3.2 s through 30.0, own 0.2–0.3 s; ~3.0 s direct (3.3–3.6 s less
Python's 0.5 s start).

**What the program does between requests (44.0)** is looked at from outside (the CPU and memory of its processes) and, in
Python, by a thread every 2 ms. 1,500 GETs one after another by boto3 on the demo store, five runs of each, taken in turn:
the median request 2.00 ms under 43.0, 2.02 ms under 44.0, 1.87 ms with `--no-callers`; a loop that computes, no
slower past what its runs vary by. The run's file: 130 KiB and 133 KiB.

## Large runs

**A million requests take about 340 MiB of memory** to read and analyse, on four cores in half the time of one (53.0, below); `show --since` of two, about 500 MiB
(it reads one run at a time). Memory grows with the requests: about 350 bytes each (a record's 104 bytes and what
it shares, its operation's 88, and the analysis's room), so 8 GB holds about twenty million. An imported access log
took about 700 bytes a request until 39.0 (a million lines peaked at 677 MiB): each record kept its requester in a
part of its own; it is held with the user agent now, shared, and 300 thousand lines read in 145 MiB.

Measured 2026-11-14 (22.0), release build, `/usr/bin/time` (peak resident memory), the commands once, the budgets
twice (their ranges below). The runs are the budgets' lake job with real headers (`crates/analysis/tests/support`):
a million requests, 170 MiB gzipped, 1.6 GiB of JSON lines.

The times are of one core; since 53.0 what can go at once does (below).

| A million requests | Time | Peak memory |
| --- | --- | --- |
| `sonde show` | 8.5 s | 351 MiB |
| `sonde show -f json` | 13 s | 350 MiB |
| `sonde show -f json --requests` (1.6 GiB of JSON) | 38 s | 349 MiB |
| `sonde check --baseline` (another million) | 17 s | 391 MiB |
| `sonde show --since` (two millions) | 20 s | 510 MiB |

Budgets (`crates/analysis/tests/budgets.rs`): CI runs each test optimised in a process of its own and fails it past
its peak memory (what is measured and about an eighth more), which moves by a few percent from run to run. Time
moves with a shared runner: it is said in the job's summary and fails only past several times what it takes.

53.0: each thing is worked out once, and the parts that need nothing of each other go at once, on four threads at most, from ten thousand
requests on (`crates/analysis/src/at_once.rs`). The same million, `sonde show`, on a container of 4 vCPU: 52.8 s
and 347 MiB (its most, the program's own pages included) under 52.0, 25 to 27 s and 350 MiB under 53.0, their text and JSON the same byte for byte. Three things grew faster than
the run: places by objects (`detect/passed.rs`), folders by requests (`came.rs`), a finding's requests looked up one by one.
Parts at once would hold more memory, in two ways. glibc keeps what a thread lets go of for that thread (437 MiB), unless told to
give it back (`crates/heap`). And what each part makes adds up (380 MiB): each says what it holds, and waits for room (`at_once::within`);
with no bound at all it took 23 s.

47.0 also finds where a million requests' keys came from and what data came late, in 373–381 MiB (388–400 before the blocks read at once were bounded; 374 for 46.2 in CI); the Time pane of
them 317.

50.0: 339 MiB, where 49.0 took 391 on the same machine: a name (a key, a bucket) is a pointer of one word, not two, in
each record and each operation.

46.2 also finds what puts data at risk, the order of publishing and the history of objects, in 377–393 MiB: requests in
flight are counted with half the memory.

46.1 finds what became of the bytes and what could go at once in the same million: 376–395 MiB over five, 46.0 398 in CI. Three
things paid for it: the replay's order goes sooner, an operation's kinds and answers are held once a combination, and what
the parsing threads made is copied out, so that their memory is the next block's.

45.0 lets the replay's order go before the run's whole time is reckoned: 393 MiB, the hooks' 0.1 ms a request more in Node.js (V8's
profile), none in Python. 44.0's timeline and operations are worked out of the same million: on one machine, 386 MiB and 20.8 s under 43.0, 391 MiB
and 19.1 s under 44.0 (that machine takes twice the times below). They hold nothing a request long but its answer's time,
and are worked out once the run held again for its savings is let go.

| Budget | Measured | Peak memory, held at | Time, held at |
| --- | --- | --- | --- |
| a million read and analysed (`show`) | 333–339 MiB, 8.4–9.1 s | 375 MiB | 45 s |
| two runs of a million compared | 490–548 MiB, 20–21 s | 560 MiB | 120 s |
| an outage of 300 thousand | 217–234 MiB, 3.6–3.8 s | 275 MiB | 30 s |
| small multipart uploads, 300 thousand | 195–199 MiB, 1.9–2.0 s | 270 MiB | 30 s |
| the app's first view of 100 thousand (records whole) | 221–229 MiB, 1.7–2.1 s | 255 MiB | 6 s |
| a sorted page of operations | 48–57 ms | | 1.5 s |
| the Time pane of a million: its rows (bounded by its slices, under 2 MiB) and a tenth reckoned alone | 294–299 MiB, 6.9–7.8 s | 330 MiB | 45 s |
| an import of a CloudTrail file of 300 thousand events (544 MiB of text, gzipped) | 18 MiB, 18 s | 32 MiB | 180 s |
| a lean reading of 50 thousand requests and 200 MiB of the program's output | 40 MiB, 1.1 s | 64 MiB | 30 s |
| a footer read again with a write between each two reads, 400 thousand (`show`) | 174–186 MiB, 2.8 s | 210 MiB | 12 s |
| 20 thousand prefixes listed in turn with a write between each two listings, 400 thousand | 224–234 MiB, 3.7–3.8 s | 260 MiB | 15 s |
| 200 thousand prefixes each listed twice, reckoned as the run before (its traces) | 306–315 MiB, 4.6–5.0 s | 350 MiB | 30 s |
| a folder of 100 thousand names listed 200 times and followed, 290 thousand requests (49.0) | 155–158 MiB, 6.0–6.3 s | 172 MiB | 12 s |
| an import of an OpenTelemetry trace of one document, 300 thousand spans (240 MiB of text) | 17 MiB, 6.3 s | 32 MiB | 120 s |
| an access log of 300 thousand lines, imported, read as `show` (three user agents, four requesters) | 145 MiB (debug build), 21 s | 165 MiB | 30 s |

The CloudTrail import and the lean reading measured 2026-11-26 (33.0), once each, on a 4 vCPU container with other
builds running beside it. The outage, the first view, the Time pane and the last four measured 2026-12-05 (35.0) on
the VM above, two or three runs each, with other builds running beside it (load 8–9): their times are longer than
alone; the million and the two millions measured within their ranges above (340–348 MiB, 416 MiB). Each memory
budget is a tenth over the top of its range.

**What was quadratic** (34.9, the same VM, `sonde show -f json`, the findings the same byte for byte after): a
run's reads asked whether their object was written between two times, and its listings whether a key under their
prefix was, each by a scan of the bucket's writes; they are now a search of the writes by key, and every prefix
answered at once by a sweep of the writes in time order (`Writes` in `crates/analysis/src/detect/mod.rs`).

| `sonde show -f json` | 34.9 | 35.0 |
| --- | --- | --- |
| 200 thousand: a footer read again, a write between each two reads | 6.5 s, 88 MiB | 0.9–1.1 s, 96 MiB |
| 400 thousand: the same | 29.4 s, 170 MiB | 2.0 s, 166–178 MiB |
| 200 thousand: 20 thousand prefixes listed in turn, a write between each two | 15.7 s, 167 MiB | 1.7 s, 163 MiB |
| 400 thousand: the same | 36.8 s, 322 MiB | 3.6 s, 310 MiB |
| 400 thousand: 200 thousand prefixes each listed twice | 3.5 s, 425 MiB | 4.3 s, 291 MiB |
| the same, `--since` itself (both runs reckoned, with their traces) | 17.9 s, 962 MiB | 12.0 s, 409 MiB |

A listing of one prefix is an operation held in place as a GET is (35.0: before, two phrases behind a pointer, some
600 bytes); and a run's findings at any threshold, what a finding of the run before is told apart from, are the
thousand of a kind that weigh the most (before, every prefix listed twice was one, a KiB each).

How:
- **The record** (`reqlog::Record`, 104 bytes): its kind and method are interned `Name`s (2 bytes each), its bucket a
  text the run's records share (41.0: a run can name more buckets than a process has names); a
  size and the first byte's time take 8 bytes each; its query and headers are one list behind a pointer that records
  holding the same share; what few have (an error's body, a fault's mark) and what no analysis reads (the URL, the
  endpoint, the region, the store's ids) is behind another, there only when needed.
- **The reading**: the file is streamed and parsed on every core; a lean reading (what `show` and `check`
  use) borrows a line's text and makes only what it keeps, the headers an analysis reads; repeated text is shared.
- **The operation** (104 bytes): one request that went through is its record's names in place; any other's phrases,
  notes and outcome are behind one pointer; titles are made when asked for.
- **The analysis**: counts, signals, profile, operations and findings are computed once, one after another (threads
  each kept what they let go: a fifth more memory, for 2.5 s less); work is done on sorted indexes and tables by id,
  not per-request maps and copies; a run's traces keep their counts and words, not the requests they name.
- **The program's output**: a lean reading reads past it (`RunFile::open_lean`); what shows its lines (the app's
  run, a shared page) asks for it (`open_lean_with_logs`).
- **The output**: `show -f json` writes the requests only with `--requests`; JSON is written as it is made; the app
  gets a page of operations at a time; `show --since` reads one run at a time. The app also caches each finished
  run's figures in the folder's index and reads a live recording incrementally.

## Import

`sonde import FILE|FOLDER` holds 24 bytes a request, not the file (`crates/analysis/src/import/stream.rs`): the
source is decompressed and parsed as it is read (an event or an entry at a time; a `Records` document, a HAR's
`log.entries`, or lines), each request is written at once to a file beside the run to be, and the run is written
from that file once the end of the source has said its order (by time), its numbers and the host most of it went to.
An OpenTelemetry trace of one document is read a span at a time, with what its resource says (34.9 read it whole
into one JSON value: 4,372 MiB for 300 thousand spans, 240 MB; 128 MiB in 35.0 with the summary after, as its JSON
lines took).
Its summary is then read lean, as `show` reads a run. 32.0 held the file's bytes, its text, its JSON document, its
`Records` again and every record, then read the run whole for the summary: some ten times the file. The app's import
and `import s3://` (many small files) still read each file whole.

## The plan

A finding's time saved is its requests' parts of the waiting ([findings](../cli.md#findings)), reckoned
in one pass over the run and summed per finding; 29.0 reckoned the run again for each finding (its intervals
collected and sorted, its cost and bytes added up), a fifth more time at a million. Measured 2026-11-22 (30.0) on a
shared 4 vCPU VM (load 3–6, other builds running), the same binaries alternated:

| A million requests | v28.0.0 | v29.0.0 | 30.0 |
| --- | --- | --- | --- |
| the budget's `show` (4 runs each, median, range) | 10.7 s (9.1–11.4) | 11.3 s (9.3–12.8) | 9.6 s (9.3–10.7) |
| its peak memory | 343–352 MiB | 343–348 MiB | 346–354 MiB |
| the scale example's `plan:` (rank, in all, diagnoses; 3 runs) | | 2.0–2.4 s | 0.98–1.09 s |

## Headless UI

`nsh test --trace` (`scripts/ui-tests.sh perf`), debug host: Browse › demo-large, flat, load all 100 000 rows, scroll
the table 500 frames down and back, in a 960 × 640 window. CI's `ui-perf` runs it on main's pushes, and holds a release.

| Measure | sonde 0.1.0 (terminal host, gone in 29.0) | 32.0, Native Shell `v0.7.0` (three runs) |
| --- | --- | --- |
| Load 100 000 rows (debug native module) | 3.53 s | 0.57–0.61 s |
| 500 scroll frames down / back up | 3.14 s / 3.16 s | 1.61–1.66 s / 1.53–1.73 s (3.2–3.3 ms/frame) |
| Commits during the scroll | 210 | |
| Mount items per commit | median 16, p95 17, max 153 (the first frame after *Load all*) | |

32.0's on a Linux container (4 vCPU Xeon @ 2.30 GHz, 15 GB) with other builds running beside it.

The scroll's work, counted by Native Shell 0.9's `workCounts()` (35.1.0): 1,332 commits, 17,632 mount items, 11,264
layouts and 898 texts measured, down and back, the same on every run (three, one under `--trace`; their times were 348–371 ms
down). The test fails past a quarter more of any (`tests/perf.test.tsx`), so a regression shows on a machine whose
times say nothing.
The DataTable is virtual: JS holds one 400-row window, fetched from Rust's `Listing` by range.

A run of 100 000 operations (`tests/fixtures/big.py`, written by `ui-tests.sh perf`), 37.0: its first rows 1.45 s
after the press, a row's inspector 0.54 s, 1,500 scroll frames down and back 0.72 s / 1.01 s; 4,990 commits, 67,861
mount items, 40,880 layouts and 533 texts measured (with a row's inspector beside them), held to a quarter more. Its rows are formatted once each, as they
are first shown, and kept until the view or the language changes.

Startup and idle (38.0, the same test): from asking for the app to its first screen 0.40 s (headless, debug host);
then the run of 100 000 operations open on its Time pane, still for ten seconds: no operations, commits, layouts or
texts measured, held at zero, so nothing ticks, polls or animates while nobody looks.

## Opening the Time pane

Headless `nsh test --trace`, the example run (172 requests), three runs each, Native Shell `v0.6.1`, from the press on
Time to the pane at rest:

| Board | The press's commit | Largest commit after it | All commits | Mount items |
|---|---|---|---|---|
| every chart built at once (26.0) | 432–440 ms | 1.13–1.14 s (1.10–1.12 s JS) | 1.57–1.60 s | 17,877 |
| a `List` in the pane's scroll (27.0) | 87–106 ms | 218–254 ms (182–217 ms JS) | 309–364 ms | 4,509 |

The board is a virtualized `List` (`viewport="parent"`, [D-278](decisions.md)): opening the pane builds the charts
of its first screen, and each further line of charts as it scrolls into view.

## Long jobs

Off the UI's thread, each with its own throttle and retries: [architecture](architecture.md#threads).

## Not measured

- **macOS app** (cold start, window memory, chart frame time): `nsh package --target macos` runs only on macOS.
- **Real endpoints**: list and probe times follow the endpoint's latency; the request inspector shows each request's time.
