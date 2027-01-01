// The shapes sonde/native returns (serde JSON of sonde-core, probes and sonde-analysis).


export interface EndpointView {
  id: string;
  name: string;
  url: string;
  region: string;
  pathStyle: boolean;
  vendor: string;
  vendorLabel: string;
  hasCa: boolean;
  caFile?: string | null;
  credentials: string;
  credentialsText?: CorePhrase[];
  buckets: string[];
}

export interface VendorInfo {
  id: string;
  label: string;
  urlTemplate: string;
  region: string;
  pathStyle: boolean;
  stsIdentity: boolean;
}

export interface Prices {
  "default-per-gib-month": number;
  currency: string;
  "per-1000-writes": number;
  "per-1000-reads": number;
  "per-gib-out": number;
}

export interface Settings {
  prices: Prices;
  theme: string;
  language: string;
}

export interface SondeError {
  sonde?: boolean;
  kind: string;
  message: string;
  code?: string | null;
  status?: number | null;
  requestId?: string | null;
  recordId?: number | null;
  /** `kind: "confirm"`: the command and the folder a run from elsewhere would run, to ask the user about. */
  command?: string;
  cwd?: string | null;
}

/** The user's yes to a command from a run sonde did not record here: exactly the command and the folder they were
 * shown. `Runs.runAgain` and `Runs.trial` start nothing of such a run without it. */
export interface Confirmed {
  command: string;
  cwd: string | null;
}

export interface ConnectivityReport {
  endpoint: string;
  ok: boolean;
  latencyMs: number;
  credentialsSource: string | null;
  bucketCount: number | null;
  owner: string | null;
  identity: { arn?: string; userId?: string; account?: string } | null;
  identityNote: string | null;
  error: SondeError | null;
  server: string | null;
  /** What failed, when the test did (39.0; derived from `error` where an engine has none): each its next step. */
  failure?: Failure;
}

/** What failed when a store was asked something: no credentials on this machine, nothing answered, the keys
 * refused, or something else (sonde-core's `ConnectivityReport::failure_of`). */
export type Failure = "credentials" | "unreachable" | "keysRefused" | "other";

export interface BucketEntry {
  name: string;
  created: string | null;
  region: string | null;
}

export interface Entry {
  key: string;
  name: string;
  isPrefix: boolean;
  size: number;
  lastModified: string | null;
  etag: string | null;
  storageClass: string | null;
  parts: number | null;
}

export interface EtagInfo {
  value: string;
  weak: boolean;
  kind: { kind: "md5"; md5: string } | { kind: "multipart"; digest: string; parts: number } | { kind: "opaque" };
}

export interface StoredChecksum {
  algorithm: string;
  value: string;
  kind: "fullObject" | "composite";
  parts: number | null;
  kindFromHeader: boolean;
}

export interface ObjectDetail {
  bucket: string;
  key: string;
  size: number | null;
  contentType: string | null;
  lastModified: string | null;
  versionId: string | null;
  storageClass: string;
  etag: EtagInfo | null;
  partSizeGuesses: number[];
  checksums: StoredChecksum[];
  sse: { algorithm?: string | null; kmsKeyId?: string | null; bucketKeyEnabled?: boolean | null; customerAlgorithm?: string | null; customerKeyMd5?: string | null };
  metadata: [string, string][];
  headers: [string, string][];
  restore: string | null;
  objectLock: string | null;
  recordId: number;
}

export interface Progress {
  done: number;
  total: number | null;
  bytes: number;
  message: string;
  messageText?: CorePhrase[];
}

export interface JobInfo {
  id: string;
  kind: string;
  title: string;
  titleText?: CorePhrase[];
  state: "running" | "finished" | "failed" | "cancelled";
  progress: Progress;
  started: string;
  ended: string | null;
  concurrency: number;
  rateLimit: number | null;
  error: SondeError | null;
}

export type JobEvent =
  | { type: "Progress"; job: string; progress: Progress }
  | { type: "Partial"; job: string; data: unknown };

export interface Header {
  name: string;
  value: string;
}

export interface RecordSummary {
  id: number;
  time: string;
  endpoint: string;
  /** The S3 call (`GetObject`, `Unknown`). */
  kind: string;
  method: string;
  target: string;
  status: number | null;
  latencyMs: number;
  retries: number;
  requestId: string | null;
  /** Time to the response's first byte, when measured (the proxy, an access log's turnaround). */
  firstByteMs?: number;
  /** Of it, how long its body was waited for, and after it, how long the program took to take the answer (52.0): the program's time. */
  sendingMs?: number;
  takingMs?: number;
  /** The fault scenario that answered it, not the store. */
  injected?: string;
  /** A 2xx whose body was S3's `<Error>`: a failure (34.8). */
  errorIn2xx?: boolean;
  /** An UploadPart's `partNumber` (34.8). */
  part?: number;
  /** A listing's `prefix`: where in the bucket it looked (34.8). */
  prefix?: string;
}

export interface RequestRecord extends RecordSummary {
  /** Who sent it, as the store's log names them (an imported log only). */
  requester?: string;
  url: string;
  bucket: string | null;
  key: string | null;
  query: [string, string][];
  hostId: string | null;
  requestHeaders: Header[];
  responseHeaders: Header[];
  requestBytes: number | null;
  responseBytes: number | null;
  errorBody: string | null;
  /** A control request's document (DeleteObjects, a lifecycle rule), as sent. */
  requestBody?: string | null;
  requestBodyTruncated?: boolean;
  transportError: string | null;
  region: string | null;
  job: string | null;
}

export interface RequestFilter {
  status?: { kind: "exact" | "class"; value: number } | { kind: "errors" } | { kind: "transport" } | null;
  kind?: string | null;
  endpoint?: string | null;
  text?: string | null;
  retried?: boolean;
}

export interface UploadRow {
  key: string;
  uploadId: string;
  initiated: string | null;
  ageDays: number | null;
  parts: number;
  bytes: number;
  storageClass: string | null;
  costSoFar: number;
  costPerMonth: number;
  stale: boolean;
  partsError: string | null;
}

export interface MpuReport {
  endpoint: string;
  bucket: string;
  prefix: string;
  thresholdDays: number;
  uploads: UploadRow[];
  totalUploads: number;
  staleUploads: number;
  totalBytes: number;
  staleBytes: number;
  costPerMonth: number;
  costSoFar: number;
  currency: string;
  lifecycle: {
    status: "covered" | "partial" | "missing" | "unknown";
    rules: { id: string | null; prefix: string | null; days: number; enabled: boolean }[];
    message: string;
    messageText?: CorePhrase[];
    suggestedRule: string;
    error: SondeError | null;
  };
  scannedAt: string;
}

export interface PlanItem {
  key: string;
  id: string | null;
  bytes: number | null;
  detail: string;
  detailText?: CorePhrase[];
}

export interface Plan {
  id: string;
  action: "abortUploads" | "deleteVersions" | "restoreObject" | "deleteObjects" | "putLifecycle";
  endpoint: string;
  bucket: string;
  items: PlanItem[];
  document: string | null;
  previousDocument: string | null;
  summary: string;
  summaryText?: CorePhrase[];
  confirm: string;
  /** whether `confirm` must be typed (more than 100 items, a bucket's lifecycle); otherwise a plain confirm */
  typed: boolean;
  confirmHint: string;
  confirmHintText?: CorePhrase[];
  created: string;
}

export interface Outcome {
  succeeded: number;
  failed: number;
  errors: SondeError[];
  /** why the outcome is not in the audit log, when it could not be written (the change itself was made) */
  auditError?: string;
}

export interface VersionEntry {
  versionId: string;
  isLatest: boolean;
  isDeleteMarker: boolean;
  lastModified: string | null;
  size: number;
  etag: string | null;
  storageClass: string | null;
}

export interface Timeline {
  bucket: string;
  key: string;
  versions: VersionEntry[];
  deleted: boolean;
  noncurrentBytes: number;
}

export interface VersioningStatus {
  status: string;
  mfaDelete: string | null;
  objectLock: string | null;
}

export interface Agg {
  objects: number;
  bytes: number;
}

export interface Slice {
  name: string;
  current: Agg;
  noncurrent: Agg;
  deleteMarkers: number;
  /** Its old versions could not be counted: unknown, not 0. */
  versionsUnknown?: boolean;
}

export interface DuReport {
  /** Why old versions were not counted (the key may not list versions); their figures are then unknown, not 0. */
  versionsUnknown?: string | null;
  endpoint: string;
  bucket: string;
  prefix: string;
  source: string;
  current: Agg;
  noncurrent: Agg;
  deleteMarkers: number;
  multipart: Agg;
  totalBytes: number;
  byClass: Slice[];
  byPrefix: Slice[];
  bySize: { label: string; min: number; max: number | null; objects: number; bytes: number }[];
  /** The bytes by the month they were last written (`2026-03`), every version, the oldest first. */
  byMonth: { month: string; objects: number; bytes: number }[];
  findings: string[];
  /** Each finding as phrases, as `findings`. */
  findingsText?: CorePhrase[][];
  costPerMonth: number;
  currency: string;
  scannedAt: string;
  requests: number;
}

export type Verdict = "pass" | "fail" | "differs" | "unsupported" | "error" | "skipped";

/** A feature a run used, the probe that checks it, and how a store answered (a replay's `relies`). */
export interface Relied {
  probe: string;
  /** the kind of request that showed it first, and how many did */
  kind: string;
  requests: number;
  seen: string;
  seenText?: CorePhrase[];
  title: string;
  titleText?: CorePhrase[];
  verdict: Verdict;
  summary: string;
  summaryText?: CorePhrase[];
}

/** Whether a program fits a store, by what it relies on: the verdict in a line, and each reliance that does not pass
 * (a replay's `fit`). */
export interface StoreFit {
  fit: "fits" | "caveats" | "breaks" | "untried";
  says: string;
  saysText?: CorePhrase[];
  reasons: { probe: string; verdict: Verdict; says: string; saysText?: CorePhrase[] }[];
}

/** What of a run a replay tried on its store, and what it did not (a replay's `tried`). */
export interface Tried {
  requests: number;
  compared: number;
  /** Of them, those answered otherwise (absent before 46.0). */
  differ?: number;
  framing: { kind: string; requests: number; program: string; recorded: string; replayed: string; chunkBytes?: number; asProgram: boolean; says: string; saysText?: Phrase[] }[];
  untried: { what: "requests" | "framing" | "headers" | "concurrency"; requests: number; says: string; saysText?: Phrase[] }[];
}

export interface AuditEntry {
  time: string;
  /** A plan's id; a probe run's id for `runProbes`. */
  plan: string;
  /** `abortUploads`, `deleteVersions`, `restoreObject`, `deleteObjects`, `putLifecycle`, `runProbes` (items = its probes). */
  action: string;
  /** Written as the work starts, before its outcome is known. */
  stage?: "started";
  endpoint: string;
  bucket: string;
  items: number;
  succeeded: number;
  failed: number;
  errors: string[];
  requestIds: string[];
  targets: string[];
}

// --- runs (sonde run, sonde proxy, the Timeline) ---------------------

export interface RunInfo {
  path: string;
  name: string;
  created: string;
  endpoint: string;
  command: string | null;
  /** The program it is a run of: its name, else its command with what changes between runs left out (crates/analysis/src/program.rs `key_of`). */
  program?: string | null;
  requests: number;
  live: boolean;
  /** A title the user gave it. */
  title?: string | null;
  /** A finished run's requests over its time, in slices: the list's sparkline. */
  shape?: number[];
  /** The run's trials, when it was tried under faults: how the program stood in each. */
  trials?: { scenario: string; standing: Trial["standing"]; run: string | null }[];
  /** What sent its requests: the services or clients, by their user agents (display names without a version, the
   * dominant first, and a second that sent a tenth or more: "boto3", "Lance", "Iceberg (pyiceberg)"); absent when none
   * is known. */
  clients?: string[];
  /** Written outside the runs folder (`sonde run -o FILE`, an agent's): listed, opened, never renamed or removed here. */
  elsewhere?: boolean;
  /** How many findings it had, once it has been read (its figures kept): the sidebar says what the next run fixed. */
  findings?: number | null;
  /** Duration of the run in seconds, when indexed. */
  seconds?: number;
  /** Number of failed requests, when indexed. */
  errors?: number;
}

/** A phrase of what sonde says of a run: a key and its arguments (crates/analysis/src/phrase.rs); its words are
 * `phrase.<key>` of the locale files. */
export interface Phrase {
  key: string;
  args: Record<string, string>;
}

/** What a service says (sonde-core's `Phrase`): its words are `core.<key>` of the locale files. */
export type CorePhrase = { key: string; args?: Record<string, string> };

/** What Group by splits the operations table by (crates/analysis/src/split.rs). */
export type SplitBy = "kind" | "prefix" | "size" | "caller" | "sdk" | "status" | "key";

/** One group of a split: the operations table's figures for it. */
export interface SplitRow {
  key: string;
  /** The groups past the table's rows, folded into one. */
  other?: boolean;
  requests: number;
  errors: number;
  errorShare: number;
  /** Null when the run's requests are not timed (a CloudTrail file's). */
  p50Ms: number | null;
  p95Ms: number | null;
  p99Ms: number | null;
  waitedMs: number;
  /** Of the run's waiting (the rows add up to 1). */
  share: number;
  cost: number;
  costShare: number;
  /** Of them, slow (at or over `slowMs`). */
  slow: number;
}

/** A run split by one dimension, and where its slow and costly requests are. */
export interface Split {
  by: SplitBy;
  sdk: string | null;
  slowMs: number;
  slow: number;
  cost: number;
  currency: string;
  rows: SplitRow[];
  /** The sentence in English; `phrases` say it in the reader's language. */
  text: string;
  phrases: Phrase[];
}

/** A request of one key, with the operation it belongs to. */
export interface KeyRequest extends RecordSummary {
  operationIndex: number | null;
}

export interface Episode {
  shape: "request" | "multipart" | "retry" | "probe" | "listing" | "step";
  format: "SlateDB" | "Iceberg" | "Delta" | "Lance" | "Hudi" | "Paimon" | "Icechunk" | "DuckLake" | "restic" | "kopia" | "Litestream" | "ClickHouse" | "DVC" | "MLflow" | null;
  title: string;
  start: string;
  end: string;
  records: number[];
  bytesUp: number;
  bytesDown: number;
  outcome: { kind: "ok" } | { kind: "failed"; detail: string } | { kind: "refused" };
  notes: string[];
  /** Its lookups answered 404. */
  notFound?: number;
  /** The title and the notes as phrases. */
  titleText?: Phrase[];
  notesText?: Phrase[];
}

/** An operation as a table and the inspector read it (crates/analysis/src/view.rs): an `Episode` by its
 * index, with how many requests it has and the first of their ids. A view carries a page of these;
 * the rest are asked for in ranges. */
export interface EpisodeRow extends Omit<Episode, "title"> {
  /** Its index among the run's operations in time order: what findings and events name. It does not change with sorting or filtering. */
  index: number;
  /** Rust's English, only where the phrases do not say it. */
  title?: string;
  /** How many requests it has. */
  requests: number;
  /** Its requests' ids: at most the first 64 in a page (`Runs.episode` has them all). */
  records: number[];
  /** A lookup that found nothing. */
  miss?: true;
  /** How long it took, to the µs (its `start` and `end` are read to the ms alone); absent in a shared page. */
  tookMs?: number;
}

/** How the operations' table asks for its rows: sorted and narrowed in Rust. */
export interface EpisodeQuery {
  offset?: number;
  limit?: number;
  sort?: "time" | "duration" | "requests";
  descending?: boolean;
  /** Only the operations of this finding. */
  finding?: number;
  /** Only the operations running in this window, in ms from the run's first operation's start. */
  slice?: [number, number];
  text?: string;
  failed?: boolean;
  /** Only the operations that sent a request of this kind (`GetObject`). */
  kind?: string;
  /** Only the operations that got this answer: a row of the statuses (its status, null: no answer, and S3's code). */
  status?: StatusPick;
  /** Only the operations with a request in this bucket of the latency histogram: the edge under it and its own
   * (null: the last, everything slower), in ms. */
  latency?: [number, number | null];
  /** Only the operations with a request under this prefix (a row of the prefixes; `other`: the rest). */
  prefix?: string;
  /** Only the operations with a request from this caller: the place in the code its `x-sonde-caller` named, or an
   * imported log's requester. */
  caller?: string;
}

/** A row of a run's statuses, as a query names it. */
export interface StatusPick {
  status: number | null;
  code?: string | null;
  /** And the answers of the same status that came with no code (a HEAD's 404): the table's one row per status. */
  bare?: boolean;
}

/** An attempt of an SDK call (the same `amz-sdk-invocation-id`), as the request inspector chains them. */
export interface Attempt {
  id: number;
  attempt: number;
  status: number | null;
  injected: boolean;
  /** When it was sent, in ms from the call's first attempt; absent before 34.7. */
  startMs?: number;
  /** The wait after the attempt before it ended until this one was sent (its backoff); none for the first. */
  waitMs?: number;
  /** A 2xx whose body was S3's `<Error>`: a failure (34.8). */
  errorIn2xx?: boolean;
}

/** How the ranged reads of one object covered it: its size, how many read it, their bytes in all, what was read
 * once and again, the stretches read (`times` each), and this request's own bytes. */
export interface Coverage {
  size: number;
  reads: number;
  readBytes: number;
  once: number;
  again: number;
  spans: { from: number; to: number; times: number }[];
  this: [number, number];
}

/** What one request is part of (`runs.requestContext`). */
export interface RequestContext {
  attempts: Attempt[];
  coverage: Coverage | null;
}

/** What to try when a program sent sonde nothing: the CLI's lines, as phrases (`runs.noRequests`). */
export interface NoRequestsText {
  head: Phrase;
  /** None on the demo's store: `head` alone says it. */
  intro?: Phrase;
  /** The ways of the clients its command names: none when it names none (`intro` points to docs/recording.md). */
  ways: { id: string; client: Phrase; how: Phrase }[];
  /** Where every other client's way is, after its own. */
  more?: Phrase;
  keys?: Phrase;
}

/** The one setting of an engine to change (SlateDB's `manifest_poll_interval`, rclone's `--s3-no-head-object`). */
export interface EngineSetting {
  engine: string;
  key: string;
  value: string;
  /** `file:line` in the program's folder that sets it now, when sonde found one. */
  where?: string;
}

/** One line of the program's own file, as a setting's fix changes it (`Runs.fixPlan`); `id`, once made, what undoes it
 * (`Runs.fixUndo`). */
export interface FixEdit {
  file: string;
  place: string;
  line: number;
  before: string;
  after: string;
  id?: number;
}

/** The sonde.toml a run's History offers to write (`Runs.tomlPlan`): its file, said short, its text whole before (null:
 * none there yet) and after. */
export interface TomlPlan {
  file: string;
  place: string;
  before: string | null;
  after: string;
}

/** A finding's fix: code for an SDK, or (`config`) a store's or an engine's setting. */
export interface Fix {
  sdk: "python" | "python-asyncio" | "java" | "go" | "js" | "rust" | "rust-aws" | "config";
  code: string;
  setting?: EngineSetting;
}

/** A range of a run's operations: `rows[i]` is the table's row `offset + i`, of `total` that match. */
export interface EpisodePage {
  total: number;
  offset: number;
  rows: EpisodeRow[];
}

export interface Observation {
  level: "warn" | "info";
  text: string;
  phrases?: Phrase[];
  /** The operations it is about, by index: in a view, the first 200 of `operationsTotal`. */
  operations: number[];
  /** How many operations it is about. */
  operationsTotal?: number;
  /** Its first operation's start (where it stands on the run's shape); absent when it names none. */
  firstStart?: string;
  /** The requests it bears on. Findings come in their diagnoses' order (`RunView.diagnoses`). */
  impact?: number;
  /** What acting on it would save, when that can be counted. */
  saving?: Phrase;
  savingText?: string;
  /** The saving, counted. */
  savesRequests?: number;
  savesMs?: number;
  /** Bytes it would not read out of the store. */
  savesBytes?: number;
  /** What the requests it would save cost, in the run's currency (times `month.times`: a month). */
  savesCost?: number;
  /** What to change in the program, by SDK; an engine's own setting first, when an engine sent its requests. */
  fixes?: Fix[];
  /** Who can make its change: the program's `code`, a `setting` (of `of`, else the bucket's), or `library`: the requests are `of`'s own, and no change is known that leaves them out. */
  mend?: { who: "code" | "setting" | "library"; of?: string };
  /** Where in the program its requests came from (`x-sonde-caller`), most first; an imported log's: who sent them (an IAM principal). `file`, `line` and `function` when `place` is a place in code. */
  callers?: { place: string; file?: string; line?: number; function?: string; requests: number }[];
  /** The SDK that sent them, from their user agent ("boto3 1.34"). */
  sdk?: string;
  /** The same finding across runs: what sonde.toml's `expect` names. */
  identity?: string;
  /** What kind of finding it is, as `identity` begins (`obs.headget`). */
  kind?: string;
  /** Of a fault: it happened in this run, or would once `needs` does. */
  seen?: "happened" | "could";
  needs?: Phrase;
  /** Such a fault as a picture. */
  picture?: Evidence;
}

/** A run's money a month: an imported log's at the rate of its span, a program's run times `[program] runs-per-month`. */
export interface Month {
  times: number;
  from: "log" | "runs";
  cost: number;
  currency: string;
}

/** A run after acting on every finding that counts a saving: an estimate. */
export interface WhatIf {
  requests: [number, number];
  /** The bytes read out of the store (absent in older runs). */
  bytesOut?: [number, number];
  waitingMs: [number, number] | null;
  cost: [number, number];
  currency: string;
  findings: number;
  /** What it rests on: the requests counted, the waiting attributed (34.9). */
  basis?: Basis;
  /** What the run replayed without the findings' requests is shorter by, modelled (34.9). */
  simulated?: ModelRange;
  /** The program's own work that goes with those requests. */
  workMs?: number;
}

/** What a figure rests on: counted or timed, reckoned from those by a rule, or a model of what would happen. */
export type Basis = "measured" | "derived" | "modelled";

/** A modelled figure as a range, the least first. */
export interface ModelRange {
  low: number;
  high: number;
  basis: "modelled";
}

/** What limits a run: the one thing most of its time went to, and its share (crates/analysis/src/depth.rs). */
export interface Limit {
  kind: "program" | "firstByte" | "roundTrips" | "concurrency" | "transfer" | "throttled" | "failed" | "unknown";
  share: number;
  ms: number;
  wallMs: number;
  second?: string;
  /** With `unknown`, why it cannot be told; with `failed`, why every request failed (41.0), or `unheard`: an answer the
   * program did not get took most of it (47.0). */
  why?: "untimed" | "several" | "nothing" | "unreachable" | "refused" | "keysRefused" | "noBucket" | "allFailed" | "unheard";
  /** The run's time by what it went to, in ms: they add up to `wallMs`. */
  parts?: Parts;
  phrases: Phrase[];
  text: string;
}

/** Where a run's time went, in ms (crates/analysis/src/depth.rs's `Parts`): the program's own (none in flight, or
 * one that waited for it: `programInMs`),
 * waiting for first bytes, moving bodies, throttled, failed. */
export interface Parts {
  programMs: number;
  programInMs?: number;
  firstByteMs: number;
  transferMs: number;
  throttledMs: number;
  failedMs: number;
}

/** Where the slowest requests' time went: the slowest hundredth (5 at least), each one's own time split. */
export interface Tail {
  requests: number;
  /** The fastest of them, and the run's median beside them. */
  thresholdMs?: number;
  medianMs?: number;
  /** Their time added up, and its parts (`unsplitMs`: of requests that went well whose first byte is not recorded). */
  ms?: number;
  firstByteMs?: number;
  transferMs?: number;
  programMs?: number;
  failedMs?: number;
  unsplitMs?: number;
  newConnections?: number;
  phrases: Phrase[];
  text: string;
}

/** How far a busy prefix is from throttling, as a multiple of its load: modelled. */
export interface Headroom {
  prefix: string;
  throttled: number;
  scale: ModelRange;
  phrases: Phrase[];
  text: string;
}

/** Who in the program sent what: each place in its code (an imported log's requester). */
export interface Ledger {
  callers: { place: string; requests: number; bytesUp: number; bytesDown: number; waitedMs: number; errors: number; cost: number; findings: number }[];
  cut: boolean;
  requesters?: boolean;
}

export interface RunSummary {
  /** The run by kind of request, busiest first. */
  kinds: { kind: string; count: number; errors: number; misses: number; errorShare: number; bytesUp: number; bytesDown: number; p50Ms: number; p95Ms: number; p99Ms: number; maxMs: number; few?: true }[];
  requests: number;
  errors: number;
  misses: number;
  refused: number;
  seconds: number;
  bytesUp: number;
  bytesDown: number;
  /** How long the program ran, and how long it ran before its first request, in ms (absent before 34.7). */
  programMs?: number;
  beforeFirstMs?: number;
}

/** One kind of request: an S3 call, its lookups that found nothing apart (crates/analysis/src/profile.rs). */
export interface ProfileGroup {
  kind: string;
  missed: boolean;
  requests: number;
  waitingMs: number;
  sumMs: number;
  /** The program's waiting that was theirs (each moment split among the requests then in flight). */
  waitedMs: number;
  share: number;
  /** What they waited for the program, split alike: not in the times here (53.0). */
  programMs?: number;
  p50Ms: number;
  p95Ms: number;
  maxMs: number;
  errors: number;
  bytesUp: number;
  bytesDown: number;
  cost: number;
}

/** Where a run's time went, its rate and concurrency, its requests' cost. */
export interface Profile {
  /** Where its first slice begins, from the run's start: 0 for a run, a stretch's start for a stretch's
   * own profile. Every time in it is from the run's start. */
  startMs: number;
  wallMs: number;
  waitingMs: number;
  peakInFlight: number;
  peakAtMs: number;
  meanInFlight: number;
  groups: ProfileGroup[];
  binMs: number;
  /** Each slice's requests by outcome, and its money: what its requests cost, its bytes out as egress (none when
   * free; when not known, what it would be) and what it wrote and the run left stored, a month (absent in older runs). */
  rate: { tMs: number; ok: number; miss: number; client: number; server: number; p50Ms: number; p95Ms: number; p99Ms: number; throttled: number; bytesUp?: number; bytesDown?: number; requestsCost?: number; transferCost?: number; storageCost?: number; /** how many were in flight on average over the slice (37.0) */ meanInFlight?: number }[];
  inFlight: { tMs: number; n: number }[];
  samples: { id: number; group: number; ms: number; tMs: number; status?: number | null; bytes?: number }[];
  /** The latencies over time, every request counted: a slice, a bucket on a log scale (three a decade: bucket `b`
   * holds the requests over 10^((b-1)/3) ms and up to 10^(b/3) ms), and how many. */
  latencyHeat: { bin: number; bucket: number; n: number }[];
  /** The places in the program's code that sent requests (x-sonde-caller). */
  callers?: { place: string; requests: number; waitedMs: number; errors: number; cost: number }[];
  /** Whether `callers` was cut to the busiest ones (there were more than it lists); absent in older runs. */
  callersCut?: boolean;
  /** Whether the requests' times are known (a CloudTrail file has none); absent in older shares. */
  timed?: boolean;
  /** An import's: when its axis begins (0 ms), by its log's clock (56.0). */
  clockFrom?: string;
  /** Its requests' times are to the second: how many were in flight at once is not known (56.0). */
  wholeSeconds?: boolean;
  /** The folders a log's findings say got slower, drawn: each one's median over the log, and the time it was slower for (56.0). */
  slowed?: { kind: string; place: string; fromMs: number; toMs: number; still: boolean; points: { tMs: number; p50Ms: number; n: number }[] }[];
  cost: RunCost;
  prices: { per1000Writes: number; per1000Reads: number; currency: string; perGibOut?: number; egress?: boolean; perGibMonth?: number };
  prefixes: { prefix: string; /** Folders under it shown with it (absent: this folder alone). */ folders?: number; requests: number; reads: number; writes: number; errors: number; peakPerSecond: number; peakReads: number; peakWrites: number; cost?: number }[];
  /** Requests by prefix and slice; with what they met where the app's bridge reckoned it (38.0): their p95, how many
   * failed (not a miss) and how many the store throttled. */
  heat: { prefix: number; bin: number; n: number; p95Ms?: number; failed?: number; throttled?: number }[];
  flows: { source: string; target: string; value: number }[];
  /** Requests that each waited for the one before, longest first. */
  chains?: { startMs: number; endMs: number; requests: number; ids: number[]; atOnceMs: number }[];
  /** How long requests took, every one: a count per bucket up to `leMs` (null: slower than the last). */
  latency?: { leMs: number | null; n: number }[];
  p50Ms?: number;
  p95Ms?: number;
  p99Ms?: number;
}

/** A kind of request on two stores: the same workload's latency on each. */
export interface LatencyChange {
  kind: string;
  missed: boolean;
  requests: [number, number];
  p50Ms: [number, number];
  p95Ms: [number, number];
  waitingMs: [number, number];
}

/** A run of a program, by the figures that move when the program changes. */
export interface RunPoint {
  path: string;
  created: string;
  requests: number;
  waitingMs: number;
  wallMs: number;
  cost: number;
  currency: string;
  /** The bytes the store sent (absent in figures kept before 34.2). */
  bytesOut?: number;
  errors: number;
  /** Times a request was sent again after a failure, and the requests the store throttled (503 SlowDown, 429): what
   * the run went through to pass. Absent in figures kept before 34.3. */
  retries?: number;
  throttled?: number;
  warnings: number;
  findings: number;
  /** How long 95% of its requests took at most (0 when unknown). */
  p95Ms: number;
  /** How it did its work: what its kinds of operation took, its time with no request in flight, and the requests that
   * read what it had read before (absent before 44.0). */
  operations?: { kind: string; on: string; count: number; requests: number; medianRequests: number }[];
  ownMs?: number;
  againRequests?: number;
  /** From its start to its exit, and what that went to (absent before 46.0, or where neither is known). */
  programMs?: number;
  states?: { state: RunState; ms: number }[];
  /** How long it stood still for requests to be sent again. */
  retryMs?: number;
}

/** One figure of a program over its runs, and since which run it is worse. */
export interface Trend {
  figure: "operation" | "count" | "own" | "again" | "total";
  kind?: string;
  on?: string;
  /** One for each run, oldest first; null where that run has none. */
  values: (number | null)[];
  worse?: { run: number; from: number; to: number; steadily: boolean };
  phrases: Phrase[];
  text: string;
}

/** What a run cost: its requests, its bytes out (in `amount` when `egress` is `charged`), and apart what it left
 * stored a month. The split is absent in older runs. */
export interface RunCost {
  writes: number;
  reads: number;
  free: number;
  amount: number;
  currency: string;
  requests?: number;
  transfer?: { bytes: number; egress: "charged" | "free" | "unknown"; amount: number; perGib: number };
  storage?: { bytes: number; perMonth: number; versioned: boolean; noncurrent: number; noncurrentBytes: number; noncurrentPerMonth: number };
}

/** What a project's `sonde.toml` `[check]` allows its program, drawn on the charts it is about (null: not given). */
export interface ProjectBudget {
  maxRequests?: number | null;
  maxErrors: number | null;
  maxWaitingMs: number | null;
  /** The bytes the store may send (`max-transfer`). */
  maxTransferBytes?: number | null;
}

export interface BudgetVerdict {
  what: "requests" | "waiting" | "cost" | "transfer" | "errors" | "warnings" | "p95";
  value: number;
  limit: number;
  against: "budget" | "baseline";
  ok: boolean;
}

/** The commit a run's code was at. */
export interface GitStamp {
  commit: string;
  branch?: string | null;
  dirty: boolean;
}

/** What a run may use against its baseline before `sonde check` fails it. */
export interface BaselineLimits {
  requests: number;
  waitingMs: number;
  cost: number;
  errors: number;
}

/** Where a program went past its baseline: the run, and the commits on either side. */
export interface Since {
  runsAgo: number;
  firstPast: string;
  firstPastCommit?: GitStamp;
  lastWithin?: string;
  lastWithinCommit?: GitStamp;
  /** `firstPast` was recorded here: its code change can be shown (not an imported run's, nor one written with `-o`). */
  recorded?: boolean;
}

/** What changed in a program's code between two runs, file by file, with the later run's findings on their lines. */
export interface CodeChange {
  from: string;
  to: string;
  files: { path: string; old: string; new: string; notes: { line: number; text: string }[] }[];
  more: number;
}

/** A program over its runs, its baseline and this run checked against it. */
/** What one fault scenario did to a program (`sonde run --trial`). */
export interface Trial {
  scenario: string;
  about: string;
  standing: "survived" | "leftovers" | "told" | "degraded" | "broke" | "untested" | "refused" | "unclear";
  exit: number;
  cleanExit: number;
  faults: number;
  retried: number;
  droppedReads: number;
  droppedWrites: number;
  /** Writes the store did and the program never heard of. */
  lostWrites?: number;
  /** Faults the program was right not to retry. */
  notRetryable?: number;
  /** Requests the scenario held back. */
  delayed?: number;
  attempts: number;
  /** The waits before a retry: shortest, median, longest (ms). */
  backoffMs?: [number, number, number];
  /** Whether the waits differ within one attempt; absent: not said (too few retries to tell). */
  jitter?: boolean;
  /** The retry mode the SDK's user agent says (`standard`, `adaptive`, `legacy`). */
  retryMode?: string;
  /** Why failed requests stopped being sent again, where the requests tell it. */
  retriesStopped?: "off" | "quota" | "attempts";
  /** The longest wait an answer asked for (`x-amz-retry-after`, ms), and the retries sent sooner. */
  retryAfterMs?: number;
  retryAfterEarly?: number;
  requests: number;
  cleanRequests: number;
  wallMs?: number;
  cleanWallMs?: number;
  leftUploads: number;
  wroteTwice: number;
  /** The attempts in a row it failed at each request, when asked to press harder than once (`slowdown:3`). */
  times?: number | null;
  /** A trial of the data (`crash`, `two-copies`): what the store was left with, against what a clean run leaves. */
  data?: { tried: number; /** `denied`: of them, those the program stopped at with an error */ stopped?: number | null; /** `denied`: of them, those it told of, with an error or a line (absent before 50.0) */ told?: number; writes: number; objects: number; varying: number; /** of them, those nothing else tells of (absent before 44.0) */ untold?: number; wrong: { missing: number; different: number; extra: number; key?: string }[] };
  /** Why it is not "survived", where and what to change: also said as a finding of the run (`kind` `trial`). */
  finding?: {
    /** Each reason a sentence of phrases (`trial.why.*`). */
    why: { key: string; args?: Record<string, string> }[][];
    /** The request the verdict turns on: its kind, `bucket/key`, and the program's line when the run named callers. */
    where?: { kind: string; key: string; caller?: string } | null;
    sdk?: string | null;
    /** What to change, as a phrase (`trial.advice.*`). */
    advice?: { key: string; args?: Record<string, string> } | null;
  } | null;
  /** The trial's own run (an absolute path), when it is still there. */
  run?: string | null;
  /** The scenario's verdicts for the program, oldest first, up to this one (`at` RFC 3339; `run` a run's file name). */
  history?: { at: string; standing: Trial["standing"]; run: string }[];
}

export interface ProgramHistory {
  program: string;
  runs: RunPoint[];
  /** The run under fault scenarios, when it was tried. */
  trials?: Trial[];
  /** Each run's commit, as `runs`. */
  commits?: (GitStamp | null)[];
  since?: Since | null;
  /** What one of its operations takes over its runs, the worse first (absent before 44.0). */
  trends?: Trend[];
  baseline: string | null;
  baselinePoint?: RunPoint | null;
  limits?: BaselineLimits | null;
  check: { passed: boolean; /** the run recorded no request: nothing reached sonde (it fails, whatever it is held to) */ empty?: boolean; verdicts: BudgetVerdict[]; newWarnings: string[]; /** each of `newWarnings` as its finding's phrases (empty: said as it reads) */ newWarningPhrases?: Phrase[][]; expected?: { identity: string; text: string; expected: string }[] } | null;
  /** The check as a pull request's comment (`sonde check -f markdown`). */
  markdown?: string | null;
  /** The `sonde.toml` that holds the program and what its `[check]` holds it to; null: none does (absent before 34.7). */
  project?: HeldBy | null;
  /** The GitHub Action's step for the program, and the command that writes a `sonde.toml` from this run. */
  ci?: { step: string; init: string; /** a secret is left `…` in the step, to be replaced with one (absent before 34.8) */ hidden?: boolean } | null;
}

/** A program's `sonde.toml` (`Runs.history`'s `project`): where it is (under the home folder from `~`) and its
 * `[check]`, each limit null where it gives none. */
export interface HeldBy {
  path: string | null;
  maxRequests: number | null;
  maxErrors: number | null;
  maxWaitingMs: number | null;
  maxTransferBytes: number | null;
  baseline: string | null;
  tolerance: number | null;
  findings: number;
  expect: number;
}

/** Two runs of a program compared, before and after. */
export interface RunChange {
  requests: [number, number];
  /** From each run's first request to its end: what they are judged by. */
  wallMs: [number, number];
  /** From each program's start to its exit. */
  programMs?: [number, number];
  /** The two runs step by step, what moved the most first. */
  steps?: RunStep[];
  /** The later run's time run again to confirm it, where it was (`run --verdict`). */
  againMs?: number;
  waitingMs: [number, number];
  /** false: either run's times are to the second, and `waitingMs` says nothing. */
  waitingKnown?: boolean;
  errors: [number, number];
  cost: [number, number];
  currency: string;
  peakInFlight: [number, number];
  groups: { kind: string; missed: boolean; requests: [number, number]; waitingMs: [number, number] }[];
  /** Findings gone at any threshold (fixed). */
  resolved: { text: string; phrases: Phrase[] }[];
  appeared: { text: string; phrases: Phrase[] }[];
  /** Each finding of either run, where it stands. */
  findings: FindingChange[];
  /** Both are runs of one program; across programs the findings gone and new are left out. */
  sameProgram: boolean;
  /** Both runs' latency on the same bucket edges. */
  latency?: [{ leMs: number | null; n: number }[], { leMs: number | null; n: number }[]];
  /** The busiest prefixes of either run, each run's requests to them. */
  prefixes?: { prefix: string; requests: [number, number] }[];
  /** Where each run's time went, the earlier's first (37.0); absent when either's times are not known. */
  limit?: [Parts, Parts];
  /** Of two imports: who sent more, fewer, slower or failing requests to a folder, what matters most first (56.0). */
  senders?: { who: string; what: "stopped" | "started" | "failing" | "recovered" | "slower" | "faster" | "more" | "fewer"; text: string; phrases: Phrase[] }[];
}

/** Requests not sent and time not waited. */
export interface Saving {
  requests: number;
  ms: number;
  cost?: number;
}

/** A program run here, as `Runs.programs()` gives it (the fields the app reads). */
export interface ProgramInfo {
  program: string;
  runs: number;
  /** Its newest run, by path. */
  latest?: string;
  /** Its newest run is past its baseline (more than 10% more requests or waiting). */
  regressed: boolean;
}

/** A finding between two runs of a program: fixed (gone at any threshold), less or more (by its count), new or open. */
export interface FindingChange {
  identity: string;
  /** `gone`: not there any more, but this run did other work, so not said to be fixed (44.0). */
  state: "fixed" | "less" | "more" | "new" | "open" | "gone";
  level: "warn" | "info";
  text: string;
  phrases: Phrase[];
  /** As it read in the run before, when it reads otherwise now (less). */
  was?: { text: string; phrases: Phrase[] };
  /** How much of it each run had, the run before first. */
  counts?: [number, number];
  predicted: Saving;
  /** Measured between the runs (fixed, less). */
  measured?: Saving;
  /** The measured saving is within the runs' noise. */
  withinNoise?: boolean;
  /** The measured saving against the predicted (`fix.saved`, `fix.noise`). */
  saved?: Phrase;
  savedText?: string;
}

/** A run against its program's run before it. */
export interface SinceLast {
  program: string;
  /** The run before, by path; absent for a program's first run. */
  previous?: string;
  change?: RunChange;
  findings: FindingChange[];
  /** Why the program's kept findings were not read or written. */
  unsaved?: string;
  /** It sent no request: not compared. */
  empty?: boolean;
  /** Every request it sent failed (41.0): it did nothing, so it is not compared, and the next run is compared with
   * the run before it. */
  allFailed?: boolean;
}

/** A size bucket of bodies: up to `leBytes` (each twice the last; 0 is the empty body). */
export interface SizeBucket {
  leBytes: number;
  count: number;
  bytes: number;
}

/** A run by its four signals and how many requests were in flight, each a figure
 * with its line over the run's slices (crates/analysis/src/signals.rs). A figure
 * that cannot be said (no time, no request) is null, never 0. */
export interface Signals {
  /** A run too short to have a pace (under a second, or a handful of requests): totals are said, not rates. */
  short: boolean;
  /** The profile's `startMs`: where its first slice begins, from the run's start. */
  startMs: number;
  timed: boolean;
  wallMs: number;
  binMs: number;
  bins: number;
  rate: { value: number | null; unit: string; series: number[]; requests: number };
  errors: {
    value: number | null;
    series: number[];
    count: number;
    counts: { client: number; server: number; throttled: number; transport: number; injected: number };
    client: number[];
    server: number[];
    /** The store asked the program to slow down (503 SlowDown, 429): neither in `client` nor in `server`. */
    throttled: number[];
    transport: number[];
    injected: number[];
    retries: number[];
    retriesTotal: number;
    /** Requests the program gave up on: failures no retry followed. */
    gaveUp: number;
    /** The time the failed requests took, in ms (absent before 34.7). */
    failedMs?: number;
    /** Why requests got no answer, most first: a cause ("timeout", "reset") and how many (absent before 34.7). */
    transportCauses?: { cause: string; n: number }[];
  };
  latency: { value: number | null; series: number[]; p50Ms: number | null; p95Ms: number | null; p99Ms: number | null; p95: number[]; p99: number[] };
  bytes: { value: number | null; series: number[]; upPerSec: number | null; downPerSec: number | null; up: number[]; down: number[]; upBytes: number; downBytes: number; /** Bytes read that the run had read before (absent before 34.7). */ readAgain?: number };
  inFlight: { value: number | null; series: number[]; peak: number; peakAtMs: number; /** How many were in flight on average while any was (absent before 34.7: the profile's `meanInFlight`). */ mean?: number };
  /** Null when no request's first byte was timed. */
  firstByte: { share: number; count: number; kinds: { kind: string; count: number; firstByteMs: number; restMs: number; /** waiting for the program (absent before 52.0) */ programMs?: number }[] } | null;
  sizes: { request: SizeBucket[]; response: SizeBucket[]; throughput: { kind: string; bucket: number; count: number; mibPerSec: number }[]; mibPerSec: number | null };
  statuses: { status: number | null; code: string | null; count: number; injected: number; firstMs: number; lastMs: number }[];
  cost: { amount: number; currency: string; kinds: { kind: string; class: "write" | "list" | "read" | "free"; requests: number; billed: number; cost: number; share: number }[] };
  prefixes: { prefix: string; folders: number; requests: number; peakReads: number; peakWrites: number; readShare: number; writeShare: number }[];
  /** Connections the program opened to sonde; absent for a run recorded before 34.6.0, or an imported log. */
  connections?: number;
  /** Its listings: how many, and the keys they returned (absent before 34.7). */
  listing?: { lists: number; keys: number };
}

/** What a trial of a run would run (`Runs.trialPlan`). */
export interface TrialPlan {
  command: string;
  cwd: string | null;
  /** `maxTimes`: the attempts in a row it may be asked to fail (`name:N`), for the two that take a count. */
  scenarios: { name: string; about: string; maxTimes?: number | null; /** a trial of what is left in the store (`crash`, `two-copies`): sonde's own, beside a project's */ data?: boolean }[];
  /** The scenarios are sonde.toml's own. */
  project: boolean;
  /** Why a crash or two copies are not tried (absent before 43.0). */
  notes?: Phrase[];
  /** The run writes, and neither `{trial}` in its command nor `SONDE_TRIAL` in its keys gives each run a place:
   * the runs would write where the clean run wrote. */
  sharesPlace: boolean;
  /** And the store is not the demo's: the trial is not run unless that is asked for (`samePlace`). */
  confirmPlace?: boolean;
  cleanExit: number | null;
  /** The run was not recorded here (opened from a file or a link): its command is confirmed before it runs. */
  external: boolean;
}

/** A trial as the app hears it run. */
export type TrialEvent = { scenario: string; state: "running" } | { started: RecordingView; scenario: string } | { data: string; scenario: string } | { scenario: string; state: "done"; trial: Trial };

export interface TrialResult {
  path: string;
  trials: Trial[];
  cancelled: boolean;
  /** What else there is to know of its data: why it was not tried, where what they left is kept. */
  notes?: Phrase[];
}

export interface RunView {
  /** The run's four signals. */
  signals: Signals;
  /** A trial's run: its scenario, the clean run it is a trial of (and that run's file, when it is still there). */
  trial?: { scenario: string; of: string | null; clean: string | null };
  /** A clean run's trials, each with its own run's path. */
  trials?: Trial[];
  /** What an agent said of it (`sonde review`). */
  review?: Review;
  /** The requests a fault scenario answered, by id. */
  injected?: number[];
  /** The SDK that sent most of its requests, from their user agents ("boto3 1.34"). */
  sdk?: string | null;
  /** The run was not recorded by this sonde into its runs folder (a file opened, dropped or linked to, a run written
   * elsewhere): its command is someone else's, shown whole and confirmed before Run again or a trial runs it.
   * Decided in Rust from where the file is, never from what it says. */
  external?: boolean;
  /** It has output (a line not blank): its Output tab is there before its lines are read. A shared page has none. */
  output?: boolean;
  /** The version of its file the view was read from (its length and when it was written): given back with every
   * page asked of it, which is refused (`kind: "changed"`) once the file is another. A shared page has none. */
  stamp?: string;
  /** Its callers are an imported log's requesters (no request named a place in code): said "requester". */
  requesters?: boolean;
  /** Why the store was never reached (`unreachable`: every request; `unreachable.first`: its first), when it was not. */
  unreachable?: Phrase | null;
  /** Where the program sent S3 requests that are not in the run, a client at a line once. */
  elsewhere?: { client: string; host?: string; place?: string; text: string; said: Phrase; how: Phrase }[];
  path: string;
  header: { endpoint: string; url: string; region: string; created: string; command?: string | null; cwd?: string | null; git?: GitStamp | null; /** a trial's run: the scenario its requests met */ scenario?: string | null };
  summary: RunSummary;
  profile: Profile;
  whatIf?: WhatIf | null;
  /** Its money a month, when that can be said. */
  month?: Month | null;
  /** The first page of the run's operations (500 in time order), of `operationsTotal`. */
  operations: EpisodeRow[];
  /** How many operations the run has. */
  operationsTotal: number;
  /** Its first operation's start and its last operation's end; null when it has none. */
  span: { start: string; end: string } | null;
  /** Its operations by family: how many of each format and of each kind. */
  families: { formats: Record<string, number>; kinds: Record<string, number> };
  observations: Observation[];
  /** The findings by root cause, ranked by the time they save: each its findings by place in `observations`, the headline first. */
  diagnoses?: Diagnosis[];
  /** Where the program's time went (a program's run only). */
  time?: TimeAccount | null;
  /** What limits it (34.9); null for a run that sent nothing. */
  limit?: Limit | null;
  tail?: Tail;
  headroom?: Headroom[];
  ledger?: Ledger;
  /** What one operation of each kind takes, what the program did itself, and the run at a store's distance (absent before 44.0). */
  why?: Why;
  sharedNotes: string[];
}

/** Operations of one kind on one table or folder, and what one of them takes (crates/analysis/src/why.rs). */
export interface OperationKind {
  /** `commits`, `reads`, or the kind of request. */
  kind: string;
  on: string;
  phrases?: Phrase[];
  text: string;
  count: number;
  requests: number;
  medianRequests: number;
  mostRequests: number;
  medianMs: number;
  bytesDown: number;
  bytesUp: number;
  /** To the table's own log and metadata, of a table format's. */
  metadata?: { requests: number; bytes: number };
  againRequests: number;
  againBytes: number;
  /** Each takes more requests than the one before. */
  growth?: { first: number; last: number; each: number; at: number; then: number; phrases?: Phrase[]; text: string };
  series?: { n: number; requests: number; bytes: number; ms: number }[];
  /** The first of them, among the run's operations. */
  first: number;
}

/** The run in even slices, each layer beside the others. */
export interface RunTimeline {
  /** The first slice's start, from the first request: under 0 where the program had begun. */
  fromMs: number;
  sliceMs: number;
  slices: number;
  lines: string[];
  /** The line the program was at the longest, slice by slice (-1: another). */
  at?: number[];
  /** `[slice, line, operation, requests sent in it, ms in flight, failed]`, by place (-1: another). */
  cells: [number, number, number, number, number, number][];
  /** Processors kept busy, and bytes held, slice by slice. */
  cpu?: number[];
  memory?: number[];
  /** Bytes received and sent, slice by slice (46.0). */
  down?: number[];
  up?: number[];
  /** Where the first diagnoses' requests were sent, slice by slice (45.0). */
  problems?: { diagnosis: string; slices: number[] }[];
}

/** What a run's time went to, by name (`WholeTime.states`). */
export type RunState = "starting" | "loading" | "client" | "computing" | "store" | "threads" | "sleeping" | "children" | "network" | "waiting" | "ending" | "unknown";

/** The whole of a run, from its start to its exit, and what each part went to. */
export interface WholeTime {
  fromMs: number;
  ms: number;
  parts: { state: RunState; ms: number; share: number; lines?: { place: string; ms: number }[] }[];
  /** What most of each slice went to, as places in `states`; the slices are the timeline's. */
  strip: number[];
  states: RunState[];
  /** Each process, where there was more than one. */
  processes?: { pid: number; fromMs: number; toMs: number; requests: number; computingMs: number; storeMs: number; strip: number[] }[];
  moreProcesses?: number;
  /** The longest stretch in which nothing got done. */
  quiet?: { state: RunState; fromMs: number; ms: number; place?: string; phrases?: Phrase[]; text: string };
  phrases?: Phrase[];
  text: string;
}

/** What called what, down to the lines that sent requests: each figure its own and that of all it led to. */
export interface CallPaths {
  nodes: { place: string; parent: number; requests: number; failed: number; bytes: number; cost: number; storeMs: number; ownMs: number }[];
  unnamed: number;
  more?: number;
  phrases?: Phrase[];
  text: string;
}

/** One thing two runs spent time on, and what it moved by. */
export interface RunStep {
  kind: string;
  on?: string;
  before?: { ms: number; requests: number; count: number } | null;
  after?: { ms: number; requests: number; count: number } | null;
  ms: number;
  moved: "faster" | "slower" | "same" | "new" | "gone";
  phrases?: Phrase[];
  text: string;
}

/** The requests that decided how long the run took: each began only once the one before it had ended (`Why.critical`). */
export interface Critical {
  requests: number;
  of: number;
  requestMs: number;
  ownMs: number;
  /** Waiting to send a failed one again. */
  retryMs: number;
  fromMs: number;
  sliceMs: number;
  /** What each slice went to: a place in `groups`, -1 the program, -2 another request, -3 waiting to send one again. */
  strip: number[];
  groups: { kind: string; on: string; place?: string; requests: number; ms: number; share: number; ownMs: number }[];
  basis: Basis;
  phrases?: Phrase[];
  text: string;
}

/** What sending requests again cost, by operation and line (`Why.retries`). */
export interface Retried {
  calls: number;
  again: number;
  gaveUp: number;
  lostMs: number;
  failedMs: number;
  waitMs: number;
  bytes: number;
  cost: number;
  groups: { kind: string; on: string; place?: string; failed: string; calls: number; again: number; gaveUp: number; lostMs: number; failedMs: number; waitMs: number; cost: number }[];
  /** The calls that took the longest from their first attempt to their last. */
  chains: { group: number; name: string; gaveUp: boolean; attempts: { id: number; atMs: number; ms: number; status?: number }[] }[];
  more?: number;
  phrases?: Phrase[];
  text: string;
}

/** What became of bytes moved: read for the first time, read again, read whole and written as they were elsewhere (and
 * that write), sent of an answer left before its end; written new, as the key held them, over later in the run; failed. */
export type Became = "first" | "again" | "copied" | "left" | "new" | "same" | "replaced" | "failed";

/** What became of the bytes a run moved, and the way they went (`Why.data`). */
export interface DataUsed {
  read: BytesMoved;
  written: BytesMoved;
  /** What changed nothing: read again, copied through, left, written as it was. */
  idleBytes: number;
  /** By folder, line and what became of them; no `folder` or `place`: those past the ones named. */
  ways: { op: "read" | "write"; folder?: string; place?: string; as: Became; bytes: number; requests: number }[];
  phrases?: Phrase[];
  text: string;
}
export interface BytesMoved {
  bytes: number;
  requests: number;
  parts: { as: Became; bytes: number; requests: number }[];
}

/** Of its requests sent one after another, what could go at once and what had to wait (`Why.order`). */
export interface OrderNeeded {
  requests: number;
  of: number;
  nowMs: number;
  /** Modelled: each sent as soon as what it waits for is answered, `concurrency` at once. */
  atOnceMs: number;
  concurrency: number;
  waiting: number;
  loops: {
    kind: string;
    on: string;
    place?: string;
    requests: number;
    nowMs: number;
    atOnceMs: number;
    rounds: { requests: number; ms: number }[];
    moreRounds?: number;
    waits: { for: "write" | "read" | "page" | "list" | "answer" | "source" | "upload"; requests: number }[];
  }[];
  basis: Basis;
  phrases?: Phrase[];
  text: string;
}

/** The order a run wrote, marked and deleted in, and where a crash leaves what it should not (`Why.publishing`). */
export interface Publishing {
  steps: { does: "write" | "mark" | "delete"; on: string; requests: number; place?: string; spans: { fromMs: number; toMs: number }[] }[];
  moreSteps?: number;
  /** `gone`: deleted, its replacement not written yet; `early`: the marker is there, and not all it speaks for. */
  gaps: { as: "gone" | "early"; fromMs: number; toMs: number; objects: number }[];
  /** Each table it committed to, most commits first. `guard`: what keeps two writers apart (`none`: some of its commits
   * went with nothing); `versions`: files begun, the last one there, the commit sent, answered; neighbours together (`n`). */
  tables?: { format: string; name: string; guard: "condition" | "lock" | "catalog" | "none"; commits: number; free: number; waitedMs?: number; versions: { version?: string; n: number; at: number; files: number; fromMs: number; wroteMs: number; sentMs: number; toMs: number; held: boolean }[]; phrases?: Phrase[]; text: string }[];
  moreTables?: number;
  basis: Basis;
  phrases?: Phrase[];
  text: string;
}

/** Where the keys a run asked for came from, by kind of request and folder (`Why.origins`). `from`: the step whose
 * answers gave them, by its place (its own: each the next); `could`: the most in flight at once, each sent as soon as
 * its key was known (none of keys nothing gave). */
export interface Origins {
  hops: number;
  steps: { kind: string; on: string; requests: number; place?: string; how: "given" | "named" | "listed" | "page" | "written"; known: number; from?: number; hop: number; atOnce: number; could?: number; spans: { fromMs: number; toMs: number }[] }[];
  moreSteps?: number;
  basis: Basis;
  phrases?: Phrase[];
  text: string;
}

/** What became of each call that failed (`Why.aftermath`). `wentOn`: never answered, the program ended with exit code 0;
 * `stopped`: with another; `told`: the answer to a condition. `first`: the last attempt of the first of them. */
export interface Aftermath {
  calls: number;
  groups: { kind: string; failed: string; place?: string; became: "wentOn" | "stopped" | "unknown" | "again" | "told"; calls: number; attempts: number; injected?: number; first: number }[];
  more?: number;
  exitCode?: number;
  basis: Basis;
  phrases?: Phrase[];
  text: string;
}

/** Which of a run's writes took the place of another (`Why.over`), by the line that wrote first and the one after. */
export interface Overwritten {
  writes: number;
  unread: number;
  keys: number;
  groups: { first?: string; then?: string; on: string; key: string; was: "unread" | "read" | "same"; writes: number; atOnce?: number }[];
  more?: number;
  basis: Basis;
  phrases?: Phrase[];
  text: string;
}

/** What must hold for the run to have been right, and that nothing in it makes sure of (`Why.premises`). `phrases` of
 * each: what must hold, what breaks it, how to make sure of it. */
export interface Premises {
  premises: { kind: "oneWriter" | "oneVersion" | "takenAsDone" | "inOrder" | "alone" | "stillMissing" | "nothingAfter" | "noOnesInUse" | "sameDeleted"; times: number; keys: number; key: string; looked?: string; acted?: string; at: number; windowMs?: [number, number]; text: string; breaks: string; ensure: string; phrases?: Phrase[]; trial?: string }[];
  more?: number;
  /** From each look at a key to what went by it: `broken`, another write came in it; `held`, a condition held it. */
  windows?: { key: string; kind: string; fromMs: number; toMs: number; broken?: boolean; held?: boolean; look: number; act: number }[];
  moreWindows?: number;
  basis: Basis;
  phrases?: Phrase[];
  text: string;
}

/** What came to a folder a run lists, once it had listed it (`Why.came`). `missed`: a listing was to show it, and it
 * was never asked for; `unlooked`: it came after the last listing. */
export interface Came {
  folder: string;
  came: number;
  asked: number;
  missed?: number;
  unlooked?: number;
  waitMs?: number;
  looks: number[];
  objects: { key: string; cameMs: number; askedMs?: number; fate: "missed" | "unlooked" | "left" | "asked"; from: number; by?: number }[];
  more?: number;
  moreFolders?: number;
  basis: Basis;
  phrases?: Phrase[];
  text: string;
}

/** What each of a run's outputs was made of, and what became of it (`Why.lineage`): those wrong first. `version`: which
 * of the run's writes of the input was read (0: one there before it); `staleMs`: when it was replaced, before the output
 * was written. */
export interface Lineage {
  made: number;
  stale: number;
  lost: number;
  toMs: number;
  outputs: { key: string; place?: string; request: number; wroteMs: number; toMs?: number; fate: "stands" | "used" | "lost"; inputs: { key: string; version: number; readMs: number; staleMs?: number; request: number }[]; moreInputs?: number }[];
  more?: number;
  basis: Basis;
  phrases?: Phrase[];
  text: string;
}

/** A finding's objects and what was done to them, its own requests marked. */
export interface Evidence {
  rows: { on: string; marks: { request: number; did: "read" | "looked" | "listed" | "wrote" | "deleted" | "failed"; fromMs: number; toMs: number; own?: boolean; place?: string }[] }[];
  more?: number;
}

/** A run in figures, beside a later one's: `bytes` sent and received. */
type ReviewFigures = { requests: number; bytes: number; ms: number };

/** What an agent said of the run (`sonde review`), each claim held to the recording. */
export interface Review {
  by?: string;
  at: string;
  proven: number;
  evidence: number;
  unproven: number;
  /** It was asked once more: facts did not hold, or its answer was not to be read. */
  again?: boolean;
  /** What became of the claims of an earlier run's review. */
  since?: { run: string; gone: number; still: number; unknown: number; /** both runs whole; none: the earlier one could not be read */ measured?: { before: ReviewFigures; now: ReviewFigures }; claims: { now: "gone" | "still" | "unknown"; /** what tells it; none: nothing did */ by?: "trial" | "recording" | "agent"; title: string; standing: "proven" | "evidence"; because?: Phrase[]; why?: string; facts?: Review["claims"][number]["facts"]; requests: number[]; places: string[]; before?: Evidence; after?: Evidence }[] };
  claims: { standing: "proven" | "evidence" | "unproven"; /** a fact of it is itself the harm */ shown?: boolean; title: string; why?: string; change?: string; requests: number[]; places: string[]; facts: { is: string; holds: boolean; /** the recording does not say */ untold?: boolean; text: Phrase }[]; picture?: Evidence; because?: Phrase[]; trial?: string }[];
}

/** The case an agent would be given of a run (`Runs.reviewPlan`). */
export interface ReviewPlan {
  id: number;
  about: { bytes: number; requests: number; shown: number; code: string[]; missing: string[]; /** there was no room for */ left: string[]; output: number; masked: number; redacted: boolean };
  case: string;
  agents: { name: string; command: string }[];
  earlier: { path: string; claims: number } | null;
  /** The folder the user said its code is in. */
  folder?: string | null;
}

/** What asking came to (`Runs.review`). */
export type ReviewAnswer = { review: Review } | { failed: "start" | "ended" | "late" | "stopped" | "unread"; detail: string };

/** The names a run's listings gave, and how many of the objects it asked for (`Why.taken`). */
export interface Taken {
  names: number;
  objects?: number;
  asked: number;
  folders: { folder: string; requests: number; names: number; objects?: number; asked: number; place?: string }[];
  more?: number;
  basis: Basis;
  phrases?: Phrase[];
  text: string;
}

/** What a few of a run's objects went through: each version, and the reads that saw it (`Why.history`). */
export interface ObjectHistory {
  objects: {
    key: string;
    versions: number;
    reads: number;
    outlived: number;
    /** `fromMs`: when it was written (none: there before the run); `toMs`: when it was replaced or deleted. */
    lives: { n: number; fromMs?: number; toMs?: number; deleted?: boolean; bytes?: number; place?: string; reads: { fromMs: number; toMs: number; outlived?: boolean }[]; moreReads?: number }[];
  }[];
  moreObjects?: number;
  basis: Basis;
  phrases?: Phrase[];
  text: string;
}

/** What a program relies on, and how each store it was replayed on answered (`Runs.coverage`). */
export interface StoresTried {
  /** Each thing it relies on, by the probe that checks it (its verdict here is no store's). */
  relies: Relied[];
  /** Each store it was replayed on, by its newest replay. */
  stores: StoreTried[];
}

export interface StoreTried {
  endpoint: string;
  run: string;
  created: string;
  fit?: StoreFit | null;
  relies: Relied[];
  /** The replayed requests its answers were compared of, and those answered otherwise (absent in replays before 46.0). */
  compared?: number | null;
  differ?: number | null;
}

export interface Why {
  operations: OperationKind[];
  /** The time no request was in flight, by what the program did. */
  own?: { ms: number; computingMs?: number; waitingMs?: number; peakBytes?: number; cpuMs?: number; phrases?: Phrase[]; text: string };
  lines?: { place: string; ms: number; ownMs: number; requests: number }[];
  timeline?: RunTimeline;
  whole?: WholeTime;
  paths?: CallPaths;
  critical?: Critical;
  retries?: Retried;
  data?: DataUsed;
  order?: OrderNeeded;
  publishing?: Publishing;
  history?: ObjectHistory;
  origins?: Origins;
  aftermath?: Aftermath;
  over?: Overwritten;
  premises?: Premises;
  lineage?: Lineage;
  came?: Came;
  taken?: Taken;
  /** The run on a store as far as S3 is, modelled: `saves` by diagnosis. */
  atStore?: { firstByteMs: number; wallMs: number; /** the least it takes, its requests as many at once all through as at its most */ leastMs?: number; waitingMs: number; saves: Record<string, number>; phrases?: Phrase[]; text: string };
}

/** Findings with one root cause and one fix: what acting on them all saves, said once. */
export interface Diagnosis {
  id: string;
  findings: number[];
  identities: string[];
  /** `warn` when one of its findings is a warning not kept on purpose, as `sonde check` holds it (35.0). */
  level?: "warn" | "info";
  /** Its requests one after another, by place in `observations`: said as `rest`, not as a finding of its own. */
  serial?: number;
  savesMs?: number;
  savesCost?: number;
  savesRequests?: number;
  /** What its savings rest on (34.9): the requests counted, the waiting attributed. */
  basis?: Basis;
  /** What the run replayed without its requests is shorter by, modelled (34.9). */
  simulated?: ModelRange;
  saving?: Phrase[];
  savingText?: string;
  /** The requests one after another, said as the rest of the change ("and send the other 87 requests 8 at once"). */
  rest?: Phrase;
}

/** A program's run in a sentence: its own time and its round trips. */
export interface TimeAccount {
  wallMs: number;
  ownMs: number;
  waitingMs: number;
  phrases: Phrase[];
  text: string;
}

/** A run whole, every operation in it: what `sonde share` writes into a page (`Episode`s with their English titles). */
export interface WholeRun extends Omit<RunView, "operations" | "operationsTotal" | "span" | "families"> {
  operations: Episode[];
}

export interface RecordingView {
  url: string;
  path: string;
  endpoint: string;
  requests: number;
  exports: string;
}

export interface LogLine {
  time: string;
  text: string;
}

export type RunEvent = { started: RecordingView } | { data: string };

export interface RunResult {
  exit: number | null;
  path: string;
}

/** The requests that started in a stretch of a run, reckoned as a run of their own
 * (`runs.stretch`): its slices its own, its times the run's (`startMs`). */
export type Stretch = Pick<RunView, "summary" | "profile"> & { signals: Signals };

/** A command a folder likely runs (Run proposes it), and the file it was read from. */
export interface SuggestedCommand {
  command: string;
  from: string;
}
