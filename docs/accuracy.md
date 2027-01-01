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
sonde 53.0.0, 272 programs.

| | |
|---|---|
| Mistakes found | 97 of 97 (100%) |
| Findings said that are so | 97 of 97 (100%) |
| Right programs left alone | 108 of 108 (100%) |
| Trials' verdicts right | 130 of 130 (100%) |
| … and of all, `unclear`: it says it cannot tell | 8 of 130 (6%) |
| Mended by what sonde says, start to end | 8 of 8 (100%) |

| Finding | Found | Missed | Said, and not so |
|---|---|---|---|
| `obs.abortedinuse` | 1 | 0 | 0 |
| `obs.cachedlong` | 1 | 0 | 0 |
| `obs.classlost` | 1 | 0 | 0 |
| `obs.clockkeys` | 1 | 0 | 0 |
| `obs.coldsmall` | 1 | 0 | 0 |
| `obs.connections` | 2 | 0 | 0 |
| `obs.copied` | 2 | 0 | 0 |
| `obs.crawl` | 1 | 0 | 0 |
| `obs.deletedfirst` | 1 | 0 | 0 |
| `obs.deletedinuse` | 1 | 0 | 0 |
| `obs.deletednewer` | 1 | 0 | 0 |
| `obs.deletes` | 4 | 0 | 0 |
| `obs.earlymarker` | 1 | 0 | 0 |
| `obs.elsewhere` | 1 | 0 | 0 |
| `obs.emptied` | 1 | 0 | 0 |
| `obs.firstpage` | 1 | 0 | 0 |
| `obs.growing` | 1 | 0 | 0 |
| `obs.headget` | 4 | 0 | 0 |
| `obs.headlisted` | 1 | 0 | 0 |
| `obs.hot` | 7 | 0 | 0 |
| `obs.latekeys` | 1 | 0 | 0 |
| `obs.laterlook` | 1 | 0 | 0 |
| `obs.leftover` | 1 | 0 | 0 |
| `obs.listed` | 1 | 0 | 0 |
| `obs.markers` | 3 | 0 | 0 |
| `obs.metaignored` | 1 | 0 | 0 |
| `obs.metalost` | 1 | 0 | 0 |
| `obs.mirrored` | 1 | 0 | 0 |
| `obs.misspelt` | 1 | 0 | 0 |
| `obs.mixedread` | 1 | 0 | 0 |
| `obs.movedfirst` | 1 | 0 | 0 |
| `obs.nameinuse` | 1 | 0 | 0 |
| `obs.nameorder` | 1 | 0 | 0 |
| `obs.nearranges` | 1 | 0 | 0 |
| `obs.neverread` | 1 | 0 | 0 |
| `obs.notstored` | 1 | 0 | 0 |
| `obs.offsetlost` | 1 | 0 | 0 |
| `obs.orphans` | 1 | 0 | 0 |
| `obs.overlap` | 1 | 0 | 0 |
| `obs.ownoutput` | 1 | 0 | 0 |
| `obs.pages` | 2 | 0 | 0 |
| `obs.partlost` | 1 | 0 | 0 |
| `obs.passedover` | 2 | 0 | 0 |
| `obs.piecemeal` | 1 | 0 | 0 |
| `obs.polled` | 1 | 0 | 0 |
| `obs.raced` | 1 | 0 | 0 |
| `obs.rangeagain` | 1 | 0 | 0 |
| `obs.readagain` | 1 | 0 | 0 |
| `obs.renewed` | 1 | 0 | 0 |
| `obs.rewritten` | 1 | 0 | 0 |
| `obs.rmw` | 5 | 0 | 0 |
| `obs.serial` | 2 | 0 | 0 |
| `obs.siblings` | 1 | 0 | 0 |
| `obs.small` | 8 | 0 | 0 |
| `obs.smallreads` | 1 | 0 | 0 |
| `obs.staleround` | 1 | 0 | 0 |
| `obs.stoppedatgap` | 1 | 0 | 0 |
| `obs.storedasked` | 2 | 0 | 0 |
| `obs.sweptunread` | 1 | 0 | 0 |
| `obs.tagged` | 1 | 0 | 0 |
| `obs.tagslost` | 1 | 0 | 0 |
| `obs.unfinished` | 1 | 0 | 0 |
| `obs.unread` | 1 | 0 | 0 |
| `obs.untyped` | 1 | 0 | 0 |
| `obs.unusednames` | 1 | 0 | 0 |
| `obs.wholeread` | 1 | 0 | 0 |

| Trial | Right | Harm missed | Alarm, and all was well | Degraded and broke mixed up |
|---|---|---|---|---|
| `crash` | 44 | 0 | 0 | 0 |
| `cut-body` | 2 | 0 | 0 | 0 |
| `denied` | 13 | 0 | 0 | 0 |
| `error` | 9 | 0 | 0 | 0 |
| `lost-answer` | 4 | 0 | 0 | 0 |
| `lost-race` | 2 | 0 | 0 | 0 |
| `other-writer` | 3 | 0 | 0 | 0 |
| `slowdown` | 11 | 0 | 0 | 0 |
| `two-copies` | 42 | 0 | 0 | 0 |

| Program in | Programs with findings to hold | Found | Missed | Said, and not so |
|---|---|---|---|---|
| Python | 156 | 79 | 0 | 0 |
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
| `polars-files` | 0.94 s | 0.62 s | 0.31 s | 0.28 s | 0.18 s to 0.54 s | 3.88 s | 4.14 s |
| `pandas-files` | 1.18 s | 0.53 s | 0.65 s | 0.82 s | 0.49 s to 1.35 s | 9.03 s | 9.97 s |
| `delta-commits` | 1.93 s | 0.61 s | 1.31 s | 1.31 s | 0.64 s to 2.16 s | 2.97 s to 13.62 s | 13.74 s |
| `iceberg-commits` | 2.82 s | 1.38 s | 1.43 s | 1.30 s | 0.84 s to 2.33 s | 4.70 s to 16.24 s | 14.34 s |
| `lance-versions` | 1.05 s | 0.63 s | 0.43 s | 0.52 s | 0.36 s to 0.95 s | 5.44 s | 5.98 s |
| `s3fs-exists` | 1.40 s | 1.13 s | 0.28 s | 0.27 s | 0.17 s to 0.49 s | 5.34 s | 6.05 s |
| `arrow-listed` | 0.77 s | 0.66 s | 0.11 s | 0.10 s | 0.07 s to 0.16 s | 4.22 s | 4.75 s |
| `zarr-chunks` | 2.25 s | 1.00 s | 1.24 s | 1.12 s | 0.76 s to 2.02 s | 3.34 s to 12.62 s | 3.65 s |

| Asked of a program that knows | |
|---|---|
| Which function led to the requests of one it shares | right |
| What it did with no request in flight, and at which line | right |
| What each process sent | right |
| Where it is while nothing happens | right |
| Which step of two runs got faster, and by how much | right |
| Whom a long upload waited for: the program that made its body | right |
| Whom a long download waited for: the program that worked on it | right |
| Of requests at once, the part they waited for the program | right |
| 32 threads of one interpreter: is the store the limit? | right |
| The same of a store that is far: it is | right |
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
process sent, where it is stuck, which step of two runs moved, and what of its requests waited for the program and not the store (52.0). sonde's answer is held to theirs, a time within 15%. A wrong one is no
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
| 46.2 (the same; its programs `q01`–`q20`) | 20 | 5 of 14 | 2 of 6 |
| 47.0 (the same; its programs `r01`–`r20`) | 20 | 4 of 13 | 4 of 7 |
| … each request taking 30 ms, and `late-object` too | the same 20 | 4 of 13 | 2 of 7 |
| 48.0 (`denied` too; its programs `s01`–`s20`) | 20 | 2 of 13 | 4 of 7 |
| … each request taking 30 ms, and `late-object` too | the same 20 | 2 of 13 | 4 of 7 |
| 49.0 (its programs `t01`–`t20`) | 20 | 2 of 13 | 3 of 7 |
| … each request taking 30 ms, and `late-object` too | the same 20 | 2 of 13 | 2 of 7 |
| 50.0 (`u01`–`u20`, before the rules made from them) | 20 | 1 of 13 | 4 of 7 |
| … `v01`–`v20`, after those | 20 | 4 of 13 | 5 of 7 |
| … `x01`–`x20`, after those made from `v` too | 20 | 1 of 13 | 3 of 7 |
| … jobs of open-source projects (`w01`–`w10`) | 10 | 2 of 6 | 2 of 4 |
| 51.0 (`y01`–`y20`) | 20 | 0 of 13 | 3 of 7 |
| 56.0 (`za01`–`za20`: failures caught and passed over), on 55.0.0 | 20 | 1 of 11 | 9 of 9 |
| … on 56.0 itself, its rules made after | the same 20 | 9 of 11 | 9 of 9 |

48.0, 49.0 and 50.0 each set out to do better (50.0: a third found, three in four left alone). **None did**, and 51.0 made no rule for it. Each set is asked
for mistakes other than those before it, and sonde knows the kinds it has rules for: of what a stranger gets wrong it finds
about one in six. Eleven rules made from the first two sets of 50.0 found nothing in the third. Silence is not a clean bill.
**What finds the rest is [`sonde review`](#with-an-agent-sonde-review).**

### With an agent: `sonde review`

The same programs, their cases given to a model that saw nothing else: not the truth, not the set, not that some are right.
*Found*: the mistake named, and its facts held by the recording (*evidence* or *proven*).

| | sonde alone | with a strong model | with a small one |
|---|---|---|---|
| `u01`–`u20`: found | 1 of 13 | 10 of 13 | 6 of 13 |
| … right, left alone | 4 of 7 | 7 of 7 | 7 of 7 |
| `v01`–`v20`: found | 4 of 13 | 12 of 13 | 13 of 13 |
| … right, left alone | 5 of 7 | 7 of 7 | 6 of 7 |
| `x01`–`x20`: found | 1 of 13 | 10 of 13 | 8 of 13 |
| … right, left alone | 3 of 7 | 7 of 7 | 7 of 7 |
| `w01`–`w10`, open-source projects: found | 2 of 6 | 6 of 6 | 4 of 6 |
| … right, left alone | 2 of 4 | 4 of 4 | 4 of 4 |
| **All: found** | **8 of 45 (18%)** | **38 of 45 (84%)** | **31 of 45 (69%)** |
| **… right, left alone** | **14 of 25 (56%)** | **25 of 25** | **24 of 25** |

The aim for `review` with a strong model, three in four found and five in six left alone, is met on each set. These are one answer each.
Four more were named rightly and stayed *unproven*, a fact of theirs not holding or their trial surviving (u01, u05, v14, x04); three
were missed (u04, x03, x18), all of cost alone.

**Asked three times** (51.0: `y01`–`y20`, new, each case given three times to each model; the aims: 85% and no untrue claim of a
right one for the strong, 75% for the small):

| | sonde alone | with a strong model | with a small one |
|---|---|---|---|
| Found, each time | 0 of 13 | 12, 13, 13 of 13 | 10, 11, 12 of 13 |
| … **in all** | | **38 of 39 (97%)** | **33 of 39 (85%)** |
| … of the 13, every time · at least once | | 12 · 13 | 10 · 12 |
| Right, left alone, each time | 3 of 7 | 6, 6, 6 of 7 | 4, 5, 5 of 7 |
| … a claim of them that is not so | | none | 4 of 21 |

The strong model's one miss was named rightly and *unproven*, one of its six facts naming the wrong request (y06; 51.0 now lets the
other five hold it, which this table does not count). What both said each time of a right one (y16) is so, and costs: it opens its table
again for each file it has already booked. The small model never saw y20 (numbers past 2^53 through a float), and named for y15 and
y17 a trial that cannot show them. What it said untruly: of y08 and y18 (twice), how the test is
set up taken for the program; of y14, a second at a border that does no harm.

**And without sonde?** (51.1) The same two models, given the code of `y01`–`y20` alone, twice each, with the case's questions:

| | code alone, strong · small | with `sonde review`, strong · small |
|---|---|---|
| Found | 26 of 26 · 26 of 26 | 38 of 39 · 33 of 39 |
| A claim of a right one that is not so | 0 of 14 · 3 of 14 | 0 of 21 · 4 of 21 |

On programs of one file, whose data is made in the code, the agent finds what is wrong by reading: sonde does not make it see more, and
the small model found less with the case than without. The code put before the requests in it did not help (31 of 39, against 34 as
it is, asked anew), so it stays as it is.

**A program of several files** (52.0): 18 of the same programs, written anew as projects of 7 or 8 files, each asked once of the strong model
and twice of the small one. Until 51.1 the case held the files that sent requests; it now holds those they import as well.

| | the files that sent, strong · small | the program, strong · small |
|---|---|---|
| Found | 9 of 11 · 16 of 22 | 11 of 11 · 19 of 22 |
| A claim of a right one that is not so | 0 of 7 · 2 of 14 | 0 of 7 · 1 of 14 |

With the code of all of it and no recording, 11 of 11 and 22 of 22, and 0 of 7 and 3 of 14: as above. What the recording adds is what reading
cannot give:

- **What was really sent.** Asked how many requests the code makes, the strong model came within a tenth for 15 of these 20 and for 10 of
  17 jobs of open-source libraries; where a library decides, it was out by up to three times (DuckDB, Polars), and it named the
  line that sends the most for 17 of 20.
- **Whether it is so**, and after the change whether it is gone: 12 of 12 mended programs were said to be, and 12 of 12 left as they were were
  said to be still wrong.

Programs of dozens of files, or whose data comes from elsewhere, are not measured.

The programs were written by one model and judged by another of the
same maker, so take the figures as an upper bound, and yours as the measure.

### 46.1's

Its twenty were asked to be hard: at least half, mistakes "a tool could easily miss". In full, against
[what is true of each](../tools/accuracy/blind/truth.json):

| | |
|---|---|
| Found | an upload never aborted (p03); 233 small reads one after another (p07); a shared file written back blind (p09); outputs named by chance (p10, `crash`); multipart for small files (p14) |
| Missed, its cost shown | s3fs's read-ahead: "read 93.6 MiB again", no finding (p17) |
| Missed | a cursor that late keys sort before (p01); an MD5 held to a multipart ETag (p04); originals deleted before their replacements (p05); a prefix with no closing slash (p08); a HEAD for what the listing said (p12); `_SUCCESS` before the parts (p13); ranges of an object being replaced (p16); a growing log sent whole each time (p19); only the first page of a listing (p20) |
| Right, and spoken of | a manifest read for the ETag it is then written on, called read again and again (p15); a table's pointer, "safe only while nothing else writes it" (p18) |

Mended since: p15's false word; s3fs's program was given asyncio code, which it has no use for; trials on the demo store
refused a program the deletes of its own files, so p05, p08 and p18 could not be tried. Small files a program makes as its
own input are said to be small, and are: not counted either way. Since 46.2, p05, p08, p12, p13, p16, p19 and p20 are found:
rules made with them in sight, so no measure of the next stranger's.

### 46.2's

Written the same way, after its rules were done, and recorded once before any was changed. Of the seven
findings 46.2 added, three had a program here to find: one was found (q07), two were not (q17, q20).

| | |
|---|---|
| Found | a day's total counted in the sum of its hours (q01, `crash` and `two-copies`); an upload never aborted (q03); a prefix with no closing slash (q07); an MD5 held to a multipart ETag, seen by its cost: the same files uploaded again (q08); a lease released that was another's (q11, `two-copies` and the ledger written back blind) |
| Missed, its cost shown | an array's chunk read and written back for each step (q10) |
| Missed | parts left of a longer build before (q04); s3fs's cached listing (q06); `STANDARD_IA` for small files deleted within seconds (q12); 160 GETs awaited one by one (q14); a cursor by key order that later keys sort before (q15); a pointer switched before its shards are up (q17); a copy onto itself that drops the content type (q18); logs deleted while the archive of them is an open upload (q20) |
| Right, and spoken of | objects under random names, of which a killed run leaves some more (q05, q19, `degraded`); 38 ranges of one file, each held to its ETag (q09); a lazy scan's footers read twice (q16) |

Mended since: a pointer (`current.json`, `latest.json`) written ahead of each version is found (q17); q20's kind is, where the
logs are not the program's own of that run.

### 47.0's

Written the same way, by one who had the forty before in sight and was asked for other kinds of mistake.

| | |
|---|---|
| Found | photos renamed through the program (r04); a table of routes read again for every ticket (r13); a file read in ranges as it is replaced (r15); a result asked for a hundred times before it is there (r16) |
| Missed | outputs named to the second, one over another (r01); a refused read taken for "none yet", and the ledger begun anew (r03); a name order that is no number order (r06); uploads whose failures nobody looks at (r07); HEAD, then a PUT with no condition (r09); a client for every request (r10); a cursor by the time a round ended, not began (r12); a delete's `Errors` unread (r18); an order moved to `done/` before its invoice is made (r20) |
| Right, and spoken of | objects under random names, of which a killed run leaves some more (r02, r05, r17: `degraded`); small files of a log shipped as it is written (r17) |
| … and at 30 ms with `late-object` | called broken: two that leave alone what is there already (r08, r14; r02 too), for a trial on the demo store began on what the run before it had left; one that saw a number missing and stopped (r17) |

Mended since, so no measure of the next stranger's: every trial on the demo store starts where the clean run did; a program that
stops on data not there yet is `degraded`. Not mended: whether more objects under new names are meant, or the same rows twice, is not told by what is left
(tried, and it would have taken back what is rightly said of two open-source jobs).

### 48.0's

Written the same way, by one who had the sixty before in sight and did not know the rules. The new trial (`denied`) and the
first five new findings found none of its mistakes: one was of their kinds (s06), and the demo store's times, to the millisecond, hid it.

| | |
|---|---|
| Found | previews deleted one request each (s08); a lock that a killed run leaves held for good (s12, `crash`) |
| Missed | whole recordings read for the first 44 bytes of each (s02); a write held to the ETag of a HEAD just before it, not of its read (s03; a HEAD more than needed was said, of the very line); a site with no content types (s05); a time to go on from that S3 says to the second (s06); a delivery sent anew, then deleted by name (s09); ranges that share a byte (s11); fresh files deleted as nobody's (s14); tags sent after each object (s15); a playlist cached for a year (s17); a whole library listed for each photo (s18); a 412 taken for "stored already" (s20) |
| Right, and spoken of | a table's log that a refused write leaves short while the program ends well (s01, `denied`: a thread that dies unheard, so there is something in it); small labels, and a spool emptied one delete each (s07) |
| Not tried | one that tags what it writes (s04): the demo store took `?tagging` for the object itself, and wrote the tags over it. s15 was called broken for the same reason |
| … and at 30 ms | the same, but two called broken by `late-object` for another number in an id (s01, s03) |

Mended since, so no measure of the next stranger's: s03, s05, s06, s09, s11, s15 and s17 are found, by rules made with them in
sight; the demo store keeps tags, and says a time to the second; an id of digits alone is an id; inputs deleted each as its
turn is done are no word (s07). Not found still: s02, s14, s18 and s20.

### 49.0's

Written the same way, by one who did not know the rules. [Premises](cli.md#premises), new here, are counted apart: they
are no findings, and speak of right programs too.

| | |
|---|---|
| Found | an object for each passage of a day's export (t01); a HEAD for what the GET says (t13) |
| Missed, its cost shown | a sleep "for the listing to catch up": "sleeping took 84% of the run, most of it at" its line, no finding (t20) |
| Missed | the next number taken from a count, after a delete (t03); parts numbered as they finish (t04); parts of the evening before taken for this one's (t06); keys of an event used URL-encoded as they come (t07); a Parquet file read whole for two of 40 columns (t09); the set a reader may still be loading deleted (t10); tags replaced, not added to (t12); an order claimed by a copy, then a delete (t15); previews stored where the listing finds them (t17); "newest" by a time that a copy renews (t18) |
| Premises | one at most a program, eight in all, seven of them true. None named a mistake. Untrue: that names come in order, of a cursor that stays behind for those that do not (t02) |
| Right, and spoken of | a state of one writer each, "another writer's change is lost" (t16, t19); a refused write in a thread that dies unheard while the program ends well (t02, t14, t19: `denied`, so there is something in it) |
| … and at 30 ms | a binary search's reads "one after another" (t11); a killed run's leftovers called `degraded` (t16) |
| The two trials tried only by name | `other-writer` broke four of seven right ones and three of the others, as it is made to: whether another writer is ever there, the program's author knows. Wrong: a program that its `If-Match` stops was called broken (t11); so was one under `new-file` for what its next run would do (t20) |

t17 was called `degraded` at the first run, and is not counted: the folder's id was all digits by chance, and read as one that
every run shares.

Mended since, so no measure of the next stranger's: the words on t02, t11 and t16; `new-file`'s on t20; an id all of digits.
Not mended: t19, whose two reads and two writes are, request for request, what two writers would send. No rule was added
for what was missed.

### 56.0's

Two sets, each by someone who did not know the rules, run once on 55.0.0 before any was changed; then on 56.0, whose rules were made
for such failures, so its figures say what it does now and not how it would do with a stranger's.

Programs that catch a failure and go on, beside right ones that do the same where it is an answer (a lock lost, a file that need not be there):

| | |
|---|---|
| Found (56.0) | what was to be written and never was: a copy that failed before its source was deleted (za02), and za04, za05, za09, za10, za14, za16, za18, za20 |
| Missed | za07, za12: every request was answered; what is wrong is in what the program did with the answers |

[Days of production logs](../tools/accuracy/logs) (access logs, CloudTrail, a trace; 16,000 to 30,000 requests of five to seven services each; 8 with
11 problems, 4 healthy days). A problem is told when its service, its folder and when it began are:

| | 55.0.0 | 56.0 |
|---|---|---|
| Problems told | 0 of 11 (3 counted, with neither who nor when) | 10 of 11 |
| … beside the log of the day before (two have one) | 0 of 2 | 2 of 2 |
| Healthy days with a new warning | | 0 of 4 |

Missed: a service that stopped sending, with no error (zl04): in one log it looks like a job that was done. Beside another log it is the first line.

### 51.0's

Twenty more, written the same way. sonde alone named none of the thirteen mistakes: they are in what the data means, not in how it is asked for (a file sent
before its buffer is flushed, y01; a calendar year beside an ISO week, y03; the first member of many in a gzip, y04; one staging key for
eight threads, y06; NULL in a merge, y07; a size taken for a change, y09; a delete in a versioned bucket, y10; a schema from the first file,
y12; a filter that skips no partition, y13; a folder with something in it taken for done, y15; a loop of retries that runs out in silence,
y17; an overwrite of the whole table, y19; a number through a float, y20). It spoke of four right ones: small files kept so (y02), requests
one after another (y05, y14), a log read again (y16, which is so).

### 50.0's

Three sets of twenty written the same way, each by one who had those before in sight and did not know the rules, and ten jobs
of dlt, Delta, Iceberg, Lance, Arrow, Zarr, DuckDB, Polars and smart_open. In full, against [what is true of each](../tools/accuracy/blind/truth.json);
here is what sonde said with no agent.

| | |
|---|---|
| Found | uploads waited for one by one (u14); a transfer that a killed run books twice (v05, `crash`); a tree walked folder by folder (v06); a file read 8 KB at a time (v13); a lease taken over blind (v14); a listing in pages of twenty (x07); blocks of an array two workers share (w01); one table scanned for each shop (w08) |
| Mended since the first set | part files written over unread (u01, w07); a stream sent twice, the second time empty (u05); late files deleted unread (u07); a storage class a move leaves behind (u11); a log begun anew (u12); an upload aborted in use (u18) |
| … since the second | metadata a copy lets go (v04); a folder by `hash()` (v08); a count ended at a gap (v15); two sources mirrored over each other (v16); a HEAD after each write (v18) |
| Missed, and no rule made | what only the program's purpose tells: the newest by the wrong part of a name (v01), a day closed too soon (v10), an order by a time to the second (v20), exports moved up from the wrong end (x02), a verdict lost in a set of tags (x04), a label that is not so (x06), an upload continued with another file (x09), `Expires` taken for a deletion (x10), a lost card that still opens (x13), letters counted for bytes (x17) and more |
| Right, and spoken of | small events, some of them empty (u09, u20); a probe's own rounds (u13); a listing begun at a random name (v02); HEADs that ask whether a picture changed (v17); tables its host takes away itself (x01); streaming ahead of the ear (x08); empty files, which it looks for (x12); small files for good (x16); a table format's own reads (w05); an old version read on purpose (w09, `crash`) |

Mended since, so no measure of the next stranger's: the words on u13, v02, v17, x01 in part, and x12.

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
