# Superseded decisions

Decisions a later one replaced, moved from [decisions.md](../dev/decisions.md) (which keeps those in force), in their
order.

| # | Decision | Options | Choice and reason | Superseded by |
|---|---|---|---|---|
| D-002 | Native Shell version | crates.io 0.4.0; a git commit | **`longbridge/nsh` tag `v0.5.0`, commit `f4d68f7`**, pinned by full hash in `Cargo.toml` (`rev`) and CI (`NSH_REV`): the CLI must match the crates it links. | D-207 |
| D-011 | Plugin views in the macOS app | a custom AppKit host; degrade | **Degrade**: views opened in `sonde tui`. | D-031 |
| D-012 | Plugin capability policy | trust the package; check | **Check at install and on open**: only `sonde.read.*`. | D-031 |
| D-030 | Navigation | nine sections; a few places and a palette | **Four places and a command palette** (⌘K, `:` in the terminal). | D-040 |
| D-044 | Compatibility | a Buckets tab; from the endpoints | **Its own window, from the endpoints**: it runs on several endpoints for minutes. | D-187 |
| D-062 | What a program is | a given name; the command | **The command, spaces collapsed** (named later: D-110): nothing to set up. Baselines in `baselines.json`. | D-110, then D-199 |
| D-076 | Activity's requests | an inspector; a session | **Both**: an inspector, and "Open as a session". | D-190 |
| D-082 | Production from logs | a daemon; `watch --logs` | **`sonde watch --logs`**: each pass a run with a baseline and `check`. | D-169 |
| D-091 | The Time pane | charts stacked; a board | **A board** under one timeline: nine stacked sections were a scroll, not a view. | D-186 |
| D-110 | A program's identity | the command line; a name | **`[program] name` or `--name`, else the command**: no existing baseline is lost. | D-199 |
| D-115 | Which answers owe a retry | each its own list; one | **One function** (`status_owes_retry`: 408, 429, 500, 502, 503, 504); 501 owes none. | D-126 |
| D-140 | Session format version | 2; 1 | **1**, with an optional `sonde` field; a newer format is refused by name. | D-200 |
| D-155 | Timed tests | every push; nightly | **Nightly**; a missed memory budget runs once more. | D-205 |
| D-168 | A folded command | remove; alias for one version | **An alias for 18.0** that says its new form; gone in 19.0. | D-192 |
| D-193 | A finding across runs | its text; a normalised identity | **A normalised identity** (numbers, ids and dates stripped from keys and paths), so a fix is seen as one. | D-198 |
| D-195 | CI | every OS each change; Linux, others nightly | **Linux per change, macOS/Windows/Intel nightly and at release**; the release reuses CI's builds. | D-203 |
| D-197 | Breaking in 20.0 | announce in 19.x; break now | **Break now**, by the owner's decision; 20.0 reads format 1; the announcement rule holds from 20.0. | D-206 |
| D-004 | HTTP | `reqwest` + rustls; hyper | **reqwest, rustls, native roots**: per-endpoint CAs, no OpenSSL. Redirects are not followed: a 301/307 is a finding. | *(22.0)*
| D-008 | Destructive confirmation | a checkbox; typed text | **Typed text** (the item count, or the bucket name); plans expire in 10 minutes and run once. | *(22.0)*
| D-133 | How no-delete keeps objects | a HEAD before each write; `If-None-Match: *` | **`If-None-Match: *` on PutObject and CompleteMultipartUpload**, a HEAD for CopyObject: atomic, no extra request. A store that ignores it writes over (said; use read-only). | *(22.0)*
| D-173 | What no-delete lets a program write over | its own run's writes; its earlier runs' writes | **What its earlier runs wrote** (per program and endpoint, `written.json`), and keys under a `{trial}` place: a re-run and a re-trial work. | *(22.0)*
| D-163 | A chart's CSV | clipboard; save dialog; exports folder | **Exports folder**: Native Shell has no save dialog. | *(24.0.1)*
| D-338 | A count's tolerance | exact; relative everywhere; relative from a floor | **Exact under 100, a hundredth from there**, one rule for the fix loop and `[check.findings]`. | D-501 |
| D-456 | A run's time | first request to last; the program's | **The program's** (`programStart`, `programMs`, written as the run is closed): `runs`, trials, `show` and the run before use it when both have it; the span is named as such where it is all there is; one wording, "waiting on the store". | D-500 |
| D-486 | UI tests on macOS and Windows | none; a gate; information | **Information** (D-482): on main and on a PR that changes the app. | D-516 |
| D-227 | HTTP | reqwest 0.12, native roots; 0.13 | **reqwest 0.13, rustls with ring; the operating system verifies**; `--ca-file` adds roots. Supersedes D-004. | D-549 |
| D-015 | Woodpecker sample | a running Woodpecker; its codec | **Its own codec** (`tools/gen-woodpecker`, commit 3a8ce69): running it needs etcd and MinIO. | D-579 |
| D-016 | lakeFS commits | parse KV dumps; trees only | **Trees only**: commits live in lakeFS's KV store, not the bucket; the UI says so. | D-579 |
| D-017 | Closed formats | heuristics; cadence only | **Cadence only** (turbopuffer, WarpStream): their formats are not published. | D-579 |
| D-341 | Iceberg v3 and old SlateDB checkpoints | read as v2, the newest manifests only; read what is referenced | **Read what is referenced**: a Puffin file once, its vectors' rows off the live records, statistics files not orphans (the sample built in the test: pyiceberg 0.9.1 writes no v3); a checkpoint's manifest read though older than the newest 500, orphans said unknown when it cannot be. | D-579 |
| D-407 | What a table, a manifest or a folder from a bucket may make of itself | read as it says; bounded where its format bounds it | **Bounded by the format**: a Snappy block may say at most 32× its size (Snappy makes ~21×), a table's index names its data blocks in order and none twice, a table makes at most 64× its size in entries (and 256 MiB), a FlatBuffers decode reads out at most 8× its buffer (offsets shared as a DAG: 1.4 KiB read as 27,556 SSTs), a folder is never walked into from inside itself (`a -> .`), two links to one folder elsewhere each listed. Real tables and manifests are far inside; each refusal is the decoder's error, as any corrupt file's. | D-579 |
| D-325 | A trial whose runs share a place | warn; refuse; confine every trial | **Refused after the clean run (exit 77) unless `--same-place`**: the clean run is where writes are first known, and no faulted run precedes the check. A program whose every write names `clean` is taken to read `SONDE_TRIAL`, and each faulted run is then held to keys naming it: evidence from one run, enforced in the others. The demo store is exempt. | D-580 |
| D-403 | `--same-place` of a trial, recorded again | a header field; derived from the plan | **Derived**: whether a trial's runs shared a place is the plan's (`shares_place`), so `verify` and the "after a change" line add it with the faults; nothing new is kept in a run. | D-580 |
| D-539 | Budget flags and `--baseline` with `--init` | write them into the file; refuse them | **Refused (64)**: the file is made from the run; a limit written from a flag would be one more way to say what the file says, and `--init` is followed by editing it. `--tolerance` stays, as the room it writes. | D-582 |
| D-064 | Prefix rates | documented; measured | **S3's 5,500 reads / 3,500 writes per second per prefix**: a finding at half, a warning past 80% or throttled; the finding names its figure. | D-585 |
| D-548 | The desktop tours' build cache | saved by a green first part; saved by ui-desktops, kept on failure | **ui-desktops saves it, as ui does on Linux, and a failed job still saves** (`cache-on-failure`); the tours read it and run up to 60 minutes: Windows' first part was cut off at 30 every night, so nothing was saved and each tour built cold. | D-612 |
