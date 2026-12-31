# Architecture

```
app/                      TSX screens (Native Shell), theme, nsh.json        ─┐ presentation
viewer/                   the web viewer for `sonde share` (TSX, web target)  │
crates/sonde-nsh          `sonde/native`: #[module] Sonde, Runs,              │ and the bridges
                          #[class] Listing; Run's PTY (portable-pty)          │ to it
crates/sonde-cli          `sonde`: headless subcommands                       ─┘
crates/proxy (sonde-proxy) the recording endpoint: re-signing, policy,       ─┐
                          faults, TLS, caller hooks                           │
crates/analysis           runs (the file, its index and counts), operations,  │
  (sonde-analysis)        findings, signals, the paged view, programs and     │
                          budgets, trials, replay, comparison, import, the    │
                          HTML report                                         │
crates/sonde-core         config, vendors, credentials, jobs, guard + audit,  │ no UI framework
                          services: browse, mpu, versions, du, exec;          │ (about three
                          demo S3 server                                      │ fifths of the
crates/probes             54 probes, runner, matrix, reports │ code, the app's
crates/s3raw              SigV4, addressing, retries, throttle, XML, ops      │ TSX counted)
crates/reqlog             records, redaction, ring buffer, HAR                │
crates/fmt (sonde-fmt)    a size, a count, a length of time; its English words │
crates/heap (sonde-heap)  one word to glibc's allocator (the one unsafe call)  ─┘
hooks/java                the Java caller hook's sources (its jars are built into sonde-proxy)
fuzz/                     cargo-fuzz targets for what sonde reads from others (not in the workspace)
```

Dependencies point down:

```
sonde-fmt ← sonde-core ← probes
sonde-fmt ← sonde-analysis, sonde-core, sonde-cli
sonde-heap ← sonde-analysis
reqlog ← s3raw ← sonde-core
reqlog ← s3raw ← sonde-proxy ← sonde-analysis
sonde-core, probes, sonde-proxy, sonde-analysis ← sonde-nsh, sonde-cli
```

- A review (`analysis::review`: the case, the facts held to the run, the second question, the claims after a fix) is one code; the CLI and
  the app only choose who is asked and show it. What is secret in text is decided in one place, `reqlog::secrets`.
- `sonde-proxy` needs no sonde configuration, only an endpoint.
- Only `sonde-nsh` depends on Native Shell: another UI framework replaces only `sonde-nsh` and `app/`.

## Threads

| Thread | Does |
|---|---|
| Engine (Native Shell) | The TSX VM and reactive graph. `sonde/native` calls that wait are `async` and run on the runtime (`background`); synchronous ones only read memory (the request log, a listing's rows). |
| Tokio runtime | Requests, jobs, the demo server. |
| Jobs (`sonde-core::jobs`) | Each long operation: its own `Throttle` (concurrency, rate), a cancellation token, a broadcast of events. Cancelling drops the future and its requests; screens cancel theirs on `cleanup`. TSX follows one with `watchJob(id, listener)`. |

Retries (`s3raw`): 500, 502, 503, 504, 429, a 400 `RequestTimeout`, a 403 `RequestTimeTooSkewed` (signed again) and
transport errors, exponential backoff with full jitter, honouring `Retry-After`; each attempt is a record with its
retry number.

## Data paths

| Path | How |
|---|---|
| A listing | `new Listing(endpoint, bucket, prefix, "/")` holds rows in Rust; TSX asks for the visible window (`rows(start, 400)`, on `onVisibleRowsChange`); `loadMore()` fetches the next ListObjectsV2 page (`onLoadMore`). |
| Run | `Runs.run` starts an endpoint, then the command through the user's shell in a pty (`portable-pty`: openpty, ConPTY). A reader thread sends output to the engine (`{started}`, then `{data}`, UTF-8-safe) and appends `{"log": {time, text}}` lines; `Terminal` draws it and sends keys and resizes back (`Runs.input`, `Runs.resize`). Resolves with the exit status and run path. `sonde-analysis::logs` makes timed lines, lined up with operations by time. |
| The web viewer | `viewer/`, built with `--target web`: the app's pure views (`runview.tsx`, `record.tsx`) over a run's JSON computed in Rust; no Rust in the browser. `crates/analysis/build.rs` embeds it from `$SONDE_VIEWER_DIR` or `viewer/.nsh/out/sonde-viewer`; without it `sonde share` says so. Native Shell's page links everything (strict CSP since 0.6: styles in `nsh-page.<digest>.css`, modules importing each other's files, no import map); `share.rs` sets that stylesheet inline and its script points each file at a `blob:` URL, so the one file opens from a disk. |

## A recording, and what is read from it

The proxy (`sonde-proxy`) re-signs each request, answers in the store's place under a fault (`fault.rs`: 503,
500, slow, lost answer, cut body, lost race, per request's attempts), and hands each record to the `.sonde` file
(a header line, a JSON line per request or output chunk; gzipped when finished). Then, in `sonde-analysis`:

| Module | Does |
|---|---|
| `trial.rs` | a clean run, then one per scenario, each judged against the clean run (verdicts in the index, `trials/`); what did not survive is a finding of the clean run (`trial\|<scenario>`) |
| `trial_plan.rs` | what a trial of a recorded run would try, said before it runs (the app's plan) |
| `episode.rs` | requests → operations, and the findings' shape |
| `detect/` | the findings: one detector per family, run in one order (`DETECTORS`) over what is read once (`Ctx`) |
| `vitals.rs` | the program's processes as the system says of them (CPU, memory), the line each Python, Node.js or Java one is at and what it does there, as its hook writes it; kept in the run |
| `whole.rs` | the run's every moment by what the program was doing (its hook's word, its CPU, the requests in flight), each process, the ways through the program to its requests, two runs step by step |
| `why.rs` | what the program was doing: its operations, each kind's growth, its own time, the timeline, the run at a store's latency |
| `moved.rs` | which writes put a content some answer before had said (a copy, the same again), and which answers were left |
| `aftermath.rs` | what became of each failure: answered when sent again, sent again later, given up, passed over |
| `premises.rs` | what must hold for the run to be right and nothing in it makes sure of, and the window each had to hold for |
| `tables.rs` | each table's commits: the files each took in, how long they waited, and what keeps two writers apart |
| `came.rs` | what came to the folders it lists, when each was asked for, and what was missed |
| `taken.rs` | the names listed and the bytes downloaded, against those used |
| `over.rs` | what wrote over what: a content put where another stood, by whom, and whether anything had read it |
| `used.rs` | what became of the bytes, by folder and line |
| `order.rs` | the requests one after another, timed again 8 at once where nothing waits |
| `critical.rs` | the requests that decided how long the run took: from its end back, each the last to end before the one after it began |
| `retried.rs` | what sending requests again cost, by operation and line, and each call from its first attempt to its last |
| `trend.rs` | what one operation took over a program's runs, and since which it is worse |
| `tools.rs` | the change in a Python data tool's own calls, by finding and library |
| `signals.rs` | rate, errors, latency, bytes, in flight, in one pass |
| `depth.rs` | what limits a run, the slowest requests' time split, a busy prefix's headroom, the ledger by caller, a run replayed without some requests (its chains of requests timed again: `Chains`), a prediction against what was measured; each figure's `basis` |
| `program.rs` | a run's figures against a budget (`sonde.toml`) or a baseline: `sonde check`, the app's history |
| `fixloop.rs` | a finding across a program's runs: fixed (gone at any threshold; the run's time and cost saved, against its noise: `spread_ms`), less, more, new, open, by counts (`count_moved`: the one rule for counts between runs, past chance as a count and against the run's other requests); kept per program in the runs folder's `.index.jsonl` |
| `summary.rs` | counts kept in the folder's index, valid while file length, time and cache version match |
| `index.rs` | one `.index.jsonl` per runs folder: counts, verdicts, exit codes; an appended log, compacted |
| `view.rs` | analysed once, sent in pages (`Runs.view`, `Runs.episodes`): what crosses to the UI does not grow |
| `phrase.rs` | each sentence as a key and arguments; its words, English included, are `phrase.<key>` of `app/locales` (read by `sonde-fmt`'s `words`), said per language by the app and viewer |

The index is written under the folder's `.index.lock`. A run's counts (requests, time, errors, program, figures once
checked) are reckoned again when missing, when the run's length or mtime (ns) changed, or when the analysis changed;
a run's entry goes with the run.

Every size, count and duration in text comes from `sonde-fmt`, tested with the app's `format.ts` against
`crates/fmt/cases.json`. A command is shown with its secrets hidden by `program.rs`'s `scrub_command` alone: the app asks it through the
bridge (`Runs.scrubCommand`) and writes the result out with `exactText`; both are held to `tests/scrub-corpus.json`.

What holds a release is CI's decisive jobs, not the whole run: the `needs` of `ci.yml`'s `decisive` job, said there
alone (`scripts/decisive-jobs.py` reads them). The release takes main's run of its commit once that job is green, and
every other job informs (`scripts/release-wait.sh`, [CONTRIBUTING](../../CONTRIBUTING.md#releasing)).

## How the figures are reckoned

The rules behind what [cli.md](../cli.md) says, for who wants them.

**Time attributed** (`depth.rs`). Each moment with requests in flight is split evenly among them: alone, a request
has its own time; one of eight at once, an eighth. A poll saves none: its loop would wait as long. Requests whose
bytes would still be read, in fewer requests (`obs.smallreads`), save their round trips alone: each one's part up to
its first byte, not its body's arrival (all of it when the run does not say when the first byte came). Small files
written as fewer (`obs.small`) save at most their whole waiting: a PUT's first byte comes once its body is sent, so
its upload is not told apart (a small part, for objects under 64 KiB).

**A run replayed** (`Chains`). A request follows, on its chain, one answered before it started: a worker sends its
next when the last is answered and its own work is done; an SDK's retry follows its first attempt (by
`amz-sdk-invocation-id`). A chain is opened only when none is free, up to the most in flight. A chain's first request
follows the last answered before it; one started with none in flight follows all. Each request starts as long after
the one it follows as it did (the program's own work kept) and takes its time less what goes (of a request whose
bytes are still read, its part up to its first byte); the run is shorter by what its last answer comes earlier by.
Which free chain a request follows is read two ways (the one answered last, the one free longest): `low` and `high`.
Apart by more than half, the chains cannot be told. Requests one after another sent 8 at once: at least the waiting
less twice the 8-at-once time (half the concurrency won).

**At a store's latency** (`why.rs`, `FIRST_BYTE_MS`). The same chains, each request's time to its first byte put up to 25 ms
where it was less, its body's time as it was. The first change's saving is that run's time less the time of the one
without its requests. Said only of a
store whose median first byte came within 5 ms. Modelled, and the near end: S3's documentation says 100–200 ms.

A run with requests at once has a second, lesser time: its own work and all its requests' time over the most it had out. An asynchronous
client keeps to it (Zarr: 2.6 s said, 2.6 taken), one of chains to the first.

**The program's own work saved** (`fixes.rs`, `add_work`). A request saved takes with it what its line does in a package between requests
(the client's call, the file encoded for it): that line's such time, by its share of the line's requests. Of small files packed into
one, the run's own reads of them go too. Each request and each reading is counted for the first diagnosis alone.

**The whole time** (`whole.rs`). A request in flight: the store's. Else what the main process does; where it waits for its processes, what
the busiest of them does. Before the hook's first look, starting; after its last, exiting; a gap in what it says, not known.

**More at each** (`growth`). Of six operations of a kind or more, the first left out (it opens or makes the table), a line through what each
took: said when it explains four fifths of what they vary by, and its end is half as much again as its start, and 4 requests more. The
hundredth (or thousandth) is read off the line, to two figures.

**What waits for what** (`obs.serial`). A request reading, writing or listing what one before it wrote waits for that
one only: those that need it go at once after it, the others around them. A listing's next page waits for the page
before; an upload's parts wait for its start, and its end for them; a copy's source is read. Requests of another line
or key shape in the same chain are never said to go at once with them.

**Counts between runs** (`count_moved`). A count moved only when it moved past chance both as a count and against the
run's other requests, each by an exact test of two Poisson counts: given both counts, the later one is binomial, and
a move as large has a chance under one in twenty, one way. So a fix that cut the run's other requests leaves another
finding's unchanged count as it was.

**The noise band** (`spread_ms`): 2.77 × the range of the program's runs alike, over the range a sample of that many
has: their range × 1.19 for five runs, 1.35 for four, 1.64 for three, 2.46 for two. A time that drifts 10 ms a run
over five runs has a band of 48 ms, not 10. With two runs it is never under what `check` allows a waiting over its
baseline by default (a tenth of their time and 50 ms); with three, never under half of that.

**Identity rules** (`IDENTITY_RULES`, 7). 7 makes requests one after another one finding a loop, by its key's shape,
what it asks and the file and function that send it (not the line, which an edit above moves) (6 said `obs.serial|` of all of them). 6 names each bucket of a finding about several (5 said `obs.small|/`, and named a read
written back by the bucket of the key written back the most). Findings kept under older rules are made again by these
when read; two that become one, and a `…|/` that names no bucket, are let go (kept again with the next run). An
`[check.findings]` entry written `"obs.small|/"` names the finding of its kind; one that names a
bucket, the finding about that bucket. A finding keeps the name its program knows it by while it is there (`t00/`,
its sibling gone since).

**Credit** (D-566). Each request gone is credited to one finding: a fixed one first, then the one predicted to save
most. A finding less is credited its share of the run's drop by the requests it removed.

**The workload** (`workloadChanged`). The objects asked for (each key, each prefix listed), less those the earlier
run's fixed findings did away with (small files written as fewer, small reads packed into a shard; not a finding still
there, less). Each finding's count is weighed against the rest of each run less the requests the other findings no
longer send.

**Where a program's findings are kept**. In its runs folder's index; a run written with `-o` in the runs folder's, as
`sonde runs` lists it, so its runs before are found the same way with `-o` or without. The runs beside it count too:
a run written with `-o` under another data directory finds the one before in its folder.

**The app's settings edit** (*Change FILE:LINE…*). Offered when a finding's `where` is a line of a settings file
(TOML, YAML, INI, properties, `.env`, SQL, a shell script) that sets the key to another plain value, and the only
line of the folder's settings files that sets it. A line sets the key when the key is its first word (after
`export `, `SET `, a YAML `- ` or `--`). Never: a key set in two sections or two files; in a string, a comment, a
list or an expression; in an example's copy (`example`, `sample`, `template`, `.dist`, `.bak` in its name); in code;
in the folder of a run recorded elsewhere. It writes that line alone, as shown, on confirm, with Undo while the line
stands (the app keeps the line before and after, nothing of the file).

## The app

- **UI layer** (`app/src/ui/`): the styled layer over `nsh/base` — theme tokens (`app/theme.json`, read by the
  viewer too), icons (`icon.tsx`, Lucide data in `lucide.ts` from `scripts/lucide.py`), controls and shortcut labels
  (`kit.tsx`), toasts, toolbar and sidebar (`shell.tsx`), palette, and the run views shared with the
  viewer (`runview.tsx`, `record.tsx`, `profile.tsx`). Pages compose these and never style base components.
  Standards: `app/DESIGN.md`.
- **Windows**: the main window (sidebar, places, palette; Activity and a bucket's details in sheets, `setOverlay` in
  `store.ts`), and Settings and a run in windows of their own (`Window.open`). Closing the main window quits, on every
  platform, asking first while sonde is at work (`App.tsx`); the others go with it.
- **Bucket overview** (`ui/overview.tsx`): starts the cheap scans when a bucket or prefix opens and keeps results per
  endpoint, bucket and prefix, reused by the sheets it opens.
