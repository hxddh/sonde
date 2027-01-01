# Recording

The program talks to a local endpoint with keys made for the run; sonde checks them, re-signs with the real
credentials, forwards the request, streams the answer back and appends a record to the run's file. The real
credentials never reach the program.

```sh
sonde run -- python etl.py                  # record a command
sonde run --policy no-delete -- ./job      # refuse its deletes
sonde run --listen                          # a standing endpoint (127.0.0.1:9000) for a program started elsewhere
```

The endpoint is `-e <id>`, `--url <url>`, or the only one configured; credentials as for every command
([credentials](credentials.md)).

**In the app**, Runs' command bar (⌘N, or Runs pressed again) does the same: a command, an endpoint (the folder
behind its `⋯`), Return. It runs through your shell in a pseudo-terminal (ConPTY on Windows). Its run is the newest
in the list, on its Output tab, its terminal beside its operations. Stop ends it; a notification says how.

- Choosing an operation highlights the lines printed about then, and back.
- With a folder chosen and the field empty, the bar proposes what the folder runs: a Makefile's targets,
  `package.json`'s scripts, `pyproject.toml`'s entry points, Python programs (`spark-submit` for a Spark job),
  `go run .`, `cargo run`.

## What the program prints

Kept in the run with its arrival times (`{"log": …}`), by `sonde run` too since 51.0: escape codes removed, `\r`-redrawn lines at
their last state, [what reads as a secret](security.md#secrets) masked. `--no-output`, or `[record] output = false`, keeps none.
The program's own output is untouched: a terminal stays a terminal, a pipe a pipe.

## What the program is given

| Variable | Value |
|---|---|
| `AWS_ENDPOINT_URL`, `AWS_ENDPOINT_URL_S3`, `S3_ENDPOINT_URL` | `http://127.0.0.1:<port>` |
| `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY` | made for this recording (`SONDE…` / 64 hex digits) |
| `AWS_REGION`, `AWS_DEFAULT_REGION` | the endpoint's region (`us-east-1` when none) |
| `AWS_ALLOW_HTTP`, `AWS_S3_FORCE_PATH_STYLE` | `true` |
| `AWS_VIRTUAL_HOSTED_STYLE_REQUEST` | `false` |
| `AWS_EC2_METADATA_DISABLED` | `true` |
| `RCLONE_S3_ENDPOINT`, `RCLONE_S3_ACCESS_KEY_ID`, `RCLONE_S3_SECRET_ACCESS_KEY`, `RCLONE_S3_REGION`, `RCLONE_S3_FORCE_PATH_STYLE`, `RCLONE_S3_ENV_AUTH` | the same, for rclone's S3 remotes (they win over its config file) |

- Removed: `AWS_SESSION_TOKEN`, `AWS_SECURITY_TOKEN`, `AWS_PROFILE`, `AWS_DEFAULT_PROFILE`, `AWS_ROLE_ARN`,
  `AWS_WEB_IDENTITY_TOKEN_FILE`, the container-credential variables.
- Tested in CI (`scripts/sdk-smoke.sh`, against RustFS): boto3, AWS SDKs for JavaScript v3, Go v2, Java v2, the AWS
  CLI (also in its container image, through `run -- docker run`), polars (object_store), and boto3 under `--tls`.
- An error that names a `SONDE…` key came from a store sonde was not in front of: the client did not take the
  endpoint. A client of a Python or Node.js program that sent to another store, or DuckDB in a Python one, is said with its line
  (52.0). When nothing reaches sonde, `run` says how the program's own client takes it, that client first:

| Client | How it reaches sonde |
|---|---|
| AWS CLI v1.29+ / v2.13+, s5cmd (`S3_ENDPOINT_URL`), pandas (s3fs), polars, pyarrow `FileSystem.from_uri`, rclone (`RCLONE_S3_*`, every S3 remote), Spark (below) | by itself |
| the DuckDB CLI | by itself under `sonde run -- duckdb …`: it is given `-init` with `SET s3_*` (after your `~/.duckdbrc`; a command with its own `-init` keeps it) |
| pyarrow `S3FileSystem()` | `S3FileSystem(endpoint_override=os.environ["AWS_ENDPOINT_URL"])` |
| DuckDB in a program | `SET s3_endpoint` to the endpoint's host and port, `s3_url_style='path'`, `s3_use_ssl=false` (read it from `AWS_ENDPOINT_URL` in the program) |
| a container | `sonde run -- docker run …` (or `podman run`) is given `--network host` (unless the command names a network) and `-e NAME` for each variable above, by name only; `--tls`'s certificate is mounted where it is. A network of its own cannot reach 127.0.0.1. Docker Desktop needs host networking turned on |

Production that runs elsewhere (Kubernetes, serverless) is read from its logs: [`sonde import`](#production-traffic-access-logs-cloudtrail-har-traces).

### TLS

`--tls` (or `[record] tls = true`) also serves TLS on the same port (by the first bytes of a connection);
`AWS_ENDPOINT_URL` becomes `https://`, plus:

| Variable | Value |
|---|---|
| `AWS_CA_BUNDLE`, `SSL_CERT_FILE`, `REQUESTS_CA_BUNDLE`, `CURL_CA_BUNDLE` | `<data>/tls/bundle-<hash>.pem` (named by what it holds): system roots, the roots your own `AWS_CA_BUNDLE`, `REQUESTS_CA_BUNDLE`, `CURL_CA_BUNDLE` and `NODE_EXTRA_CA_CERTS` name, and sonde's authority |
| `NODE_EXTRA_CA_CERTS` | `<data>/tls/ca.pem`: sonde's authority alone (the bundle, when you set one of your own) |

The first run makes an authority, issues one certificate (`localhost`, `*.localhost`, `127.0.0.1`, `::1`) and
discards the authority's key. The certificate's key is `tls/key.pem` (0600); both renew after about two years,
by one sonde at a time (`tls/make.lock`). A client that gives object_store options of its own does not read
`AWS_ALLOW_HTTP`, and fails on a plain address with `HTTP error: builder error` (LitData): `--tls` records it. A bundle is never rewritten: runs at once with bundles of their own each keep theirs; one no run used for a week goes. HTTP/1.1 only.

### Spark, Flink, Trino and Hadoop s3a

`sonde run` adds the endpoint to known engines' command lines, before the command's own arguments (which win; sonde
warns when they name another endpoint):

| Command | sonde adds |
|---|---|
| `spark-submit`, `spark-shell`, `pyspark`, `spark-sql`, `sparkR` | `--conf spark.hadoop.fs.s3a.endpoint=http://127.0.0.1:<port>`, `…endpoint.region`, `…path.style.access=true`, `…connection.ssl.enabled=false`, `…aws.credentials.provider=com.amazonaws.auth.EnvironmentVariableCredentialsProvider` |
| `flink run`, `flink run-application` | the same as `-Ds3.endpoint=…`, `-Ds3.path.style.access=true`, … |
| any command | `PYSPARK_SUBMIT_ARGS` with the same `--conf`s, before its value |

Keys never go on a command line. Engines get plain HTTP even with `--tls`. Only a driver on this machine reaches
127.0.0.1 (Spark `local[*]` or client mode, a local Flink cluster).

By hand, with what `sonde run --listen` prints (its address fixes the port; keys are new each time):

- **Spark**: the `spark.hadoop.fs.s3a.*` settings above; `s3://` paths also need
  `spark.hadoop.fs.s3.impl=org.apache.hadoop.fs.s3a.S3AFileSystem`; `fs.s3a.bucket.<name>.endpoint` overrides the
  global one. Iceberg `S3FileIO` reads `AWS_ENDPOINT_URL` (Java SDK 2.21+) and needs
  `spark.sql.catalog.<name>.s3.path-style-access=true`.
- **Hadoop** (`core-site.xml`: Hive, `hadoop fs`, Flink's hadoop file system):

  ```xml
  <property><name>fs.s3a.endpoint</name><value>http://127.0.0.1:9000</value></property>
  <property><name>fs.s3a.path.style.access</name><value>true</value></property>
  <property><name>fs.s3a.connection.ssl.enabled</name><value>false</value></property>
  <property><name>fs.s3a.aws.credentials.provider</name>
            <value>com.amazonaws.auth.EnvironmentVariableCredentialsProvider</value></property>
  ```
- **Flink** (`flink-conf.yaml` / `config.yaml`): `s3.endpoint`, `s3.path.style.access: true`, `s3.access-key`,
  `s3.secret-key` (or the environment).
- **Trino**: the server reads S3, from its catalogs' properties files, which no command line or `-D` reaches; sonde
  cannot write them for it. Said once in the catalog, with Trino's `${ENV:…}`, every `sonde run -- bin/launcher run`
  then goes through sonde (its keys come from the environment, new each run):

  ```properties
  fs.native-s3.enabled=true
  s3.endpoint=${ENV:AWS_ENDPOINT_URL}
  s3.region=${ENV:AWS_REGION}
  s3.path-style-access=true
  ```
  The legacy file system: `hive.s3.endpoint`, `hive.s3.path-style-access=true`, `hive.s3.ssl.enabled=false`.

Findings for s3a: FileOutputCommitter renames out of `_temporary/` (copy plus delete) get a warning with the S3A
committer settings; empty `…/` directory markers are reported with their delete cost.

## Which code sent a request

sonde reads an `x-sonde-caller: file:line function` header (never forwarded), the SDK from the user agent and the
trace from `traceparent`. `sonde run` adds the header before signing (off: `--no-callers`, `[record] name-callers =
false`):

| Language | SDK | How |
|---|---|---|
| Python | boto3 / botocore | a `sitecustomize` first on `PYTHONPATH` (a program's own still runs), importing nothing until botocore is |
| Node.js | AWS SDK for JavaScript v3 | `NODE_OPTIONS=--require …/sonde-caller.cjs`: a middleware on each client, CommonJS or ES modules, any Node.js the SDK runs on (no flag but `--require`); not a program bundled into one file |
| Java | AWS SDK for Java 2 | `JAVA_TOOL_OPTIONS=-javaagent:…/sonde-agent.jar`: a global `ExecutionInterceptor`, when the SDK is on the class path (not a Spring Boot jar's loader) |

- It names the program's first own frame and, when the next is the program's own in another file (a wrapper), that
  too: `lib/store.py:4 get < job.py:4 load_conf`. Work handed to a thread pool (boto3's transfer manager) is named by
  the line that handed it.
- `obs.hot`, `obs.serial`, `obs.small`, `obs.deletes` and `obs.headget` name the wrapper's callers first (the lines
  to edit), then the wrapper; others the line that sent the request.
- What the program was doing, and at which line, with no request in flight, is told of Python, Node.js and Java (its main
  thread's stack, looked at every 10 ms, a fiftieth of the time at most). Of any other (Go, Rust), sonde says from its CPU
  whether it computed or waited, not at which line, nor for what.
- A Java frame's file is looked for under the run's folder and build sources (`src/main/java`, `src/main/kotlin`, …).
- The Java hook's sources: `hooks/java` (`build.sh`). Other SDKs can send the header themselves. Hooks are written
  whole and only when changed, so runs at once never load half of one.

## How a request is handled

1. Bucket and key from the path (`/bucket/key`), each `%XX` its byte (`a%2Fb` is the key `a/b`; bytes that are not
   UTF-8 are recorded as `%XX`); the query decoded as is (`+` stays).
2. Its kind named from method, path and query (`UploadPart`, `ListObjectsV2`, …).
3. It must be for sonde: a loopback Host (`127.0.0.1`, `localhost`, `*.localhost`, `::1`) unless `--allow-remote`,
   and a SigV4 (header or presigned) or SigV2 signature with this recording's keys, over header values in UTF-8
   (`x-amz-meta-name: café`, as sent). Else `403 SignatureDoesNotMatch`, recorded as refused, never forwarded.
4. The [policy](#what-a-recorded-program-may-do) may refuse it: `403 AccessDenied` naming the policy, recorded as
   refused. A path starting `//`, or a bucket `.` or `..`, gets `400 InvalidURI`.
5. The key goes on as the program wrote it, byte for byte, path-style or virtual-hosted: an encoded slash
   (`a%2Fb`), `%25`, `+`, bytes that are not UTF-8 (`%FF`), empty segments (`a//b`), `.` and `..` segments (`a/../b`,
   a key of its own in S3).
6. It is re-signed (SigV4) for the real endpoint, over the path as a store reads it (decoded, then encoded once), in
   the bucket's region. A redirect naming another region (`x-amz-bucket-region`, as AWS answers for a bucket
   elsewhere) is kept for the bucket: a request with no body is sent again signed for it (to that region's host, on
   AWS), and the bucket's next requests are signed for it.
7. Bodies stream through. Signed `aws-chunked` (`STREAMING-AWS4-HMAC-SHA256-PAYLOAD[-TRAILER]`) is decoded as it
   arrives and sent unsigned, its trailing checksum in an unsigned `aws-chunked` body. With a trailer sonde does not
   know, or as a control document, it is read whole (up to 1 GiB) and sent with its SHA-256.
   `STREAMING-UNSIGNED-PAYLOAD-TRAILER` goes unchanged. A body without a length is buffered (S3 needs
   `Content-Length`).
8. A body is held to what its headers said. Shorter than `x-amz-decoded-content-length`, cut before its last chunk or
   its `Content-Length`, or the program gone part way: `400 IncompleteBody`. Longer than said, or framing that does
   not read: `400 InvalidRequest`. Stopped for the idle limit (60 s): `400 RequestTimeout`. The store gets the body's
   last bytes only once it has ended as said, so it keeps no object of such an upload; the record says why
   (`transportError`).
9. A presigned URL with the recording's key is re-signed with headers (`x-sonde-note` on the record).
10. The response streams back unchanged; an error body's first 64 KiB is kept on the record.

A record holds the program's headers (signatures redacted), the URL sonde sent to, status, bytes each way, request
ids, the error body, **latency** (the whole exchange, until the body is through or the program stops reading) and
**first byte** (until response headers). Overhead: +0.2 ms at p50 for a 1 KiB GET over a kept-alive connection ([performance](dev/performance.md)); 1–4 ms against a store that closes each connection (sonde opens, and looks up, a new one each request).

## What a recorded program may do

For `sonde run` (`--listen` too) and the app's command bar (and its trials). It is the only answer to "what may a program do";
sonde's own destructive acts are each a dry run, then `--yes` ([security](security.md#one-safety-model)).

| Policy | Allows | Refuses |
|---|---|---|
| `allow` (default) | everything: the program does with its data what it would without sonde | nothing |
| `no-delete` (a trial's default) | reads, listings, writes, removing what this recording made ([below](#what-no-delete-allows-and-refuses)) | deletes, aborts, and what removes data later or lifts what guards it ([below](#what-no-delete-allows-and-refuses)) |
| `read-only` | GET and HEAD | everything else |

### What no-delete allows and refuses

- **Allows**: reads, listings, every write (over an object or not); multipart uploads; tags; a retention set or
  lengthened, a legal hold turned on; turning versioning on; every bucket setting not below; removing what this
  recording made, and its ACL.
- **Refuses**: every other delete (`DELETE`, `POST ?delete`), `AbortMultipartUpload`, `RenameObject`. What removes
  data later or lifts what guards it: `PUT ?lifecycle`, `PUT`/`DELETE ?policy`, `PUT ?acl` (a bucket's, or an
  object's the recording did not make), `PUT`/`DELETE ?publicAccessBlock`, `PUT ?ownershipControls`.
- **Refuses** suspending versioning and turning a legal hold off: a document that does not read as plainly
  `Enabled` / `ON`.
- **Refuses** any request with `x-amz-bypass-governance-retention` (a delete or a shorter retention, of its own
  objects too). An aws-chunked body's trailers go on only as the checksums `x-amz-trailer` names.
- **Refuses** any write sonde cannot name.

A program may remove what it made in the same recording: abort an upload it started, delete an object it made or
a version it wrote (during a trial, also one under a `{trial}` place of its command, and what the clean run made), a
`DeleteObjects` whose every object is such, a bucket it created. A write over an object goes through: with versioning
on, the store keeps the old version; without it, use `read-only` to keep what is there.

**An object is the recording's when its key held nothing before the write**, as the store's own answers show:

| The store answered | The key is the recording's to delete |
|---|---|
| 2xx to a write sent with `If-None-Match: *` | yes: it was created |
| 404 to a GET or HEAD of the key, then 2xx to a write | yes: nothing was there |
| 2xx with `x-amz-version-id` (the bucket keeps versions) | yes: a delete adds a marker, and only the version it wrote may be deleted by id |
| 2xx to any other write | no: on a bucket without versions the key may have stood before the run, and a write over it must not make it deletable |

sonde asks the store nothing of its own to find out (recording adds no request and no wait), so a program that writes
a temporary key without looking and deletes it is refused the delete under `no-delete`: give the trial its `{trial}`
place, or `--policy allow`. A store that ignores `If-None-Match` answers 2xx to a create over an object
([probe](probes.md) `cond.put-if-none-match` tells).

Which applies, first match: the flag (`--policy allow|no-delete|read-only`); `[record] policy` in `sonde.toml`;
`allow`, or `no-delete` for `--trial` (sonde's own faults could push a program down a path it would
not take) on any store but the built-in demo one, which is made anew for each command. The app's Run, Run again and Record… (no program) take the same: the project's of the command bar's folder, else `allow`; a trial asks.

A request sonde refuses is said with its reason, a line each: a policy's names the flag that lifts it; S3 Express
and a path that names no bucket are no policy's.

## A run's file

- JSON lines: a header, then a record per completed request ([format](dev/run-format.md)), redacted, written in
  batches at most 50 ms apart. A crash loses at most the last 50 ms and a torn last line, which is skipped; a full
  disk, a torn last line. Either way the run is said `incomplete` (`show`, `runs`): sonde killed before `-o FILE`
  was put in place leaves `.FILE.<pid>.<n>.recording`, which the next `show FILE` or `runs` puts there. Such a run is
  never the run another is compared with; a full disk makes `run` exit 70. The program sonde started ends with it.
- In `<data>/runs/` ([`sonde runs prune`](cli.md#read-a-run)), or `-o FILE`. Gzipped in place when finished (about
  a tenth; still `.sonde`); a live one stays plain (the app reads only what was appended).

```
172 requests (34 operations) from object_store 0.14 to adhoc in 467 ms, waiting 299 ms · 116 not found
```

GET and HEAD answered 404 are **not found**, not errors. Errors: other 4xx/5xx, transport failures, refused requests.

## Production traffic: access logs, CloudTrail, HAR, traces

```sh
sonde import access.log      # S3 server access log
sonde import trail.json      # CloudTrail data events ({"Records": …} or one per line)
sonde import browser.har     # a HAR; gzip read directly
sonde import trace.json      # OpenTelemetry spans, OTLP JSON ({"resourceSpans": …}, or one a line)
sonde import s3://logs/s3/  # where a store writes its logs: what arrived since the last import
```

Each becomes a run, read like a recording; the app opens them too (Open, or drop the file). A folder is every file
under it, in name order, as one run. Only `import s3://` makes a program (`logs of …`) that `check` holds to a
baseline across imports; a file is a run of its own.

- What is skipped is counted on stderr: access-log lines that are not a program's request (lifecycle expiry, a batch
  delete's objects), unreadable lines, a HAR's other hosts, another service's CloudTrail events, a trace's other
  spans. A line of more than 32 MiB is unreadable.
- Log times in whole seconds are spread evenly over their second (`wholeSeconds` in the header, a line in `show`):
  in-flight counts, the waiting, "one after another" and a throttling finding's rate are not given. Times not
  recorded (CloudTrail) are "—".
- Upload parts with no create in the file are not "never completed".
- A HAR's `timings.wait` is the first byte; its status 0 (aborted, blocked) is no answer, and not priced.
- CloudTrail keeps upload id, part, listing page and version; HAR keeps headers (secrets masked).
- A 404 `NoSuchBucket` is an error; a missing key is a lookup.
- A trace's requests are an AWS SDK's S3 calls, as its OpenTelemetry instrumentation names them: `rpc.system` or the
  stable conventions' `rpc.system.name` `aws-api`, and S3 in `rpc.service`, a qualified `rpc.method` (`S3/GetObject`,
  `com.amazonaws.s3.GetObject`), the span's name (`S3.GetObject`) or `aws.s3.bucket`. Its status is
  `http.response.status_code`, else the RPC's (`rpc.status_code`, semconv 1.45; `rpc.response.status_code` before),
  else `error.type` (a status, or S3's code: `NoSuchKey`, `botocore.errorfactory.NoSuchKey`); a class of the
  language's (`java.net.SocketTimeoutException`) is no answer. `aws.extended_request_id` is
  the request's `x-amz-id-2`. Other spans (the program's own, the HTTP client's under a call, other services') are
  counted and left out; a trace of none of S3's says so. Where its `code.*` attributes say, a call's place in the program is its caller, as a recording's.
  OTLP protobuf is not read: export JSON (the Collector's `file` exporter, or `otlphttp` with `encoding: json`).
- A file or folder is read as a stream and written as it is read: a CloudTrail file, a HAR or a trace of several GiB
  takes some tens of MiB to import ([performance](dev/performance.md#import)), and disk beside the run for its
  requests until it is written. A gzip file of more than 64 GiB of text is refused.
- `import s3://` keeps where it got to. An upload not completed yet waits, up to a day of the logs' time, and is read
  with the import that completes it.

| Source | Times | Who sent it | SDK |
|---|---|---|---|
| Access log | total and first byte | requester | yes |
| CloudTrail | none (no latency charts, nor findings of requests one after another) | IAM identity | yes |
| HAR | total | — | yes |
| OpenTelemetry trace | total | the code (`code.*`), else `service.name` | when the span says (`user_agent.original`) |

A log's own requests were signed by the program: one it gave up on `ExpiredToken` says to upgrade an SDK older than
the one that refreshes its credentials and sends the request again itself (boto3 1.45, CLI 2.44, Java 2.61, Go v2
1.50, JS 3.1190), else that the credentials came expired from their source.

## Operations, not requests

`sonde show` groups requests into operations; `--requests` prints one line per request.

```
01:09:10.149  Iceberg  commit: table metadata v2 · 3 files (7.6 KiB)   20 reqs · 112 ms
00:22:25.074  SlateDB  looked for the newest WAL: probed ids 1–128        8 reqs · 5 ms
```

| Operation | Made of |
|---|---|
| multipart upload | Create, its parts, Complete or Abort (by upload id) |
| retried request | the same request repeated after a 5xx, 429, SlowDown or no response |
| lookups that found nothing | a burst of GET/HEAD answered 404 |
| listing in N pages | ListObjects calls continuing one another |
| format step | a commit point and the requests that led to it |

| Format | Commit point |
|---|---|
| SlateDB | a manifest, WAL, SST or compaction-state file |
| Iceberg | `*.metadata.json` |
| Delta | `_delta_log/<n>.json` |
| Lance | `_versions/<n>.manifest`; a branch's under `tree/<name>/`; a tag or a branch made (`_refs/`); `.blob` files counted |
| Hudi | a completed instant (`.hoodie/<instant>.commit`, `.deltacommit`, `.replacecommit`, …, or 1.x `.hoodie/timeline/`); `.requested`, `.inflight`, `.hoodie/.temp/` fold in; base and log files counted |
| Paimon | `snapshot/snapshot-<n>`, `LATEST`/`EARLIEST`, `schema/schema-<n>`; manifests and `bucket-<n>/` files fold in |
| Icechunk | `repo` (version 1: `refs/<name>/ref.json`), with the chunks counted |
| DuckLake | none in the store: its commits are in a database, and its files (`ducklake-<uuid>.parquet`) are said to be |

What ready-made software keeps in a bucket is read by its own layout, a command or a cycle one step:

| Software | A step |
|---|---|
| restic, kopia | a repository made, a backup, a cleanup, a read |
| Litestream | a sync, a snapshot or a compaction, a restore |
| ClickHouse | the parts of a table written, or read |
| DVC | a push, a pull |
| MLflow | a run's files written, or read |

- A format's other requests fold into the next commit point of their own table (its bucket, root and format: two
  tables written at once are each their own steps); a completed multipart upload is one write.
- A Parquet file is a table's when the run touched that table's log: its folder's name (`data/`) says nothing.
- Lookups across numbered files (SlateDB's newest WAL) are their own step.
- Files with no commit within 2 s are their own step, followed to the table's next commit: committed (their names say
  the commit, as Hudi's do, or the run read them after it); not known (a commit came, and which files it names is not
  recorded); written again (the same bytes in the same folder under other names before the commit); or no commit in the
  run. An Iceberg catalog commits outside the store: files written up to the manifest list are said to be its. Only
  the last two but the catalog's are a finding (`obs.orphans`).
- A Hudi commit is under the table's lock while the lock's own requests say it was held. What the lock's file holds is
  not recorded: one never seen let go (its holder ended, or two writers' requests for it crossed) counts as held until
  it is taken again, or the run ends.

**Findings** follow ([the kinds](cli.md#findings)). Notes common to nearly every step of a format are said once among
the operations; a retry, a lost race (412) and a slow request are in the operation and the charts, not findings.

Fixtures (`crates/analysis/tests/fixtures`): SlateDB 0.18 (172 requests → 34 operations), pyiceberg 0.9.1 (116 → 6),
delta-rs 1.6 (49 → 5), boto3, the Java SDK; and in `engines`, a job of each engine as it is today (delta-rs, DuckDB,
Iceberg by pyiceberg and by Spark (v3), Hudi, Paimon, Lance, LanceDB, SlateDB, Icechunk, DuckLake, Zarr, Polars, Daft,
Ray, LitData) and of ready-made software (restic, kopia, Litestream, rclone, ClickHouse, DVC, MLflow, Hugging Face
datasets, Dask, OpenDAL), held to what is true of it on every change, and recorded anew each night
([tools/engines](../tools/engines/jobs.toml)).

## Replay on another endpoint

Will the program work on store X, and what will it cost there?

```sh
sonde replay run.sonde -e ceph                             # the plan: what it would send, where
sonde replay run.sonde -e r2 --bucket data=scratch --yes   # replay, clean up, compare
```

Re-enacted (a run holds no object data):

- What the run read and had not written (its input) is written first under the prefix: a stand-in of the recorded
  size for each object it read, copied from or wrote on a condition it met, and empty `sonde-seed-N` keys where a
  listing found more. Reads of existing data then find it, and nothing differs falsely.
- Payloads: deterministic bytes of the recorded length, framed as the program framed them (46.0): whole, unsigned, or
  `aws-chunked` in chunks of the size it cut (`x-sonde-chunk`; 64 KiB where a run before 46.0 does not say), each
  signed again with the store's key, with its trailing or header checksum reckoned of what is sent. Where the program's
  framing cannot be had again, the verdict says so. Control documents (DeleteObjects, tagging, …): as recorded,
  keys moved under the prefix, with the `Content-MD5` of what is sent.
- Upload ids, part ETags, ETags in `If-Match`/`If-None-Match` (a copy's source's too) and continuation tokens map to
  the replay endpoint's, as the answers' headers carried them; `CompleteMultipartUpload` is rebuilt from the replayed
  parts.
- Every key and listing prefix under `replay-<time>/` (or `--prefix`). Creating or deleting a bucket, bucket-level
  changes (lifecycle, policy) and requests naming a version id or a version or upload page marker are left out,
  and the plan says so.
- One request at a time, in order, no retries.
- A dry run first; `--yes` replays. It deletes what it wrote afterwards, always: objects, unfinished multipart
  uploads and, on a versioned bucket, every version and delete marker (each listing followed to its last page).
- Each bucket must be there, its prefix empty and listable, else nothing is sent.
- Never on the recorded keys: an empty prefix is refused.
- Compared by status and S3 error code, and for an answer that succeeded, what it carried: a listing's keys
  (counted on each record, `x-sonde-keys`), a read's bytes. 404 on both sides is the same. Exit 2 when anything differs.

Then what the program relies on: only the [probes](probes.md) that match features its requests used (checksum
algorithms and types, conditional headers, ranges, multipart, DeleteObjects size, SSE-C, presigned URLs, paged
listings), run against that store under `sonde-probe/` of the first bucket (removed after, audited), each with its
verdict, and the verdict on the store in a line, which never says more than was tried: what was tried holds, it runs
with caveats (a feature answered otherwise, or not checked), it won't run as it is (a feature fails or is not there), or
nothing was tried (no request could be compared), each reason under it with the
setting that changes it where one does (a checksum newer AWS SDKs send unasked:
`AWS_REQUEST_CHECKSUM_CALCULATION=when_required`). Last, each store's request cost at its vendor's prices. `endpoints test --probes` runs the whole catalogue.

```
✗ PutObject   recorded 412 PreconditionFailed → replay 200   ×1   e.g. data/log/0001.json  (if-none-match: *)

cost  0.00026 USD on rfs → 0.00023 USD on r2 (requests, at each store's prices)

What etl relies on, and how r2 answers
  ✓ pass  checksum.crc32.mpu-composite  CreateMultipartUpload ×1
  ✓ pass  cond.put-if-none-match        PutObject ×1
What was tried holds on r2: 41 of the run's 44 requests answered alike, and 2 of 2 checks of what the program relies on pass.
  38 PutObject: signed chunks of 64.0 KiB, as the program sends them (the recording's store was sent them unsigned)
Not tried there:
  3 requests not sent: names a version of the original endpoint
  requests at once (the program had up to 8): here one at a time
```

Three hops can frame an upload differently, and the verdict keeps them apart: what the program sent, what the
recording's store was sent (sonde sends a signed body on unsigned: only the program's own key signs its chunks), and
what this store was sent. "Not tried there" is every request left out with why, framing that could not be had again,
headers left out, and concurrency. In `-f json`: `tried`.

Tested: the SlateDB, pyiceberg, delta-rs and boto3 runs replay with no difference on RustFS and Ceph RGW 16.2.5, and
so does a boto3 ETL that reads 40 objects it did not write (RustFS).

In the app it is asked from a run: the run's ⋯ › On another store… shows the plan, runs it and opens the comparison:
grouped differences, what the program relies on, the cost on each store, and both runs as transcripts
(`Op bucket/key [conditions] → outcome`).

## Limits

- HTTP/1.1 between program and sonde; TLS only with `--tls`.
- S3 Express One Zone (directory buckets, `<name>--<zone>--x-s3`): `CreateSession` and every request to one get
  `501 NotImplemented`, never forwarded, whatever the policy.
- One target endpoint per run.
- No overall time limit per exchange; 60 s without a byte cuts it (a request body that stops is answered
  `400 RequestTimeout`, an answer that stops `502`). Connecting gives up after 10 s.
- `run` waits up to 5 s at exit for requests in flight.
- Replay is sequential: concurrency and timing are not reproduced.
- Length-less bodies, and signed `aws-chunked` ones with a trailer sonde does not know, are read whole: up to 1 GiB
  each, 2 GiB at once (more waits), and never past what a body said it holds (its length, else its payload's with
  room for its framing). A control document sent with its length is read whole up to 4 MiB.
- With `--allow-remote`, a request's head comes within 30 s or its connection is closed (one idle longer between
  requests too: an SDK opens another); a TLS handshake, within 10 s.
