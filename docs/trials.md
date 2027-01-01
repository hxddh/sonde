# Trials

`sonde run --trial` runs a program once normally (the **clean run**), then once per fault scenario, with sonde
answering chosen requests in the store's place. From the requests that follow it judges each scenario
**survived**, **told**, **leftovers**, **degraded**, **broke** or **untested**, or leaves it unjudged as **refused**.

```sh
sonde run --trial -- python etl.py 's3://scratch/etl-{trial}/'
sonde run --trial=slowdown:3,cut-body -- python etl.py 's3://scratch/etl-{trial}/'
```

```text
Trial: the command runs 3 more times, each under one scenario.
  survived  slowdown       35 faults, all retried · after 101 ms to 105 ms (in step) · 1.5× the requests
  survived  lost-answer    23 faults, all retried · after 102 ms to 104 ms (in step) · 1.4× the requests · 23 written twice
  survived  cut-body       11 faults, all retried · 11 bodies cut: 11 resumed from the cut · after 101 ms to 104 ms (in step) · 1.2× the requests
  survived  lost-race      1 fault, all retried · after 21 ms · 1.3× the requests
```

## What runs

- **The command must be safe to run again.** `{trial}` anywhere in it and `SONDE_TRIAL` are `clean`, then the
  scenario's name. Without `--trial`, `{trial}` stays as written and `SONDE_TRIAL` is unset.
- **A program that writes is tried only where each run has a place of its own.** After the clean run, before any
  run under a fault:

  | The clean run | The trial |
  |---|---|
  | sent no PUT, POST or DELETE | runs |
  | wrote, and the command has `{trial}` (or names `SONDE_TRIAL`) | runs |
  | wrote, and every write names its run (`clean` as a whole word in bucket or key, each key of a `DeleteObjects`): the program reads `SONDE_TRIAL` | runs, each run held to the keys that name it: a write elsewhere is refused as the policy's (`refused`) |
  | wrote elsewhere | runs there, warned once: every run under a fault writes where the clean run wrote; [its data](#its-data-after-a-crash-and-of-two-at-once) is not tried |

  The demo store (`--demo`) is sonde's own and is not asked.
- A clean run that exits non-zero or is interrupted runs no trial.
- **stdin**: when not a terminal, every run gets the same bytes (in memory up to 8 MiB, then a temporary file); at a
  terminal, trial runs read `/dev/null`.
- **Ctrl-C / SIGTERM**: kills the command's process group, removes the interrupted scenario's partial run, gives
  it and later ones no verdict, exits 130 / 143. Finished verdicts are kept. (The clean run at a terminal stays in
  the terminal's group, to read the keyboard.)
- Every `sonde run` to a path that holds a run first removes that run's verdicts and trial runs. The program's
  verdict history is kept.
- A trial records under `no-delete` (a plain run's default is `allow`) unless `--policy` or `[record] policy` says
  otherwise: sonde's faults could push a program down a path it would not take. Every run may still remove what it
  or the clean run made, and what is under its `{trial}` places (its own uploads too), so a trial can be run again as
  it is. A program that deletes what it did not make needs `--policy allow`
  ([recording](recording.md#what-a-recorded-program-may-do)).

**Matching a trial's requests to the clean run's**: they match when they differ only by the scenario's name in place
of `clean`, as a whole word (no letter or digit beside it), in bucket, key, query values or control body.

| Trial (scenario) | Matches |
|---|---|
| `etl-slowdown/state` | `etl-clean/state`, never `etl-clean/raw` |
| `etl-slowdown/clean/state` | `etl-clean/clean/state` |
| `etl-error/error.json` (`error`) | `etl-clean/error.json` |
| `cleaned/x`, `errors/x` (`error`) | themselves |

A request identical in both runs is matched as written first. A transformed name (hashed, upper-cased) is not seen:
such requests read as ones the clean run never sent.

## Scenarios

`--trial` alone: `sonde.toml`'s scenarios if any, else chosen from what the clean run did. `--trial=NAME,…` runs
those named; duplicates run once.

| Scenario | What sonde does | Chosen when |
|---|---|---|
| `slowdown` | 503 SlowDown on each distinct request's first attempt | always |
| `error` | 500 InternalError on each distinct request's first attempt | always |
| `skew` | 403 RequestTimeTooSkewed on each distinct request's first attempt | every signed request's SDK (user agent) retries it: the AWS SDKs for Java, JavaScript. Never botocore (boto3, AWS CLI): only `--trial=skew` |
| `lost-answer` | each write reaches the store; its first answer becomes 500 | it writes |
| `fail-complete` | CompleteMultipartUpload fails once (500) | it uploads in parts |
| `complete-500` | each CompleteMultipartUpload completes; its first answer is 500 | it uploads in parts |
| `cut-body` | each download's first answer: status and full `Content-Length`, then the body stops at half and the connection drops | it downloaded a body ≥ 64 bytes |
| `slow-first-byte` | the first download held 10 s before forwarding (one in all) | it downloaded |
| `lost-race` | a log's first conditional write (`If-None-Match: *`, `If-Match`) answered 412, never sent to the store | it commits on a condition (a create in a table's log, or `If-Match`), not a create of its own key (`_SUCCESS`, a lock) |
| `stale-list` | `ListObjects`/`ListObjectsV2` leave out keys this run wrote, each key once | it listed a folder after writing in it, on a store that is not AWS (AWS S3 lists every finished write): on AWS only `--trial=stale-list` |
| `late-object` (47.0) | the first listing of each place that holds two objects or more leaves out the first of them; it is there from then on | only `--trial=late-object` |
| `slow` | every request 300 ms slower | only `--trial=slow` |
| `s3-limits` | 503 SlowDown past 11,000 reads or 3,500 writes a second per prefix | only `--trial=s3-limits` |

- **`slowdown:N` / `error:N`** (1–5): fail each request's first N attempts. The verdict row reads `slowdown:3`; the
  run is `<run>.slowdown-3x.sonde` and `{trial}` keeps `slowdown`; two strengths are two runs. No other built-in takes a number (project scenarios set `times`); the app offers the
  same count.
- **One request** = method, kind, bucket, key, part number (not upload id: a restarted upload retries the same
  parts). Key-less requests add `prefix`, `delimiter`, `start-after`, `continuation-token`, `marker`, `key-marker`,
  `upload-id-marker`, `version-id-marker`, `versions`, `uploads` and the body's hash. Attempts are counted per
  request, so concurrency does not change which fail, and three identical calls meet one fault (the first), not three.
- **cut-body**: only a 2xx `GetObject` with `Content-Length` ≥ 64, at half; anything else passes and is not counted.
  `Range` is not part of identity, so the resume is the second attempt and is not cut. The record keeps the store's
  200/206, `injected`, `x-sonde-fault`, `x-sonde-cut-at`, and the bytes sent as its size.
- **lost-race**: the write is answered 412 and not sent on. A write the program is told it lost is in no store, so a
  writer that reads its log again finds no commit of its own there to mistake for another's. Attempts count per
  commit family (one race lost for a log), so the retry passes. A store's own 412 is not a fault.
  - Families: SlateDB `manifest/`, `wal/`, compaction states; Iceberg `metadata/*.metadata.json`; Delta
    `_delta_log/*.json`; Lance `_versions/`; Paimon `snapshot/snapshot-N` and `schema/schema-N`; a Hudi timeline's
    instants (`.hoodie/`, 1.x `.hoodie/timeline/`, requested, inflight or completed). Any other key is its own (a
    Paimon manifest, `LATEST`).
  - In a log numbered in a row, the retry is the lost number: a create past it is answered 412 too, until the store
    has shown the lost number to stand (made, read, or refused by the store itself). So no gap is left. Not SlateDB's
    WAL (its writer steps past a taken number) nor Hudi's instants.
- **late-object**: an upload that took longer, a file sent again. The object left out sorts first, so a program that goes on from
  the last key it saw has passed it. *Broke*: the clean run reads it, and every listing after goes on from past it.
  *Survived*: it was read. *Degraded*: the program stopped with an error rather than go on without it.
  *Unclear*: a later listing showed it and the program left it, which is right if its next run reads
  it. *Untested*: the program lists each place once (what comes after is its next run's), or never reads that object.
- **s3-limits**: a sliding one-second window per prefix (bucket plus up to three folder levels), as the "near S3's
  rate for one prefix" finding.

## Its data, after a crash and of two at once

Three trials are of what the program **leaves**, not of how it retries. `--trial` alone runs them of any program that
writes; `--trial=denied`, `denied:N`, `crash`, `crash:N`, `two-copies` name them.

```text
Its data, each time from the same start: killed after each of its 2 writes, one a time, and run again; two copies at once, twice. 10 more runs.
  broke     crash          killed after each of its 2 writes and run again: not as its clean run after 1
  survived  two-copies     two copies at once: begun together, then one half-way through the other: the clean run's data (2 objects)
```

| Trial | What sonde does |
|---|---|
| `crash` | Lets the store make one write, kills the program before it hears so, and runs the same command again in the same place. Then again from the start, at another write: 2 to 8 of them in about a minute, or `N` (`crash:20`, at most 100): the first, the last, those the clean run shows a gap at (a write between a delete and its replacement, a marker ahead of its data: 46.2), those written once of their kind, over again or on a condition (a marker, a state, a commit), the rest spread |
| `denied` (48.0) | Refuses one request for good: 403 AccessDenied, each time it is sent (a batch of deletes: 200, with every key under `Errors`, as S3 answers it). One kind of request a try, a kind being an operation and a place (`PutObject out/{n}.json`), the middle one of its kind: 2 to 8 of them in about a minute, or `N` (`denied:20`): first the reads of what the program also writes, then its writes and batches of deletes, then its other reads and its listings |
| `two-copies` | Runs the command twice at once in one place, each write held 0.2 s in one and 0.13 s in the other, so that they overlap: begun together, then one begun half-way through the other |

- **Held against its own clean runs.** Two more clean runs (a third when their contents differ) say what is the same
  each time; only that is compared: which objects stand, and their ETag, or a small text's words without the run's
  names, ids and times. Of what varies in order alone (a text's lines, a JSON list's items), the same in any order; of what varies otherwise, that it is
  there and about as large (not under half of the smallest, nor over one and a half times the largest), which is counted, and
  said so (46.2). When a clean run fails the second time, or writes where
  its place is not named, nothing is tried, and why is said.
- **Each run starts from the same place**: the demo store is put back as it was; on your store each has a place of its
  own under `{trial}` (`crash-3-xkqd`), and what those runs left there is deleted afterwards (objects and uploads
  whose key or bucket holds that name). A run whose data was wrong keeps it, to look at. So your store needs
  `{trial}` (or `SONDE_TRIAL` in every key).
- **`denied` holds a program to what it says of itself**: one that stops with an error has said so, and its data is not
  held against it (*it stopped with an error in N*). One that exits 0 without its clean run's data, but printed of the
  failure (a line the clean run did not print, its numbers aside), **told** (50.0): someone who reads it knows; one who goes by
  the exit code does not. One that said nothing *broke*. A marker or a manifest written after the failure, for what is not
  there, is neither forgiven by a later error nor by a line: what reads it goes by it.
- **Broke**: an object is missing, or holds something else. **Leftovers** (48.0): objects more than a clean run leaves, of a kind
  the program never reads whole itself: a file under a random name that no manifest names. Not held against it, and said with
  how many: what else reads that folder is not sonde's to see. **Degraded**: there is more, of a kind the program does read, or the
  data is whole and the program run again fails, or has not ended after ten times its time (a minute at least: a lock
  its killed run held). **Unclear** (44.0): all it left more is a table's commits (right for a job that overwrites; for one
  that appends, its rows twice); or the objects are the clean run's, and the contents of some differ from run to run: a
  row lost or doubled in them would not be seen. Not where the run after each kill sent a clean run's requests, got its
  answers, and read nothing the killed one had left: it did all of it anew, and its data is a clean run's (46.2). **Survived**: the data is a clean run's; of two copies, one may give way.
- **A table's files** (Delta, Iceberg, Lance) that no commit names are nobody's rows and are not counted: the format's
  own cleaning takes them. A commit more alone is *unclear*.
- What is right for your program goes in [`[data]`](configuration.md#sondetoml): keys not to compare, to allow more
  of, to hold to exactly, or a trial never to run.

## How results are read

**Retries**

- The clean run says how many times each request is sent. A failed **write** is retried only if the trial got at
  least as many answers for it; a failed **read** is made good by any later answer.
- An answer is the store's own and not retryable. **Retryable** (one rule for trials, runs and signals): no
  answer; 408, 429, 500, 502, 503, 504; `SlowDown`, `RequestTimeout`, `RequestTimeTooSkewed`, `ExpiredToken` at any status. 404,
  412, 501 and 403 `AccessDenied` are answers.
- A request the clean run never got an answer for is owed no retry.

| Case | Read as |
|---|---|
| A key written twice on purpose | two answers expected |
| A polled key | a failed read answered later is *retried* if sooner than half the clean run's shortest gap between reads of it (or the SDK's numbered next attempt), else *read again later*; never answered after: given up (degraded) |
| A read made several times, its call given up by the SDK (numbered attempts, the next request another call) | given up when the program got fewer answers than its clean run (40.0: three LISTs, one raised, said survived) |
| `times = 2` | two failures then an answer: two retries; one retry then nothing: one retried, one dropped |
| An upload restarted under a new id | the same requests, retried |
| A request the clean run never sent | expected once |
| A failed write followed by an error (the store's, the policy's refusal) | not made good: only a write the store made after it is (or any answer, when the failed write's own answer was lost and the store had made it). A write that succeeded before the failure does not stand for it |
| A failure nothing followed | not retried |
| Many 503s on end | a tool may slow down for all its later requests (rclone waits up to 2 s before each): a long trial of it is its own pace, not a stall |
| A body cut short | *resumed* if later downloads cover the cut to the end; *read again whole* if one carries all of it (a key read twice in the clean run must be read twice). Rest never read, clean exit: half taken as whole (broke). Later reads starting past the cut: a hole (broke) |
| A lost race | run again if the trial makes as many commits in that log as the clean run (a 2xx conditional write in the family after the 412); more commits there than the clean run makes: the lost one was committed twice (*broke*) |
| A lost race on a create of the program's own key | owed nothing; taken as made (the key is in no store) or created again (a retry): *survived* by the exit; written over without the condition: *broke* |
| A lost answer not resent, then the key read more than in the clean run | neither retried nor dropped |
| CompleteMultipartUpload answered 500 though done | retried and 404 NoSuchUpload, then taken as done (or object read) with the clean exit: *survived*; reported as failure: *broke*. Not retried but object read: *survived*. Not retried, not read, exit 0: *broke*. Restarted from `CreateMultipartUpload`: *degraded* |
| A stall (`slow-first-byte`, project delay ≥ 5 s) | cut short if the program closed the connection (`x-sonde-given-up`) or resent; waited out: *degraded*. Under 5 s (`slow`) only slows |
| A key left out of a listing | per key against the clean run: read as often *survived*; less *broke*; written again *degraded*; untouched in both and no relisting *untested* |

**The verdict line**

| Term | Meaning |
|---|---|
| **faults, retried** | requests sonde failed; how many were sent again |
| **read again later** | failed polled reads answered later |
| **after … to …** | shortest and longest wait from failure to retry, single sender only. *Jittered* / *in step* compared among waits before the same attempt number (1 s, 2 s, 4 s is in step); needs four waits; under 50 ms: *too short to tell jitter* |
| **(standard retry mode)** | the mode the SDK's user agent says (`cfg/retry-mode#…`); JSON `retryMode` |
| **N retries sent sooner than the 500 ms the store asked for** | each 503 SlowDown and 429 sonde answers carries `x-amz-retry-after: 500` (a store's own `Retry-After`, in seconds, is read too); retries of one call within one sender that waited less, of an SDK version that waits as asked: botocore 1.44.0, AWS CLI 2.40.0, Go v2 1.48.0, Java v2 2.58.0 and JS v3 3.1166.0 (not in legacy mode), and the Python SDK v4 ([Go](https://github.com/aws/aws-sdk-go-v2/issues/3416), [JS](https://github.com/aws/aws-sdk-js-v3/issues/8037), [Java](https://github.com/aws/aws-sdk-java-v2/discussions/6984), [CLI](https://github.com/aws/aws-cli/discussions/10329), [boto3](https://github.com/boto/boto3/discussions/4789)); of `Retry-After`, JS v3 alone. Rust's agent does not say its behaviour version: not said. Said, not held against the program; JSON `retryAfterMs`, `retryAfterEarly` |
| **none a retry is owed for** | non-retryable fault, or no clean-run answer; the verdict is the exit's and state's |
| **N delayed · took … (the clean run …)** | `slow`: wall time against the clean run's |
| **× the requests** | against the clean run |
| **written twice** | writes whose answer was lost, made again (not deletes, `If-None-Match: *` creates, or store-refused retries: 404 NoSuchUpload, 412) |
| **answered 500 and not retried; the store has them** | lost-answer writes never asked about again |
| **left unfinished** | multipart uploads neither completed nor aborted, beyond the clean run's |
| **N bodies cut: … resumed from the cut, … read again whole** | how each cut download was made good |
| **fenced** | a SlateDB writer answered 412 that exited non-zero and wrote nothing after; exit not held against it |
| **N more objects left than the clean run leaves** | after a lost race (degraded) |
| **N objects the clean run leaves were never written (KEY)** | an output of the clean run that this run wrote none of, where its exit is the clean run's and nothing else said why (broke); KEY is one of them, read as below |
| **sent again with the same If-Match** | resent with the losing ETag, nothing read between (degraded) |
| **N creates answered 412 and taken as made** | races on the program's own key, not written over nor created again |
| **N lost answers not sent again but read back** | see the cases |
| **N held before their first byte: N cut short and sent again** | stalls, and those given up and resent |
| **waited out N stalls of 10.0 s** | (degraded) |
| **N keys this run wrote left out of a listing: N listed again** | hidden keys, and those a later listing showed |
| **never read as the clean run read them** | (broke) |
| **written again: the program took them for missing** | (degraded) |
| **made again from its first part** | a completed upload started again (degraded) |
| **read back and not written again** | only in a trial recorded by 32.0 or older, which sent the lost write on: read the key, made every other clean-run commit, same exit: survived |

**Verdicts**

| Verdict | When |
|---|---|
| **survived** | every owed retry sent; every cut body read to its end; every lost race run again (or fenced, taken as made); every stall cut short; every hidden key still read; nothing left beyond the clean run; same exit |
| **degraded** | finished, but gave up a read, left an upload unfinished, waited out a stall, re-uploaded a completed upload, rewrote a hidden key, or after a lost race left extra objects or resent the same `If-Match` |
| **told** (50.0) | `denied` alone: data is missing or other than the clean run's and it exits 0, but it printed of the failure, and marked nothing done after it. Not held against it |
| **leftovers** (48.0) | [its data](#its-data-after-a-crash-and-of-two-at-once) is whole, with objects more that the program itself never reads |
| **broke** | another exit; a failed write never resent with exit 0; half a body taken as whole; a lost race never run again with the clean exit; a lost commit made twice; the contested key overwritten unconditionally; a hidden key never read |
| **untested** | no request met the fault, or hidden keys mattered to nothing. Only untested: exit 0, *Nothing was tried* |
| **unclear** | [its data](#its-data-after-a-crash-and-of-two-at-once) could not be held against the clean run's: said with what to look at. Among them (55.0) what a program names anew each run, by chance or by its content, where only such names differ |
| **refused** | the recording policy refused more of the trial's requests than of the clean run's, and the verdict would be degraded, broke, unclear or untested: *refused by the recording policy*, advice to give each run its place (or, when the refused key has it already, `--policy allow`). Not judged; never broke |

The last line says *The program did not break* only when every scenario was judged; otherwise it says how many
were judged and which were not (refused, met no request, cannot be told).

When the exit differs after the store refused a retried write, the reason says so (*the retried
CompleteMultipartUpload was answered 404 NoSuchUpload: the upload had completed*). "Survived" claims only what the
requests show; only [the trials of its data](#its-data-after-a-crash-and-of-two-at-once) look at what is stored.

**What a run leaves** is read from its requests too. Each key is followed to the last change the store made: a write
sent twice leaves what it leaves sent once; a rename moves it; a delete of one version, or one sonde refused on a lost
race, takes nothing away. Keys are then read without the runs' names (however spelled: `lost-answer`, `lost_answer`,
`LostAnswer`) and without what changes from run to run (a UUID, a date, a number), and counted. So two runs of a table
writer leave the same objects though no key of one is a key of the other. It says which objects stand, never what is
in them (a size and an ETag differ between runs that did the same). Only a kind of object wholly missing is held
against a run: one part more or fewer of many is what a writer that flushes by the clock does.

**What did not survive is a finding** of the clean run: kind `trial`, identity `trial|<scenario as asked>`; broke is
a warning, degraded a note. It is listed under the verdicts, and in `show` and `check` with the run's other findings.
It says:

- why (the reasons above);
- the request it turned on, the first that applies: a write never resent, a cut body taken, a race not run again, a
  listing gone on without or rewritten, a read given up, a stall waited out, else the last failed request;
- its code line (named by default);
- the fix for the SDK that sent it (boto3, AWS SDKs for Java, Go v2, JavaScript v3): its retry setting, standard mode
  named; when the first failures were sent again and nearly none after them, the SDK's retry quota ran out (500
  tokens a client) and the fix is fewer calls failing at once or adaptive mode, not more attempts; when each was given
  up after the same number of attempts (each call's own, as the SDK numbers them), twice as many, at least 5, in
  standard mode (JSON `retriesStopped`: `off`, `quota`, `attempts`); for skew,
  re-sign using the answer's `Date`; for a stall, a per-attempt timeout; for a cut body, read it to its end; for a
  stale listing, keep the written keys or list again; else the rule itself.

No saving: what a fault costs is not a run's figure. The verdict's own line is its figures.

```text
  broke     slowdown       2 faults, 0 retried

The program broke under 1 of 1.
! broke under slowdown: gave up on 1 failed write, and the program exited 0 (at PutObject scratch/etl-slowdown/state)
    at etl.py:12 save (1 request)
    fix for boto3:
      # boto3 1.43 did not send it again: turn its retries on, in standard mode (…)
      from botocore.config import Config
      s3 = boto3.client("s3", config=Config(retries={"mode": "standard"}))
```

## Trying again

Change the program and run the same command: every scenario runs again. Each finding of the trial is read against
the program's trial before, as the [fix loop](cli.md#the-fix-loop) reads a run's: `✓ fixed  survives
slowdown now`, `· open`, `! new` (in `show`, among `since.findings`); `run` says it in each verdict (`survived  slowdown
… broke on …, survived since`).

| | |
|---|---|
| History | Each verdict is added to its program's in its runs folder's index: per scenario as asked (`slowdown:3`), when, standing, run; the newest 50. Kept when a run is recorded again or deleted. |
| The line | Once a scenario has two verdicts: `broke on 12 Nov, survived since`, or `survived since 10 Nov` when it never changed. In `run`, `check`, `show` (*Under faults*), Markdown and GitHub output. JSON: `history` on each trial. |
| App | A trial's verdicts fill the run's History as they come and stay there (*Run trials again*); what did not survive is among the run's findings. |

## Where the results go

| | |
|---|---|
| Trial runs | `trials/<run>.<scenario>.sonde` beside the run. Records carry `injected`; the run says first how many requests met a fault (sonde's 503s are not the store's); replay skips injected requests. Not runs of the program: excluded from "newest", trend, baseline. |
| Verdicts | in the runs folder's index ([run format](dev/run-format.md#versions)); runs named by file name, never path. |
| `sonde check` | each trial by its standing, as `run` says it, and its finding; **fails when the program broke**, budget or not. JSON: `trials` (the verdicts), `passed`. |
| `sonde show` | *Under faults*: the run's verdicts with their history; their findings with the run's. JSON: `trials` (the verdicts), `findings` (kind `trial`). |
| `sonde runs` | each run's worst verdict |
| Deleting a run | removes its verdicts and its own `trials/` files; a verdict's file name is never followed as a path |
| Exit | the command's status if the clean run failed; 130 / 143 interrupted; 1 if a trial broke; else 0 |

**In the app**: *Try under faults…* in a run's `⋯`.

- The dialog lists the scenarios, each with a box to leave it out. What the program may do is the dialog's policy.
  Cancel keeps nothing.
- Where every run would write to one place, it says so and starts only once *Run it there all the same* is ticked
  (the CLI warns and runs; the demo store is not asked).
- `crash` and `two-copies` are in the list for a program that wrote something, and run as `run --trial` runs them. On
  the demo store they have one of their own: what is in yours stays. Quit the app part way and what they had written
  on your store is left there.
- Of a run sonde did not record here, it shows the command whole, with its folder, to read before it starts
  ([runs from elsewhere](security.md#runs-from-elsewhere)).
- Verdicts stay on the run's History, first on it, a row per scenario. A row opens its trial run (it cannot be run again, renamed
  or made a baseline); what to change is the trial finding's fix, in the inspector.
- Injected requests are marked "Injected by sonde"; the runs list marks runs whose trial broke.

## What it rests on

Two trials put a [premise](cli.md#premises) to the test (49.0). They run only when named (`--trial=other-writer,new-file`):
each does what the program may have been promised never happens. On the demo or a store of this machine alone.

| Trial | What sonde does |
|---|---|
| `other-writer` | Between a read and the write that goes by it, stores the object again as another program would: its bytes the same, its ETag and time new. Once for each key, and for an object read in pieces, between two of them |
| `new-file` | Between two listings of a folder, puts a file there: a copy of one the program read, under a name of the same shape that sorts among those already read |

- **other-writer**. *Broke*: the write went over the other's, or the pieces joined are of two versions. *Survived*: every such
  write was held to what was read (412), or the object was read again first. *Degraded*: refused so, it stopped with an error.
  *Untested*: nothing is read and then written.
- **new-file**. *Broke*: the program listed the folder again, read others, and never asked for it. *Survived*: it read it.
  *Untested*: it lists each folder once.
- *Broke* is no mistake where the premise holds: one writer by design, files that never come late. It says what the run is
  worth when it does not.

## A project's own scenarios

```toml
# sonde.toml
[[scenario]]
name = "flaky-wal"
fault = "503 SlowDown"     # or "500", "404 NoSuchKey", "lost-answer", "cut-body", "lost-race", "stale-list", "late-object", "other-writer", "new-file", "delay 200ms"
on = ["PutObject"]         # kinds of request; "Put*" matches a prefix; all when omitted
prefix = "db/wal/"         # keys under it; all when omitted
times = 2                  # attempts per request that fail (default 1; 0 = every attempt)
```

- With scenarios here, `--trial` runs those; `--trial=flaky-wal` runs one.
- A status fault: 400–599 with at most one code, letters and digits (`SlowDown`). `delay`: `200ms` or `2s`, up to 3600 s.
- Checked before anything runs. Configuration errors (64):
  - an `on` name no request can have (`PutObjekt`);
  - `[[scenarios]]` or any unknown key;
  - a built-in name, `clean` or a part of it (`lean`, `a`), or a duplicate name;
  - an extra word (`503 Slow Down`);
  - a `[program]` with an empty `name` or `runs`, or one without the other.

## Limits

- Only traffic through the proxy is tried.
- **crash, two-copies**: a program's own state outside the store (a file, a database, a catalog) is not put back
  between runs. A crash is after a write, never between two, nor in the middle of one. Two interleavings are two of many. On a versioned
  bucket what the runs left is deleted as any object is: its versions stay. Contents over 256 KiB
  that differ from run to run are not compared. A container is not killed: its crash is not tried.
- `SONDE_TRIAL` names no place sonde can read before a run. Only a `{trial}` place is the run's own to delete from
  under `no-delete`. A program that reads `SONDE_TRIAL` is known by its keys alone (every one must name its run).
- **cut-body**: sonde sees which bytes are asked for again, not what the program did with the half (a checksum
  failure with the clean exit reads as "took the half as whole"). Chunked bodies are not cut. One cut per object.
- **lost-race**: no other writer exists, and sonde writes nothing: after the 412 the store holds no commit that won.
  A writer that reads the log again finds it as it was and commits there. One that expects to find the winner (reads
  the lost number and fails on its 404, or steps to the next number unread) cannot go on. It reads as *broke*, though
  it may be right against a real writer. A key of its own taken as made (`_SUCCESS`) is in no store
  after the run. Commit contents are not read, only commits and extra objects counted. Unknown commit protocols
  are read key by key.
- Waits are reported only for a single sender per request.
- **skew**: the clock is not moved; a client resending without re-signing passes here but would fail on a skewed
  store. Java and JavaScript SDKs re-sign; botocore (boto3, AWS CLI) does not retry it, so it is not offered to it.
- **slow-first-byte**: one download, the first; waiting 10 s reads the same as waiting forever. No mid-body stall.
- **stale-list**: what a listing was used for (a count, a manifest) is not seen; deletes of what a listing hid are not
  counted. S3 is strongly consistent (since December 2020); other stores and caches may not be.
