# sonde

**Is your data right after a crash?** sonde kills your program just after a write to S3, runs it again, and holds what
is left against a clean run. It does the same with two copies at once, and with a store that throttles, loses answers
or cuts downloads. No change to the program, no account needed to try:

```console
$ sonde run -e demo --trial -- python orders.py
  degraded  crash          killed after each of its 2 writes and run again: not as its clean run after 2
· degraded under crash: … 1 object more (demo/orders-{trial}/day={v}/{uuid}.json)
    at orders.py:4 <module>
    fix: name each output for its input, not by a UUID or the time, so that a run started again writes over it; …
```

And it says **what your software does to S3**: a local endpoint records each request, and reads them as operations (an
Iceberg commit, a multipart upload) with what is slow or costly, the line of code that sent it, and the fix.

It is held to be right itself: [its answers](docs/accuracy.md) on programs whose mistakes are known, and on jobs of
Delta, Iceberg, Lance, dlt, DuckDB, Polars and others, are published with every version.

![A run's plan: its first diagnosis chosen, and in the inspector the line of code that sent the requests, the change for the program's SDK, and Apply and run again](docs/images/fix.png)

## What it does

| | |
|---|---|
| **Try the data, and faults** | `--trial` kills the program after a write and runs it again, runs two at once, and holds the data left against a clean run's; then sonde answers 503s, lost answers, cut downloads, clock skew, stale listings… and says whether it **survived**, **degraded** or **broke**, and what to change. What did not survive is a finding, fixed once it does. From the app too ([trials](docs/trials.md)). |
| **Record** | `sonde run -- <command>` records every S3 request the program makes. |
| **Read** | Requests become operations: multipart uploads, retries, listings, the commits of Iceberg, Delta, Hudi, Paimon, SlateDB and Lance. A table per operation (count, errors, p50/p95/p99) and charts over time. |
| **Find and fix** | Hot keys, small files, deletes one at a time, writes back with no `If-Match`, a missing key polled, HEAD before GET, throttling, orphaned files, rename-based commits, requests one after another, a checksum a store refuses — each with what fixing it saves, a fix for your SDK and the line that sent it. Run again: the run's time against its own noise, and each finding **fixed** (with the requests saved and the time predicted), **less**, **more** or **new**. |
| **Gate CI** | `sonde check` fails a job over its budget or its baseline; the GitHub Action (`hxddh/sonde@v43`) keeps one PR comment with what changed and a link to the report ([ci](docs/ci.md)). |
| **Why slow, why costly** | `show --by kind\|prefix\|size\|caller\|key` splits the table and says where the slow and costly requests are. |
| **Compare and replay** | `show --since` another run, or `replay` a run on another store to see where answers differ. |
| **Import** | S3 access logs, CloudTrail, HAR files and OpenTelemetry traces read the same way. |
| **Look at stores** | Browse buckets (in the app), find incomplete uploads, run 54 compatibility probes on an endpoint (`endpoints test --probes`). Each on a built-in store too, no account needed: `-e demo`. |

A desktop app (macOS on Apple silicon, Linux, Windows), in English and Chinese, and a CLI, in English.

| | |
|---|---|
| ![A run's Operations: its figures, the strip of its time, what stands out, operations](docs/images/run-view.png) | ![A trial on the run's History: a row per fault, how the program stood under it](docs/images/trial.png) |
| ![Time: one timeline, each chart in its frame](docs/images/time.png) | ![Buckets: objects and their details](docs/images/store.png) |
| ![A run's Output: the program's output beside its S3 requests, as operations](docs/images/run.png) | ![Compare: a program's run beside the one before, what changed and by how much](docs/images/compare.png) |

## Where it helps

- **Before production**: is the data right when a job is killed and started again, or runs twice? Does it retry, back off and
  finish its commits when the store fails?
- **Building on S3**: what a lake engine or SDK really sends, and why it is slow or costly.
- **In CI**: catch a change that doubles requests or latency before it ships.
- **Choosing a store**: how another store answers your traffic, against AWS's behaviour (CI runs the probes and replays against RustFS and Ceph).
- **After an incident**: read production access logs as operations.

## How it works

```
program ──(AWS_ENDPOINT_URL, a key of sonde's)──▶ sonde on 127.0.0.1 ──(your real credentials)──▶ S3
                                                        │
                                                        └─▶ the run's file (.sonde): one line per request
```

- sonde starts an endpoint on loopback and runs the program with `AWS_ENDPOINT_URL` and a key made for that run.
  It checks the program's signature, signs again with your real credentials and forwards the request. The real
  credentials never reach the program.
- A run keeps each request's method, key, headers, status, timing and size — never object data.
- Analysis is in Rust and reads a run as a stream. In a trial, sonde answers chosen requests itself.
- The program needs an S3 client that honours `AWS_ENDPOINT_URL` (current AWS SDKs and CLI do; Spark, Flink and
  containers are configured by sonde; others are said when nothing reaches sonde,
  [recording](docs/recording.md#what-the-program-is-given)). The app is built on
  [Native Shell](https://github.com/longbridge/nsh).

More: [architecture](docs/dev/architecture.md), [security](docs/security.md).

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/hxddh/sonde/main/install.sh | sh   # Linux, macOS
```

Or download from [Releases](https://github.com/hxddh/sonde/releases): terminal binaries for Linux, macOS and
Windows; the app as `.dmg` (Apple silicon), a Linux tarball (GTK 4) and a Windows zip. Checksums in `SHA256SUMS`.
One binary, needing only the C library (on Linux glibc 2.35+; on musl or older glibc, the static x86_64 build, which
`install.sh` picks).

## Use

```sh
sonde run --demo                        # the tour: a finding, its line of code, its fix, the fix measured
sonde run -- python etl.py              # your program's requests, sent on with your AWS credentials (a terminal;
                                        # from a script, name the store: --url URL, -e NAME); run it again
                                        # after a change: what is fixed, and what it saved
sonde run --trial -- python etl.py 's3://scratch/{trial}/'   # the same under faults
sonde check --init && sonde check       # a budget for CI
sonde bucket uploads -e demo -b demo    # a store's incomplete uploads, here the built-in one's
```

No account: `-e demo` on any command uses a built-in store that answers as S3 does. Another store: `sonde endpoints add ID URL`, or `--url URL` for
one run.

Every command, its formats and exit codes: [docs/cli.md](docs/cli.md).

For a coding agent: `sonde run -e demo -o r.sonde -- <command>`, then `sonde show r.sonde -f json`; make every
member's fix of `diagnoses[0]` at its `at[]`, then run its `verify` ([docs/agents.md](docs/agents.md); a skill file:
[.agents/skills/sonde/SKILL.md](.agents/skills/sonde/SKILL.md)).

## Good to know

- **What a recorded program may do**: everything it would do without sonde. A trial records under `no-delete` (no
  deletes but of what it made, no aborts, lifecycle or bucket policy changes, no suspending versioning); `--policy`
  chooses ([recording](docs/recording.md#what-a-recorded-program-may-do)). A safety net, not a sandbox: the program
  runs with your rights ([security](docs/security.md#run)).
- **A trial runs the program again**, once per scenario: point it at scratch paths with `{trial}` in a key, or
  every run writes over the last ([trials](docs/trials.md)).
- sonde's own destructive actions (aborting uploads, deleting versions) are each a dry run, then `--yes`, and are
  written to an audit log.
- Not supported yet: S3 Express One Zone (refused with a reason), SigV4a, HTTP/2 to the endpoint.
- Memory grows with a run's requests ([what a million cost](docs/dev/performance.md#large-runs)).
- No telemetry. Credentials stay in sonde, and every record is redacted of secrets; `share --redact` also hides
  bucket and key names.
- What is stable between versions — run files, JSON outputs, `sonde.toml` and `config.toml` ([configuration](docs/configuration.md)), flags, exit codes — is in
  [docs/contract.md](docs/contract.md).

## Documentation

[CLI](docs/cli.md) · [For coding agents](docs/agents.md) · [CI](docs/ci.md) · [How often it is right](docs/accuracy.md) · [Recording](docs/recording.md) · [Trials](docs/trials.md) · [Configuration](docs/configuration.md) ·
[Credentials](docs/credentials.md) · [Security](docs/security.md) · [Contract](docs/contract.md) ·
[Probes](docs/probes.md) · [Changelog](CHANGELOG.md)

To build, test or release sonde: [CONTRIBUTING.md](CONTRIBUTING.md), and for contributors [docs/dev](docs/dev)
([run format](docs/dev/run-format.md), [architecture](docs/dev/architecture.md),
[performance](docs/dev/performance.md), [packaging](docs/dev/packaging.md), [decisions](docs/dev/decisions.md)).

Apache-2.0.
