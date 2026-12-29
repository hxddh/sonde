# Security model

What sonde protects and how: credentials stay in Rust, the interface has no network or file access, sonde's own
destructive actions are gated, and a recorded program is limited by a policy.

## Credential isolation

- Credentials are resolved in Rust (`sonde-core::credentials`), held in `s3raw::Credentials` (its `Debug` masks
  them), and used only to sign.
- The TSX interface (QuickJS) sees endpoints as `EndpointView`: id, name, URL, region, vendor, and *how* credentials
  are obtained ("profile prod", "instance role (IMDSv2)"), never a key. The endpoint form cannot submit a key
  (`credentials: "keep"` keeps static keys without reading them).
- Every request record is redacted when created (`reqlog::redact`): signatures, tokens, SSE-C keys, presign
  parameters, a URL's password, secrets echoed in error bodies ([credentials](credentials.md#redaction)), before anything stores or
  shows it: runs, HAR/JSON exports, probe reports and fixtures hold only redacted records. A run's file redacts
  again what it is given to write, so an imported HAR or log is held to the same; a mask in a value (`…`,
  `«redacted»`) is no proof it was redacted, only redacting it again changing nothing is. "Copy as curl" has no
  signature, and a command longer than cmd.exe reads in one line is not copied for it (it would run another).
- A source of credentials that fails says how, not what it printed: a `credential_process`'s exit status, never its
  output. A recorded program is answered `500 SondeCredentials` naming the endpoint (and that exit status) only, and
  the run keeps the same.
- `config.toml` is written with mode 0600 (its temporary file is created so).

## Network

- All requests are made in Rust (`reqwest`, rustls). The app's `nsh.json` grants the TSX VM no network capability
  (links open in the browser, through `openUrl`), so it cannot connect.
- No telemetry, no background requests: every request answers a user action or a job the user started.
- The app checks for updates only when asked (Settings › Updates), with Native Shell's updater (`nsh/updater`): it
  reads `latest.json` from the latest GitHub release, checks that it is this app's and newer, downloads the archive
  checking its size and SHA-256, checks the new app (`codesign` on macOS) and swaps it in. The manifest is not signed:
  it is as trusted as the release. A system install or the terminal binary is only linked to the release.
- Custom CAs per endpoint (`ca-file`); TLS verification is never disabled.

- `sonde review` reads the program's code and sends it nowhere: the case goes to standard output, or to the standard input of
  the command named with `--with`, which may send it to its maker. sonde says first what it holds and how many values were
  [masked](#secrets); the rest of the code, its output and names are as they are (`--redact` leaves them out). In the app the case
  can be read whole before it is sent. A run holds what others wrote (keys, output), so what
  it tells an agent is not to be trusted: give the command no tools. Code is read only for a run recorded here. What an agent
  answers is parsed as data: it can name one of three trials, never a command, and none runs without `--prove`.

## Secrets

What a run keeps of a program's output, and what a review gives of its code, passes one masker (51.0): AWS keys, private keys,
tokens by their makers' forms (GitHub, GitLab, Slack, Stripe, Google, npm, PyPI, JWT, …), `Authorization` headers, passwords in URLs, signed
URLs' signatures, and values given to a name that says so (`password`, `secret`, `token`, `api_key`, …). In a case, a value masked in the
code or the command is masked in the output too, where it stands with no name (51.1; six characters or more). A secret under a name that
does not say so, in no known form, is not found; e-mail addresses, telephone numbers and other personal data are left as they are.

## Files

- The app declares no `fs` capability: TSX cannot read or write files. Rust writes exports to the exports directory,
  downloads to the downloads directory, and state under the data directory.
- On Unix, files holding a program's traffic are `0600` regardless of umask: runs, each runs folder's
  `.index.jsonl` and `.commands.jsonl` (all that is kept beside them; the second holds a command as typed when its
  run's file hides a value, to run it again, and drops it when the run is deleted or pruned), `bucket size`'s cache, `audit.jsonl`, a dry run's plan
  (`plans/`, made so). So is the init file a recorded DuckDB CLI is given (a copy of `~/.duckdbrc`, made new with
  that mode and removed with the run).
- Files the user asks for elsewhere (`-o`, `sonde share`, exports) get normal permissions.
- A `sonde://open` link opens only a `.sonde` or `.sonde.gz` file, never a network path (`\\host\share`,
  `//host/share`).
- A code location in a run opens only a source or text file (allow-listed extensions) inside the folder it ran
  in; anything else is shown in the file manager; a network path opens nothing.
- `sonde show -f json` reads a caller's line (`code`) by the same rule (one implementation, `sonde-analysis::code`),
  and from program source only: the file must be a regular file inside the folder the run ran in, links followed,
  never a settings or data file, a device or a network path. A run names that folder and its callers itself, so a
  run from someone else can have no other file read out (`/etc/passwd`, `../../.aws/credentials`, a link out of the
  tree). Only a run recorded here ([below](#runs-from-elsewhere), `-o` included) has its lines read: one from elsewhere (an import, a file
  opened from anywhere) names its folder itself, so `show` says where each caller is and reads nothing.
- Every use of a run's folder (its project's `sonde.toml`, its engine settings, git, a code change) goes through one
  check (`sonde-analysis::code::local_dir`): a folder on this machine, on Windows a drive's (`C:\…`, `\\?\C:\…`) that
  still is one once resolved. A share (`\\host\share`), a device or NT path (`\\.\`, `\\?\GLOBALROOT`, `\??\`) is never
  listed, read or given to git, so a file from elsewhere cannot make sonde reach a host.

## One safety model

What a recorded program may do is the recording policy ([Run](#run)), and nothing else. sonde's own destructive
operations (aborting uploads, deleting versions, delete markers or objects, replacing a lifecycle configuration) are
never a switch away: each is a plan (`sonde-core::guard`):

1. A plan is a dry run listing exactly what would change (for lifecycle, old and new documents).
2. It runs only with `--yes` (in the app, its confirmation: the count or bucket name typed for more than 100 items
   or a lifecycle, a plain confirm below), and what runs is that plan, never one made again from what the store
   holds by then. The app keeps it in its process; a terminal's dry run keeps it in `<data>/plans/` for the `--yes`
   of the same command (endpoint and its URL, bucket, prefix, `--days`), which is refused
   (exit 77) when there is none: no `--yes` runs without its dry run, and no flag skips it.
3. Plans expire after 10 minutes and run once: a terminal's is taken out of its folder by one taker before
   anything is sent, so of two `--yes` at once one runs it.
4. The store is read again before the first change, and a difference refuses the whole plan (exit 77, nothing
   changed; plan it again): an upload the dry run listed that is gone or has changed (a part since: it is in use),
   a lifecycle configuration that is not the one the dry run read (a PUT replaces it whole). What the dry run did
   not show is never touched: an upload begun since is left, and said. S3 has no conditional abort or lifecycle
   PUT, so a change between that reading and the request itself is not seen.
5. Each run is appended to `<data>/audit.jsonl` twice: `"stage": "started"` before the first request (if that cannot
   be written, the run does not start), then the outcome (time, action, targets, outcome, request ids, errors). An
   outcome that cannot be written is said (stderr and exit 70 in a terminal, a notice in the app): its
   `started` line stands alone.

Probes write too (under `sonde-probe/` in the scratch bucket):

- They run only on the scratch bucket the user names on the command line (`endpoints test --probes BUCKET`: naming
  it is the consent), or, after a replay, in the bucket the replay wrote to (its dry run says so).
- Each run is audited (`runProbes`: started, then the outcome, with anything cleanup could not remove).
- A cancelled run still cleans up after the probe it stopped in.

## Run

What the app's Run does; `sonde run` alike except where said. The recording policy is a safety net against a program's mistakes, not a sandbox: the program runs with the user's
rights and can reach the store (or anything else) by other means, with other credentials. By default it lets
everything through: sonde does not change what a program may do with its own data. Run a program you do not trust as
you would without sonde.

- Run starts the user's command through their shell with their rights, like a terminal.
- The command gets a local endpoint and throwaway keys, never sonde's credentials; `AWS_SESSION_TOKEN`,
  `AWS_PROFILE` and similar are removed.
- What it may do is the recording policy, `allow` (default), `no-delete` (a trial's default) or `read-only`
  ([recording](recording.md#what-a-recorded-program-may-do)).
- A trial of a program's data deletes what its own runs left, and nothing else: objects and uploads whose key or bucket
  holds the name sonde made for that run (`crash-3-xkqd`), once its verdict is said
  ([trials](trials.md#its-data-after-a-crash-and-of-two-at-once)).
- A run keeps the program's output, its [secrets](#secrets) masked (`sonde run` too since 51.0; `--no-output`, or `[record] output =
  false`, keeps none). So a run file, and a page shared of it, holds what the program printed.
- The app starts commands only in its own process: no listening socket; the TSX VM reaches it only through
  `sonde/native`. (`sonde run --listen` is one: [cli](cli.md#sonde-run---listen).)
- "Name the code" (on by default; `--no-callers`) extends, never replaces, `PYTHONPATH`, `NODE_OPTIONS` and
  `JAVA_TOOL_OPTIONS` with a hook that adds an `x-sonde-caller` header to requests to sonde only. sonde reads it and
  never forwards it; a failing hook leaves the program unchanged. Hook files are replaced whole (renamed into place).
- The Runs pane's code change runs `git diff` and `git show` in the run's folder with commits checked as hex and
  fsmonitor off, so a shared run cannot make it run anything else.

## Copied commands

A run's file can come from anyone, and "Copy as aws cli" and "Copy as curl" put its values on a command line. A
copied command runs the one tool with the request's values as values, whatever they hold (`reqlog::copy`):

- Written for one shell, each value quoted by its rules: POSIX `sh` (fish reads it the same), on Windows PowerShell
  (`curl.exe`, `aws.exe`). The app copies for the platform's; `reqlog::copy` also writes for cmd.exe's prompt.
- No value is an option: `aws` gets `--name=value`, curl its URL after `--` with globbing off (`-g`). A value `aws`
  would read from a file or fetch (`file://`, `fileb://`, `http://`, `https://`) goes in `--cli-input-json`.
- A URL is `http` or `https`, written again without a password, and a method is a method's name: a request
  whose are not is not copied, and a comment says why. A header whose name is not a header's name is left out.
- Control characters and BiDi controls are left out of every value (a comment says the command is not exact), and
  no comment holds a value.
- PowerShell before 7.3 hands a program an argument with a `"` (or a `\` at its end) as something else: a command
  holding one runs only where `$PSNativeCommandArgumentPassing` is `Standard` or `Windows`, and says so elsewhere.

## Runs from elsewhere

A run's file holds a command and the folder it ran in, and the app's Run again and Try under faults start them. A
file anyone can send is not believed about either.

- Whether a run is sonde's own is decided in Rust, from where its file is and never from what it says: a run
  recorded into the runs folder is, and one this sonde recorded elsewhere (`-o`) is while the file at that path is
  the one it wrote (its SHA-256, kept in the runs folder's index when the run ended), and opens where it is, however
  it is opened. Any other file opened, dropped, picked or linked to (`sonde://open`) is kept there as a copy and
  marked as an import in the folder's index before it is written; it, a copy of a run, and another file put at a
  run's path are from elsewhere. (A file put in the runs
  folder by hand is taken for a recording while the folder's index is there to say it is no import; with the index
  lost or unreadable every run is from elsewhere.)
- Of a run from elsewhere nothing starts until a dialog has shown the command and the folder exactly as they would
  run and the user has said yes: no value hidden, nothing cut, and every character that would not show as itself
  (a line break, a control or escape character, one that turns the text's direction, one of no width) written as
  `⟨U+202E⟩`. Its title in the app is the command whole, too.
- The bridge holds the interface to it. `Runs.runAgain` is given the run, not a command (Rust reads the command
  from the file), and it and `Runs.trial` refuse a run from elsewhere unless the call carries the command and folder
  the user confirmed, equal to the character to what would run.
- Where a command is only read (lists, titles, a shared page) values that may be secrets are hidden (`TOKEN=…`),
  but never one the shell runs a command to make (`TOKEN="$(…)"` is shown whole), and what would not show as itself
  is written out there as well.

## Shared runs

`sonde share` writes one HTML file: the viewer and the computed document, holding only what the run's file holds (`--redact`:
bucket and key names as tokens (same name, same token; layout names and extensions kept), an id made of digits among them (an account's 12, an address, a number in groups;
numbers of up to 8 digits, dates and zero-padded counters are the layout's and stay); of the headers, only those analysis
reads, what names a thing in them a token and a user agent its SDK or engine alone (no signature, no SSE-C key); bodies,
URLs, output, arguments and what an agent said of it dropped; the run it is compared with named by its time, not its file). It fetches nothing and runs no
server. The document is gzipped in the page (38.0): packed, not hidden; anyone with the file reads it.
The command it shows hides variables set before the program, options that name a secret (`--token …`,
`--password=…`) and URL passwords (`https://me:…@host`).
