# How often sonde is right

A finding that is not so costs an afternoon, and a mistake not said costs more. So sonde is held to programs whose
mistakes are known: small ones in Python, JavaScript, Go and Java ([tools/accuracy](../tools/accuracy),
`tools/sdk-smoke/*/accuracy`), most beside a right one that looks like it (a counter written back blind, and on its
ETag). What is true of each is written in [cases.toml](../tools/accuracy/cases.toml) from what the program does, and the
real command line is asked. CI runs them on every change (Java's each night); a new wrong answer fails it.

```sh
scripts/accuracy.py --sonde target/release/sonde            # the figures below; --only NAME -v for one, in full
```

<!-- figures -->
sonde 42.0.0, 120 programs.

| | |
|---|---|
| Mistakes found | 38 of 38 (100%) |
| Findings said that are so | 38 of 39 (97%) |
| Right programs left alone | 40 of 41 (98%) |
| Trials' verdicts right | 80 of 80 (100%) |

| Finding | Found | Missed | Said, and not so |
|---|---|---|---|
| `obs.connections` | 1 | 0 | 0 |
| `obs.crawl` | 1 | 0 | 0 |
| `obs.deletes` | 4 | 0 | 0 |
| `obs.headget` | 4 | 0 | 0 |
| `obs.hot` | 7 | 0 | 0 |
| `obs.listed` | 1 | 0 | 0 |
| `obs.nearranges` | 1 | 0 | 0 |
| `obs.orphans` | 1 | 0 | 0 |
| `obs.polled` | 1 | 0 | 0 |
| `obs.rangeagain` | 1 | 0 | 0 |
| `obs.rmw` | 5 | 0 | 0 |
| `obs.serial` | 2 | 0 | 1 |
| `obs.small` | 6 | 0 | 0 |
| `obs.smallreads` | 1 | 0 | 0 |
| `obs.unfinished` | 1 | 0 | 0 |
| `obs.wholeread` | 1 | 0 | 0 |

| Trial | Right | Harm missed | Alarm, and all was well | Degraded and broke mixed up |
|---|---|---|---|---|
| `crash` | 27 | 0 | 0 | 0 |
| `cut-body` | 2 | 0 | 0 | 0 |
| `error` | 9 | 0 | 0 | 0 |
| `lost-answer` | 4 | 0 | 0 | 0 |
| `lost-race` | 2 | 0 | 0 | 0 |
| `slowdown` | 11 | 0 | 0 | 0 |
| `two-copies` | 25 | 0 | 0 | 0 |

| Program in | Programs with findings to hold | Found | Missed | Said, and not so |
|---|---|---|---|---|
| Python | 48 | 23 | 0 | 1 |
| JavaScript | 10 | 5 | 0 | 0 |
| Go | 10 | 5 | 0 | 0 |
| Java | 10 | 5 | 0 | 0 |

Wrong now:

- `each-object-names-the-next` (Python): obs.serial said, and is not so. a request does not say that its key came from the last answer: the finding says "if each key is known before", and here none is
<!-- /figures -->

## On programs that are not ours

Before 42.0, small jobs of four open-source table and pipeline writers were tried under `crash` and `two-copies` on the
demo store, unchanged. No answer was known beforehand: each verdict was checked by hand against what the runs left.

| Writer | `crash` | `two-copies` | What it is |
|---|---|---|---|
| deltalake 1.7, `overwrite` | degraded | degraded | a run again commits a version more: right for an overwrite (`may-repeat`) |
| deltalake 1.7, 3 `append`s | degraded, 5 of 6 | degraded | so: the rows are there twice |
| pyiceberg 0.12, `overwrite`, a SQL catalog | survived | survived | what the killed run wrote, the catalog never names |
| lance 15, `overwrite` | degraded, 1 of 3 | degraded | as Delta's |
| dlt 1.33, `replace` | degraded, 1 of 5 | degraded | one more row in its log of loads; the data is whole |
| dlt 1.33, `append`, its state folder lost with the run | degraded, 3 of 5 | degraded | so: the items are there twice |

No lost or changed data was found, and nothing here is a defect of those projects. The trials found three of sonde's,
fixed in 42.0: a load id that happened to be all digits read as an object missing (dlt called *broke*), a table's files
no commit names counted as harm, and a fix (`If-None-Match`) that such writers already do.

## What the figures say, and do not

- **They are of these programs**, written by sonde's authors, who know its rules: 100% means that no wrong answer is
  known, not that yours will get none. A wrong answer you meet is a case to add: [open an
  issue](https://github.com/hxddh/sonde/issues) with the program, or its run under `share --redact`.
- A program sonde answers wrongly stays in, marked `known` with why, and counts against it.
- `obs.serial` is held to the programs about it alone: most loops here are one after another, and whether that costs
  enough to be said depends on the machine.
- Findings the built-in store cannot bring about (throttling, checksums a store refuses, a pool too small) and
  Hadoop's are held by the tests of `crates/analysis` alone.
- **Two copies at once** are two interleavings of many. A survived one says that these two left the data right.
