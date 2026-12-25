# How often sonde is right

A finding that is not so costs an afternoon, and a mistake not said costs more. So sonde is held to programs whose
mistakes are known: small ones in Python, JavaScript, Go and Java ([tools/accuracy](../tools/accuracy),
`tools/sdk-smoke/*/accuracy`), most beside a right one that looks like it (a counter written back blind, and on its
ETag), and [jobs of open-source projects](#on-programs-that-are-not-ours). What is true of each is written in
[cases.toml](../tools/accuracy/cases.toml) and [projects.toml](../tools/accuracy/projects.toml) from what the program
does, and the real command line is asked. Of eight more, [the whole way](#from-the-problem-to-its-end) is held. CI runs them on every change (Java's each night); a new wrong answer fails it.

```sh
scripts/accuracy.py --sonde target/release/sonde            # the figures below; --only NAME -v for one, in full
```

<!-- figures -->
sonde 46.1.0, 163 programs.

| | |
|---|---|
| Mistakes found | 46 of 46 (100%) |
| Findings said that are so | 46 of 46 (100%) |
| Right programs left alone | 59 of 59 (100%) |
| Trials' verdicts right | 114 of 114 (100%) |
| … and of all, `unclear`: it says it cannot tell | 9 of 114 (8%) |
| Mended by what sonde says, start to end | 8 of 8 (100%) |

| Finding | Found | Missed | Said, and not so |
|---|---|---|---|
| `obs.connections` | 1 | 0 | 0 |
| `obs.copied` | 2 | 0 | 0 |
| `obs.crawl` | 1 | 0 | 0 |
| `obs.deletes` | 4 | 0 | 0 |
| `obs.headget` | 4 | 0 | 0 |
| `obs.hot` | 7 | 0 | 0 |
| `obs.listed` | 1 | 0 | 0 |
| `obs.markers` | 3 | 0 | 0 |
| `obs.nearranges` | 1 | 0 | 0 |
| `obs.orphans` | 1 | 0 | 0 |
| `obs.pages` | 1 | 0 | 0 |
| `obs.polled` | 1 | 0 | 0 |
| `obs.rangeagain` | 1 | 0 | 0 |
| `obs.rewritten` | 1 | 0 | 0 |
| `obs.rmw` | 5 | 0 | 0 |
| `obs.serial` | 2 | 0 | 0 |
| `obs.small` | 6 | 0 | 0 |
| `obs.smallreads` | 1 | 0 | 0 |
| `obs.unfinished` | 1 | 0 | 0 |
| `obs.unread` | 1 | 0 | 0 |
| `obs.wholeread` | 1 | 0 | 0 |

| Trial | Right | Harm missed | Alarm, and all was well | Degraded and broke mixed up |
|---|---|---|---|---|
| `crash` | 44 | 0 | 0 | 0 |
| `cut-body` | 2 | 0 | 0 | 0 |
| `error` | 9 | 0 | 0 | 0 |
| `lost-answer` | 4 | 0 | 0 | 0 |
| `lost-race` | 2 | 0 | 0 | 0 |
| `slowdown` | 11 | 0 | 0 | 0 |
| `two-copies` | 42 | 0 | 0 | 0 |

| Program in | Programs with findings to hold | Found | Missed | Said, and not so |
|---|---|---|---|---|
| Python | 57 | 28 | 0 | 0 |
| JavaScript | 10 | 5 | 0 | 0 |
| Go | 10 | 5 | 0 | 0 |
| Java | 10 | 5 | 0 | 0 |
| Open-source projects | 17 | 3 | 0 | 0 |

| Data tool's job | Root cause | Its line | The change | Requests | Then gone |
|---|---|---|---|---|---|
| `polars-files` | `obs.small`: yes | yes | yes | 120 → 3 | yes |
| `pandas-files` | `obs.small`: yes | yes | yes | 320 → 8 | yes |
| `delta-commits` | `obs.commits`: yes | yes | yes | 1,751 → 40 | yes |
| `iceberg-commits` | `obs.commits`: yes | yes | yes | 717 → 52 | yes |
| `lance-versions` | `obs.commits`: yes | yes | yes | 179 → 25 | yes |
| `s3fs-exists` | `obs.headget`: yes | yes | yes | 160 → 80 | yes |
| `arrow-listed` | `obs.listed`: yes | yes | yes | 140 → 64 | yes |
| `zarr-chunks` | `obs.small`: yes | yes | yes | 506 → 9 | yes |

| Data tool's job | Took | Mended | Saved | Said to save | Between | At 25 ms, said | Took there |
|---|---|---|---|---|---|---|---|
| `polars-files` | 0.62 s | 0.47 s | 0.16 s | 0.15 s | 0.10 s to 0.29 s | 3.60 s | 4.06 s |
| `pandas-files` | 0.89 s | 0.42 s | 0.47 s | 0.47 s | 0.31 s to 0.90 s | 8.80 s | 9.72 s |
| `delta-commits` | 1.33 s | 0.46 s | 0.86 s | 0.87 s | 0.44 s to 1.48 s | 2.61 s to 13.58 s | 13.08 s |
| `iceberg-commits` | 2.06 s | 1.05 s | 1.01 s | 0.90 s | 0.59 s to 1.62 s | 4.07 s to 15.55 s | 13.46 s |
| `lance-versions` | 0.66 s | 0.41 s | 0.25 s | 0.25 s | 0.17 s to 0.45 s | 5.10 s | 5.61 s |
| `s3fs-exists` | 1.02 s | 0.84 s | 0.18 s | 0.20 s | 0.13 s to 0.37 s | 4.97 s | 5.46 s |
| `arrow-listed` | 0.59 s | 0.50 s | 0.08 s | 0.07 s | 0.05 s to 0.10 s | 4.04 s | 4.36 s |
| `zarr-chunks` | 1.50 s | 0.74 s | 0.76 s | 0.71 s | 0.45 s to 1.22 s | 2.66 s to 11.79 s | 2.73 s |

| Asked of a program that knows | |
|---|---|
| Which function led to the requests of one it shares | right |
| What it did with no request in flight, and at which line | right |
| What each process sent | right |
| Where it is while nothing happens | right |
| Which step of two runs got faster, and by how much | right |
| Node.js: which function led to the requests of one it shares | right |
| Node.js: what it computed and waited for with no request in flight, and at which line | right |
| Java: which function led to the requests of one it shares | right |
| Java: what it did with no request in flight, and at which line | right |
<!-- /figures -->

## From the problem to its end

Eight programs of data tools, each with one mistake people make ([mended.py](../tools/accuracy/mended.py)): a Delta or
Iceberg table committed to row by row, a Lance dataset opened at each step, many small files read one by one by Arrow, pandas, Polars and
s3fs, a Zarr array read by the row. Of each, four things have to be so ([mended.toml](../tools/accuracy/mended.toml)):
sonde's first diagnosis names the cause; at the program's own line; with a change in that tool's calls; and the same
program with that change made sends a fraction of the requests, and sonde reads the finding gone.

Two more of the time (45.0). What sonde said the changes would save is held to what they did, the mended program run beside
the other three times each: within twice, or a tenth of the run; and in the range said beside it (46.0), to a twentieth of the run. And what it said the run takes on a store 25 ms away, to the
program run on one (`--latency 25`): within a quarter. A release waits for both.

## Of a program that knows

Programs that print where their own time went, by their own clock ([known.py](../tools/accuracy/known.py),
[known.mjs](../tools/sdk-smoke/node/known.mjs), [Known.java](../tools/sdk-smoke/java/src/main/java/smoke/Known.java)): which function led to a helper's requests, what it did with none in flight, what each
process sent, where it is stuck, which step of two runs moved. sonde's answer is held to theirs, a time within 15%. A wrong one is no
release.

## On programs that are not ours

17 small jobs of open-source projects ([projects.py](../tools/accuracy/projects.py), versions in its
[requirements](../tools/accuracy/requirements.txt)), each written as the project's documentation writes it, under `crash`
and `two-copies`. They are among the figures above, on every change.

| Job | `crash` | `two-copies` | What it is |
|---|---|---|---|
| Delta, 3 appends | unclear | unclear | commits more and nothing else: the rows are there twice, which the table's data would say |
| dlt, `append`; DuckDB, partitions with `APPEND` | degraded | degraded | so: run again, the rows are there twice |
| Delta, Lance, `overwrite` | unclear | unclear | a commit more and nothing else: right for an overwrite |
| dlt, `replace` | degraded | degraded | the data is whole, with a row in its log of loads more: right, and [`may-repeat`](configuration.md#sondetoml) says so |
| Iceberg, `append`, its catalog a database | survived | unclear | a killed run never reached the catalog; two copies both commit: the rows are there twice |
| Iceberg, `overwrite` | survived | survived | |
| Arrow, a dataset written with its defaults | broke | survived | so: it refuses a folder with files in it, so after a kill part way every later run fails, partitions missing |
| Arrow, `overwrite_or_ignore`, `delete_matching`; DuckDB, partitions with `OVERWRITE_OR_IGNORE`; one Parquet file by DuckDB, Polars and pandas; a Zarr array; lines by smart_open | survived | survived | each output has one name: written over |

Nothing here is a defect of those projects: a job that appends, started again, appends again.

## A program that did not change

`run --verdict` of one program again and again, its code and its data the same (40 requests, about 0.2 s, on the demo
store; Linux, 4 vCPU), and how often it was called better or worse:

| | One run judged (`--once`, as 42.0) | Confirmed (43.0) |
|---|---|---|
| Two at once, the machine else idle | 5 of 398 (1.3%) | 0 of 398 |
| Six at once on its 4 CPUs | 7 of 267 (2.6%) | 0 of 267 |

Not of a machine that is faster or slower from then on: with a build beside it that started and ended, 2 of 177 were
called worse or better, confirmed (run again at once, the program takes as long again). A finding, by contrast, is counted and not timed. For a time to go by, use a machine
that does nothing else.

## Programs it had never seen

The figures above are of programs its rules were made with. So before a release, programs written by someone who does not
know the rules are run once, and what sonde said that first time stays here, whatever is mended after.

| Before | Programs | With a mistake: found | Right: left alone |
|---|---|---|---|
| 46.0 (one a program, plain runs) | 12 | 7 of 11 | 1 of 1 |
| 46.1 (`crash` and `two-copies` too; [the programs](../tools/accuracy/blind)) | 20 | 5 of 15 | 3 of 5 |

46.1's twenty were asked to be hard: at least half, mistakes "a tool could easily miss". In full, against
[what is true of each](../tools/accuracy/blind/truth.json):

| | |
|---|---|
| Found | an upload never aborted (p03); 233 small reads one after another (p07); a shared file written back blind (p09); outputs named by chance (p10, `crash`); multipart for small files (p14) |
| Missed, its cost shown | s3fs's read-ahead: "read 93.6 MiB again", no finding (p17) |
| Missed | a cursor that late keys sort before (p01); an MD5 held to a multipart ETag (p04); originals deleted before their replacements (p05); a prefix with no closing slash (p08); a HEAD for what the listing said (p12); `_SUCCESS` before the parts (p13); ranges of an object being replaced (p16); a growing log sent whole each time (p19); only the first page of a listing (p20) |
| Right, and spoken of | a manifest read for the ETag it is then written on, called read again and again (p15); a table's pointer, "safe only while nothing else writes it" (p18) |

Mended since: p15's false word; s3fs's program was given asyncio code, which it has no use for; trials on the demo store
refused a program the deletes of its own files, so p05, p08 and p18 could not be tried. Small files a program makes as its
own input are said to be small, and are: not counted either way.

## What the figures say, and do not

- **They are of these programs**, most written by sonde's authors, who know its rules: 100% means that no wrong answer is
  known, not that yours will get none. A wrong answer you meet is a case to add: [open an
  issue](https://github.com/hxddh/sonde/issues) with the program, or its run under `share --redact`.
- A program sonde answers wrongly stays in, marked `known` with why, and counts against it.
- `obs.serial` is held to the programs about it alone: most loops here are one after another, and whether that costs
  enough to be said depends on the machine.
- `obs.pool` (requests queued for the client's pool) is neither right nor wrong of the 13 programs that do queue, for the
  same reason, and wrong of every other.
- Findings the built-in store cannot bring about (throttling, checksums a store refuses, a pool too small) and
  Hadoop's are held by the tests of `crates/analysis` alone.
- **Two copies at once** are two interleavings of many. A survived one says that these two left the data right.
