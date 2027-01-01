# What is stable

What is listed under **Stable** changes only in a major release; everything else may change in any release.

The contract starts at 19.0 (D-138). A break comes only in a major, in the major that makes it, and is said in its
[changelog](../CHANGELOG.md); nothing removed lives on as an alias.

## Stable

| | What | Documented in | Tested by |
|---|---|---|---|
| Run files | The `.sonde` format: header, records, log lines, versioning | [run-format.md](dev/run-format.md) | `the_format_as_its_spec_says` (`crates/analysis/src/run.rs`) |
| JSON outputs | Every `-f json` output: required fields, types, meanings | [schemas/](schemas/), one JSON Schema (draft 2020-12) each | `crates/sonde-cli/tests/schemas.rs` |
| `sonde.toml` | `[check]` (`max-requests`, `max-waiting`, `max-errors`, `max-transfer`, `findings`, `tolerance`, `baseline`), `[program]` (`name`, `runs`, `runs-per-month`), `[record]` (`policy`, `name-callers`, `tls`), `[[scenario]]` (`name`, `fault`, `on`, `prefix`, `times`), `[data]` (`ignore`, `may-repeat`, `exact`, `crash`, `two-copies`, `denied`), and each value's meaning | [configuration.md](configuration.md#sondetoml), [cli.md](cli.md) (`check`), [trials.md](trials.md#a-projects-own-scenarios), [recording.md](recording.md#what-a-recorded-program-may-do) | `crates/analysis/src/project.rs` (one reader for CLI and app) |
| `config.toml` | Its place, `[settings]` (`theme`, `language`, `prices`), `[[endpoint]]` (`id`, `name`, `url`, `region`, `vendor`, `path-style`, `ca-file`, `buckets`, `sign-payload`, `credentials`, `egress`), and each value's meaning | [configuration.md](configuration.md#configtoml), [credentials.md](credentials.md) | `crates/sonde-core/src/config.rs` |
| Exit codes | Each code's meaning | [cli.md](cli.md#exit-codes) | `crates/sonde-cli/tests/cli.rs` |
| Commands and flags | Subcommands, flags, arguments, `-f` formats, the environment a recorded program gets | [cli.md](cli.md), [recording.md](recording.md) | `crates/sonde-cli/tests/cli.rs` |

`schemas.rs` reads real outputs against the schemas strictly, both ways: every field an output holds is in its
schema, and every property a schema names is in an output or listed there with why.

| Command | Schema |
|---|---|
| `sonde show -f json` (and `--since`, `--all`, `--errors`, `--requests`) | [show](schemas/show.schema.json) |
| `sonde show --by DIM -f json` | [show-by](schemas/show-by.schema.json) |
| `sonde review --with CMD -f json` (or `--answer FILE`) | [review](schemas/review.schema.json) |
| `sonde check -f json` | [check](schemas/check.schema.json) |
| `sonde check --init -f json` | [check-init](schemas/check-init.schema.json) |
| `sonde runs -f json` | [runs](schemas/runs.schema.json) |
| `sonde runs trend -f json` | [runs-trend](schemas/runs-trend.schema.json) |
| `sonde replay RUN -e E -f json` | [replay](schemas/replay.schema.json) |
| `sonde replay RUN -e A -e B … -f json` | [replay-stores](schemas/replay-stores.schema.json) |
| `sonde replay RUN -e E … -f json` without `--yes` (the dry run, exit 4) | [replay-plan](schemas/replay-plan.schema.json) |
| `sonde endpoints list -f json` | [endpoints-list](schemas/endpoints-list.schema.json) |
| `sonde endpoints test -f json` | [endpoints-test](schemas/endpoints-test.schema.json) |
| `sonde endpoints test --probes B -f json` | [endpoints-probes](schemas/endpoints-probes.schema.json) |
| `sonde bucket size -f json` | [bucket-size](schemas/bucket-size.schema.json) |
| `sonde bucket uploads -f json` | [bucket-uploads](schemas/bucket-uploads.schema.json) |
| Any command's `-f json` that failed (since 36.0) | [error](schemas/error.schema.json) |

## Not stable

- Text for people: `-f text`, `-f markdown`, `-f github`, all of stderr. Use `-f json`.
- Display text inside JSON: each property a schema says is "Display text, not stable": the `*Text` phrase arrays,
  a finding's and an operation's sentences (`text`, `phrases`, `title`, `notes`) and `show --by`'s sentence. Read the figures and ids beside them.
- The desktop app, the shared HTML page, the app–Rust bridge.
- The runs folder's index and the data directory's other files (caches); an unreadable
  cache is rebuilt.
- The Rust crates' APIs.
- A finding's text. Its `identity` (what `[check.findings]` names) is made by versioned rules ([cli.md](cli.md#the-fix-loop)).

## Versions

| Release | Changes |
|---|---|
| **Major** (`34.0.0`) | a stable thing breaks: a required field removed, renamed, retyped or redefined; a new run format version; a `sonde.toml` key or flag removed or redefined; an exit code redefined |
| **Minor** (`24.1.0`) | any other change in behaviour: new commands, flags, fields, `sonde.toml` keys, findings, scenarios; app and text changes |
| **Patch** (`24.0.2`) | fixes where documented behaviour did not hold |

Within a major:

- JSON objects may gain fields; read the ones you know (schemas leave objects open). A field added is in its schema
  in the same release: the test reads the schemas as closed. An `enum` gains values only in a minor that says so.
- A run's file may gain fields within its version. sonde reads its own format version, and from 44.0 the one before, and
  refuses any other by name.
- `sonde.toml` may gain keys. An older sonde refuses an unknown key (exit 64) rather than half-reading the file.
- An exit code keeps its meaning across commands: 1 is worse than asked (`check` past its budget, `run --verdict`
  worse, `replay` on a store the program won't run on), 2 is only different ([cli.md](cli.md#exit-codes)). A check
  the store does not make is a caveat, not a 1.

### Breaks

- **35.0**: `replay` exited 2 for a program that would not run; now 1.
- **35.0.1**: a flag's value sonde cannot take is 64, not 70; an endpoint not saved is 70, not 1 and 64.
- **36.0**:
  - `run --verdict` exits 6 when the program failed, not the program's own status, which collided with 1, 3 and 5.
  - The calibration's `verdict` is never `unknown`: the second run is judged against `check`'s room
    (`provisional`).
  - Identity rules 7: `obs.serial` is one finding a loop, `obs.serial|<shape of key>|<read, write>|<file function>`.
  - `show -f json` is what an agent acts on. Only with `--all`: `operationsTotal`, `waiting`, `cost`, `month`,
    `time`, `tail`, `headroom`, `ledger`, `whatIf`, `signals`; a diagnosis's `text`, `also`, `savingText`, `basis`,
    `simulated` and `atOnce`; the run header's `format`, `version`, `sonde`, `url`, `region`, `pathStyle`, `caFile`,
    `tls`, `policy` and `programStart`.
  - A diagnosis's own `at` and `fix` are gone (its members' say each), and a caller's `place` when it has `file` and
    `line`.
  - JSON is one line when stdout is not a terminal.
  - `verify` has `--verdict`, and a data or config directory that is not the platform's.
  - A failed command with `-f json` writes [error](schemas/error.schema.json) on stdout, not text on stderr.
  - `run` with no store named or configured, from a script, is refused (64), not sent where an AWS SDK would go.
  - A run's `command` is kept with its secrets hidden, as `share` hid them; `verify` runs it as typed, which only the
    machine that recorded it keeps, and is null for a run from elsewhere whose command hides a value, said in
    `verifyMissing` (D-586).
  - `sonde layout` and `layout.schema.json` are gone (D-579).
  - `check -f json` compares as `show` does (D-581): `since` is `show`'s comparison object (`verdict` better, same,
    worse or unclear; `change`; `findings`); what `since` was is `pastSince`; `check.verdicts` is `check.rows`. The
    top-level `verdict` sentence, `change` and `check.newWarnings` are gone.
  - The budget is `sonde.toml`'s `[check]` only: `check --max-requests`, `--max-waiting`, `--max-errors`,
    `--max-transfer` and `--tolerance` are gone (D-582).
  - `show --app` is gone (D-583).
  - `run --same-place` is gone: a trial whose runs share a place runs, warned, not refused (77) (D-580).
  - A finding's `kind` gains `obs.checksum` (D-584).
- **37.0**:
  - `check` with nothing to check (`baseline = "auto"` with none set, and no limit) is 64, not a pass; `check --init`
    writes `max-requests` and `max-errors`. An empty `[check.findings]` knows no finding: any fails. The Action, with
    no baseline found and no limit in `sonde.toml`, fails the job (64) where it passed (D-593).
  - `run --verdict` and `since.verdict` (`show`, `check`): a finding's count more or less moves it only when the run's
    requests moved the same way; a run of another program, or of a changed command, is `unclear`; the time is held to
    `sonde.toml`'s `tolerance`. The run before is the one `run --since` names, else the program's in the same folder
    (D-592, D-594).
  - `since.change.wallMs` and `check`'s `run.wallMs` are from the first request to the program's end (D-595).
  - `since.previous` is an absolute path; `verify` names the run with `--since` (not in `check -f markdown`).
  - A diagnosis's `savesMs`, `savesCost` and `savesRequests`, and each member's `at` (null when not known), are always
    there.
  - A `GET ?part&partNumber=N&uploadId=X` is `GetPart` (an operation's `kind`, a scenario's `on`), not `ListParts`
    (D-600).
  - The `sse-c` probe on a bucket that blocks SSE-C writes is `skipped`, not an error or `unsupported` (D-607).
- **38.0**:
  - `check` with nothing to check is `-f json` code `nothing-to-check`, not `usage` (still 64). The Action passes
    a first run with nothing to check (`baseline: auto` found none, no limit), and keeps its run as the baseline,
    where 37.0 failed it.
  - A bucket's `GET`/`PUT ?default-storage-class` is `GetBucketDefaultStorageClass`/`PutBucketDefaultStorageClass` (an
    operation's `kind`, a scenario's `on`); 37.0 named the GET `ListObjects` and the PUT `Unknown`.
- **39.0**:
  - `bucket abort-uploads --older-than-days N` is `--days N`, as `lifecycle` has it; `--plan ID` is gone from both
    (`--yes` confirms the same command's latest dry run).
  - `run --fault S` is `run --trial=S[,…]`; `--trial` alone tries the scenarios chosen (or sonde.toml's). `verify`
    and a trial's `next:` name them so.
  - `share --baseline B RUN` is `share B RUN`: the run before is the first of two, a run, `auto` or a URL.
  - `sonde.toml`'s `[check] expect = { "id" = "why" }` is `[check.findings]`'s `"id" = "why"`: a count there is a
    finding known, a reason one kept on purpose. The old key is refused (64), naming the new one. A table of
    reasons alone holds no other finding, as `expect` alone did.
  - `show --by -f json`: `p50Ms`, `p95Ms`, `p99Ms` are null, not 0, for a run whose requests are not timed
    (CloudTrail).
  - A HAR or a gzip cut short is bad data (65), not a usage error (64), as a CloudTrail file is.
  - `share` refuses a run past what a page holds (about 180 MB of its document): exit 70, nothing written.
  - An incomplete run (`run.incomplete`: sonde killed as it recorded, or requests not written) is never a baseline
    (`--set-baseline` and `check --baseline` refuse it, 64) nor the run another is compared with; its verdict is
    `unclear` (5), and `check` passes none (5, not 0). A full disk during `run` exits 70 unless the program failed.
  - `runs prune --keep N` keeps each program's newest N by when the file was written, not the newest N in all.
  - `run --verdict` and `since.verdict`: `obs.pool` new or fixed moves no verdict.
  - `endpoints test -f json`: `identityNote` is null once the test failed (STS is not asked).
- **40.0**:
  - `limit.kind` of a run whose requests queued at the client's most but whose pool more at once did not help (`atOnce`
    `flat`, a larger pool than the run before's no faster, or the run before's said so) is `firstByte`, the store's
    limit, with `atOnce` kept as evidence; 39.0 said `concurrency` and then that the store was the limit.
    `concurrency` is only a run offered a larger pool (`obs.pool`). A reading fixed, in a major.
  - A trial's read made several times whose call the SDK gave up on (numbered attempts ending in error, fewer answers
    than the clean run) is given up, the scenario `degraded`, not `survived`; the SDK's own next attempt is a retry,
    not read again later.
- **41.0**:
  - `limit.kind` of a run whose every request failed (lookups that found nothing aside) is `failed`, with `why`
    `unreachable`, `refused`, `keysRefused`, `noBucket` or `allFailed` and why in `text`; 40.0 said `program` (or
    another kind) and only the text said why. `limit.why` is in every output, not only with `--all`.
  - `run --verdict` and `since.verdict`: a run whose every request failed is `unclear` (5) with `since.allFailed`, never
    `better` or `same`; it is never the run another is compared with (as an empty run), nor in its program's noise
    band. 40.0 said `better` (0) of a program that caught its errors once its store went away.
  - `limit.kind` of a run held to "a larger pool will not help" is `concurrency` again (a larger pool offered) once a
    quarter more at once is faster by a tenth; a run of another number of requests than the run before's (by more
    than a tenth) is not judged the store's limit by its time.
  - `limit.parts`: an SDK's wait between the attempts of one call (backoff after a 503 or a 500) is `throttledMs` or
    `failedMs`, not `programMs`; a run backing off from SlowDown is `throttled`, not `program`.
  - `replay -e A -e B -f json`: a store that could not be replayed on is in `stores[]` with its `error` (`code`
    `failed`) and no `run`, `comparison`, `latency` or `relies`; 40.0 left it out. Only `endpoint` is always there.
- **42.0**:
  - `run --verdict` and `since.verdict`: a run that leaves fewer objects than the run before, with nothing in their
    place, is `unclear` (5), `since.change.left.lost` true, never `better` or `same`: less work, or output lost. 41.0
    said `better` (0) of a job that wrote 75 of its 100 files.
  - A program's noise band is read from its runs at the speed it now has: a slower run made faster again is `better`,
    where 41.0's band had taken the slow run in and said `same`. Of two earlier runs alone, when one took over twice
    the other.
  - `run --trial` alone also runs `crash` and `two-copies` of a program that writes, and exits 1 when one broke it.
    `[data]` in `sonde.toml` turns either off. `trials[].data` has their figures.
  - Findings: `obs.rmw` is said of one overlap; `obs.hot`, `obs.listed` and `obs.ranges` no longer of what changed
    between the reads, `obs.headget` of HEADs mostly not followed by a read, `obs.deletes` of deletes on a condition.

- **43.0**:
  - `run --verdict` runs the command again, twice at most, where its time alone says better, worse or unclear, and
    judges by the nearest of the times; 42.0 judged one run. `--once` is 42.0's. `since.change.againMs` has the time.
  - Findings: `obs.serial` is no longer said of a loop whose every key is in the object read before it
    (`x-sonde-named-by` on its record).

- **44.0**:
  - Run files are format 3: also what the program's processes used and which line of a Python program ran. 43.0 and
    older refuse them; 44.0 reads 2 and 3.
  - `trials[].standing` may be `unclear`: a trial of the data whose contents could not be compared, or that left only a
    table's commits more. 43.0 said `survived` of the first and `degraded` of the second. `data.untold` counts them.
  - `since.findings[].state` may be `gone`: not found, and the run did other work. 43.0 said `fixed`.
  - Findings: `obs.commits` and `obs.relog` are new; `obs.hot` of 4 keys or more of one folder is one
    finding, `obs.hot|<bucket>/<folder>/`; `obs.small` also counts
    small uploads of one part, and is said from 30 small Parquet, ORC, Avro or Arrow files; a budget of findings (`[check.findings]`) may need them.
- **45.0**:
  - A diagnosis's `savesMs` counts the program's own work beside the requests it saves (`workMs` of it): larger than 44.0's of the
    same run, and nearer what the change saves ([measured](accuracy.md#from-the-problem-to-its-end)).
  - `why.own.computingMs` of a Python or Node.js program is what its hook saw, not its CPU: a process started for a moment
    counted for more than it computed.
  - `run -e demo --latency MS`: that run's times are a store's, so its findings of time alone warn.
- **46.0**:
  - `replay`'s `fit` is always there, and says what was tried, not that the program fits: `untried` is new, for a replay
    with no answer to compare. 45.0 said `fits` of a run none of whose requests could be sent. `tried` says how each upload was framed
    and what was left out. The exit codes are as they were.
  - A replay sends an upload framed as the program framed it; 45.0 sent every one whole, its checksum dropped. A store that takes
    no signed chunks now answers otherwise.
  - `endpoints test --probes`: 13 probes more, of how uploads are framed and what is refused, so a store that passed may differ.
  - The demo store knows one key and checks signatures.
  - `runs trend`: a trend's `figure` may be `total`, the run from start to exit.
  - A diagnosis's `simulated` spans what the program's own work may take on another machine, not two ways of timing its requests
    alone: wider than 45.0's, and it holds what the change saves ([measured](accuracy.md#from-the-problem-to-its-end)).
  - `why.whole` and `why.own` of a Java program say what its hook saw, no longer its CPU.
- **47.0**:
  - No release for Macs with an Intel processor: `sonde-macos-x86_64.tar.gz` is gone, 46.2.0 is the last with it. The Action
    stays at `@v46` on an Intel macOS runner.
  - Findings: `obs.latekeys`, `obs.leftover`, `obs.metalost`, `obs.coldsmall` and `obs.piecemeal` are new, and `check` fails on the first
    three until each is fixed; `obs.small`, `obs.rmw`, `obs.rangeagain` and `obs.nearranges` are said of fewer runs. A budget of findings
    (`[check.findings]`) may need them.
  - A trial's `missed` of a late object: one a later listing went on from past.
- **48.0**:
  - `run --trial` alone also runs `denied` of a program that writes: more runs, and exit 1 for a program that goes on after a
    request refused for good and ends well without its clean run's data. 47.0 said nothing of it. `--trial=…` names what to run;
    `denied = false` under `[data]` leaves it out.
  - A trial's `standing` may be `leftovers`: objects more that the program never reads itself. 47.0 said `degraded` of them.
  - The demo store keeps object tags, says a time to the second as S3 does, and answers 501 to what it does not hold of an object
    (`?acl`, `?retention`…): 47.0 took such a request for one of the object itself.
  - Findings: `obs.clockkeys`, `obs.nameorder`, `obs.raced`, `obs.passedover`, `obs.movedfirst`, `obs.overlap`,
    `obs.laterlook`, `obs.deletednewer`, `obs.untyped` and `obs.cachedlong` are new, and `check` fails on each until it is fixed;
    `obs.tagged` is new, a saving; `obs.connections` is also said of one line's requests.
- **49.0**:
  - Findings: `obs.neverread`, `obs.unusednames` and `obs.readagain` are new warnings, and `check` fails on the first until it is fixed.
  - A run keeps what its listings named (keys, times, sizes; 100,000 a run): a larger file, and more in it to
    [hide before it is shared](security.md). `share` and `report` hide keys there as elsewhere.
  - Premises (`why.premises`, `show --by premise`) are no findings: `check` does not fail on them.
- **50.0**:
  - Findings: `obs.nameinuse`, `obs.staleround`, `obs.ownoutput`, `obs.misspelt`, `obs.deletedinuse`, `obs.tagslost`, `obs.renewed`,
    `obs.notstored`, `obs.partlost`, `obs.emptied`, `obs.sweptunread`, `obs.offsetlost`, `obs.abortedinuse`, `obs.classlost`,
    `obs.metaignored`, `obs.mirrored`, `obs.stoppedatgap` and `obs.elsewhere` are new warnings, and `check` fails on each
    until it is fixed; `obs.storedasked` is information.
  - A trial's `standing` may be `told`: `denied` left data missing and the program exited 0, but printed of it. 49.0 said `broke`,
    and `run --trial` and `check` failed; they do not for `told`. `data.told` counts them.
  - `findings[].seen` and `needs` say whether a fault happened in the run or needs something more to; `why.lineage`,
    `show --by lineage`, `sonde review` and `show`'s `review` are new. What a review claims is an agent's, and only its
    standing and facts are held to the recording: the words of a claim are display text.
- **51.0**:
  - A run made by `sonde run` keeps what the program printed, its [secrets](security.md#secrets) masked: a larger file, and more in it
    to look at before it is given on. `--no-output`, or `[record] output = false`, keeps none, as 50.0 did.
  - A page made by `share` holds the program's output and what an agent said of the run (`--redact` leaves out both).
  - `review`: `claims[].shown`, `again` and `since` are new. An agent is asked once more where a fact of its answer does not hold.
  - Findings: `obs.small`, `obs.rmw`, `obs.deletedinuse`, `obs.sweptunread`, `obs.serial` and `obs.ranges` are said of fewer runs.
    A budget of findings that counts them passes as before.
- **51.1**: `review.since.measured` is new. The text of `show` and `run` says the findings before the time; text is not a contract, `-f json` is.
- **52.0**:
  - What requests waited for the program (its body, its taking of the answer) is the program's: in `limit.parts`, `tail` and
    `since.change.limit`, `programMs` holds it and `firstByteMs` and `transferMs` do not (`programInMs`: how much of it was in requests).
    `limit.kind` is `program` for more runs. A recording made before 52.0 does not tell them apart, and reads as it did.
  - `obs.copied` is said of fewer runs: of objects that hold the same by chance, no more. `elsewhere` is new.
  - `-o` into a folder that is not there exits 64; it exited 70.
- **53.0**:
  - A request's latency, and the waiting, are the store's time wherever sonde says them: the time a request waited for the program (its
    body, its taking of the answer) is in neither. In 52.0 the time's parts said so, and the tables, percentiles, `--since`, `runs`,
    `compare` and `check` did not. `waitingMs`, `waitedMs`, `share`, `p50Ms`…`maxMs`, `slowMs` and `tail.ms` are less for a program that is
    slow to send or to take; `programMs` beside them says what is left out, and `waiting.inFlightMs` is what `waitingMs` was.
  - **`max-waiting` holds the waiting for the store**: a limit set for an older version is met with more room. The same limit and a baseline
    recorded before 52.0 compare the store and the program's part with the store alone: record the baseline again.
  - A request's own record (`latencyMs`, in a recording and with `--requests`) is its whole time, as it was, `sendingMs` and `takingMs` in it.
- **54.0**:
  - `obs.orphans` is told only of files no commit took in while the run lasted. A file written long before its commit, or by a table format
    sonde had no name for, was among them; a run that had the finding may have it no more.
  - A finding can be said without advice: of what an engine or a library does inside itself, with `mend.who` `library`. It has no `fix`, and
    no saving, alone or in a total.
  - `premises`: of a table's own files nothing is said one by one; `oneWriter`, new, is said of the table, once, where nothing keeps two
    writers apart.
  - `why.publishing` is there for a run that committed to a table, with `tables`; those tables' files are no longer among its `steps`.
  - `format` can be `Icechunk` or `DuckLake`; steps on them were of no format.
- **55.0**:
  - `format` can be `restic`, `kopia`, `Litestream`, `ClickHouse`, `DVC` or `MLflow`; their requests were steps of no format, or none.
  - Findings of what such a tool does inside itself have `mend.who` `library` (or `setting`, where it has one), no `fix` and no saving; their
    `level` is `info`. `premises` says nothing of their own files.
  - `savesMs`, and every time after a fix, never takes from the time before a run's first request or after its last: they are less for a program
    that works long before or after its requests.
  - A trial whose run names what it writes anew (by chance, or by content) and so cannot be compared is `unclear`, where it was `broke`.
  - Where a request came from a program of another runtime than the line that seemed to send it, the line is `(not named: <client>)`.
- **56.0**:
  - Findings: `obs.failed` is a new warning that `check` never knows (`notKnown`), and one more given-up request makes a run `worse`, where it was
    the `same`. `obs.slower` is new, of logs.
  - `obs.hot` is no longer said of a program that waits between its looks, and saves less where several processes read, or over more than a minute.
  - Of a log or trace of several services, `limit.why` can be `several` (it named a limit); `savesMs` is 0, and `why` has no `whole`,
    `critical`, `order`, `origins`, `paths` nor `lineage`.
  - Of a log timed to the second, `check` holds no waiting: `show` says it is not known.
  - A caller of an imported log is its role (`…:assumed-role/NAME`), not each session of it.
  - `since.change.senders` is new, of two imports.

A major is released when something here has to break, and not otherwise held back or saved up: what breaks is said
above.

A change to a stable thing updates its documentation and its test in the same commit; a test failing on a change
means the change needs a major.
