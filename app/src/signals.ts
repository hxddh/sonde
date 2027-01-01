// A run by its four signals — rate, errors, latency, bytes — and how many
// requests were in flight: what the run's header says of each (a figure,
// its line over the run, one line of detail), in words. Rust counts them
// (crates/analysis/src/signals.rs).

import { bytes, count, duration, moment, factor, percent, rate, transfer } from "./format";
import { type Key, t } from "./i18n";
import { causeSaid } from "./phrases";
import type { RecordSummary, RunView, Signals } from "./types";

export type SignalId = "rate" | "errors" | "latency" | "bytes" | "inFlight";

/** A signal as its tile says it: nothing here is a number any more. */
export interface SignalTile {
  id: SignalId;
  label: string;
  value: string;
  detail: string;
  /** `client`: failures that are all the program's own (4xx), in the tone their rows and charts have;
   * `injected`: every one sonde's own answer (a trial), never the store's failure */
  tone: "plain" | "fail" | "client" | "injected" | "quiet";
  /** Its line over the run, slice by slice (empty: nothing to draw). */
  series: number[];
  /** What the line is of: counts as bars, a level as steps, a measure as a line. */
  kind: "bars" | "steps" | "line";
  /** What the header says beside its figure, in the same line (the errors': the share that found nothing). */
  aside?: string;
}

/** What of a request's time waited for the program, in ms: its body to come (`sending`), its answer to be taken; none of
 * a failure's or of one sonde answered (as crates/analysis/src/profile.rs `program_share`). */
export function programsOf(r: Pick<RecordSummary, "status" | "latencyMs"> & Partial<RecordSummary>): { sending: number; taking: number } {
  if (r.injected || r.errorIn2xx || r.status === null || (r.status >= 400 && r.status !== 404)) return { sending: 0, taking: 0 };
  const first = Math.min(r.firstByteMs ?? r.latencyMs, r.latencyMs);
  return { sending: Math.min(r.sendingMs ?? 0, first), taking: Math.min(r.takingMs ?? 0, r.latencyMs - first) };
}

/** How long the store took over a request, as every table and chart takes it (53.0). */
export function tookMs(r: Parameters<typeof programsOf>[0]): number {
  const p = programsOf(r);
  return Math.max(0, r.latencyMs - p.sending - p.taking);
}

/** Under this many requests a percentile is of too few to be told from its
 * neighbours: said beside it wherever one is shown. */
export const FEW = 20;

/** A run too short to have a pace: under a second (Rust's own flag where
 * the signals carry it), or of fewer than `FEW` requests. Its header says
 * totals ("9 requests", "3.0 MiB"), never rates. */
export function brief(s: Signals): boolean {
  return !!s.short || (s.timed && (s.wallMs < 1000 || s.rate.requests < FEW));
}
/** A run of a handful of requests: no shape over its time to draw (a line of
 * stray ticks), and counts where a run has shares ("2 of 9"). */
export const handful = (s: Signals): boolean => s.rate.requests < FEW;

/** How many requests were in flight while any was, and the connections they came on, in a few words: "mean 1.4 ·
 * 12 connections for 172 requests". Each said where the run has it (a run before 34.6 has no connections; a run
 * of a handful, no mean worth saying); nothing at all where it has neither. */
export function concurrencySaid(s: Signals, /** the profile's own, where the signals have none */ meanInFlight?: number): string {
  const mean = s.inFlight.mean ?? meanInFlight;
  const parts: string[] = [];
  if (mean != null && mean > 0 && s.inFlight.peak > 1) parts.push(t("signal.mean", { n: factor(mean) }));
  if (s.connections != null && s.connections > 0) parts.push(t("signal.connections", { n: count(s.connections), of: count(s.rate.requests) }));
  return parts.join(" · ");
}

/** The causes of requests that got no answer, most first: "2 timed out · 1 reset" (absent: nothing). */
export const transportSaid = (s: Signals): string => (s.errors.transportCauses ?? []).filter((c) => c.n > 0).map((c) => t("signal.cause", { cause: causeSaid(c.cause), n: count(c.n) })).join(" · ");

/** A run's signals, as Rust counted them. */
export function signalsOf(v: Pick<RunView, "signals">): Signals {
  return v.signals;
}

/** Bytes a second: "575 KiB/s". */
/** So many requests a second; fewer than one, a minute or an hour (a quiet log's 120 an hour read "0.0/s"). `of`: the
 * figure that says which, where several are said in one unit (an axis). */
export const requestRate = (perSecond: number, of = perSecond): string => {
  if (!(of > 0 && of < 1)) return t("signal.perSecond", { n: rate(perSecond) });
  return of * 60 >= 1 ? t("signal.perMinute", { n: rate(perSecond * 60) }) : t("signal.perHour", { n: rate(perSecond * 3600) });
};

export const bytesRate = (perSecond: number) => `${bytes(perSecond)}/s`;

/** The kinds of failure a run had, most telling first: "1 server · 2 client". */
function failures(s: Signals): string[] {
  const c = s.errors.counts;
  const parts: [number, Key][] = [
    [c.throttled, "signal.throttled"],
    [c.server, "signal.server"],
    [c.client, "signal.client"],
    [c.transport, "signal.transport"],
    [c.injected, "signal.injected"],
  ];
  return parts.filter(([n]) => n > 0).map(([n, key]) => t(key, { n: count(n) }));
}

/** The four signals and in flight, in rank order (a narrow header drops the
 * last first). A figure a log without times cannot give says so in words —
 * "not timed" — and never reads 0. */
export function signalTiles(s: Signals, /** lookups that found nothing (not failures): said beside the errors */ misses = 0, /** the profile's mean in flight, where the signals carry none */ meanInFlight?: number): SignalTile[] {
  const none = t("signal.notTimed");
  const retries = s.errors.retriesTotal > 0 ? [t("signal.retries", { n: count(s.errors.retriesTotal) })] : [];
  // how long the failures took, where Rust counted it: time the program spent on nothing
  const lost = s.errors.count > 0 && s.errors.failedMs != null && s.errors.failedMs > 0 ? [t("signal.failedTook", { t: duration(s.errors.failedMs) })] : [];
  const wrong = [...failures(s), ...retries, ...lost];
  // what found nothing is no failure, and is said beside them: "No request failed" alone hid a run that missed 67%
  const missed = misses > 0 && s.rate.requests > 0 ? percent(misses / s.rate.requests) : null;
  const both = s.bytes.upBytes + s.bytes.downBytes;
  // a run of a moment says totals; a handful of requests has no line over its time
  const few = brief(s);
  const some = handful(s);
  // (a run under a second, or of a handful: no line at all, as `show` draws none)
  const over = (series: number[]) => (s.timed && !few ? series : []);
  // a percentile of a handful of requests is one of them: said
  const tails = s.latency.p95Ms == null || s.latency.p99Ms == null ? "" : t(s.rate.requests < FEW ? "signal.tailsFew" : "signal.tails", { p95: duration(s.latency.p95Ms), p99: duration(s.latency.p99Ms), n: count(s.rate.requests) });
  return [
    {
      id: "rate",
      label: few ? t("signal.requests") : t("signal.rate"),
      // ("9 requests"; of more, the figure alone under "Requests": a tile's name is not squeezed by its figure)
      value: few ? (some || !s.timed ? t("run.bandRequests", { n: s.rate.requests }) : count(s.rate.requests)) : s.rate.value == null ? none : requestRate(s.rate.value),
      detail: few ? t("signal.inTime", { t: duration(s.wallMs) }) : s.timed ? t("signal.requestsIn", { n: count(s.rate.requests), t: duration(s.wallMs) }) : t("run.bandRequests", { n: s.rate.requests }),
      tone: !few && s.rate.value == null ? "quiet" : "plain",
      series: over(s.rate.series),
      kind: "bars",
    },
    {
      id: "errors",
      label: t("signal.errors"),
      // of a handful, how many; of a run, the share
      value: some ? t("signal.failedOf", { n: count(s.errors.count), of: count(s.rate.requests) }) : s.errors.value == null ? "—" : percent(s.errors.value),
      detail: wrong.length ? [...wrong, ...(missed ? [t("signal.missed", { pct: missed })] : [])].join(" · ") : missed ? t("signal.missed", { pct: missed }) : t("signal.noErrors"),
      // one failure, one colour: all of them the program's own (4xx) are in the tone their rows and charts have
      // (sonde's own answers in their own tone: the store's failures are what the colour says otherwise)
      tone: s.errors.count === 0 ? "plain" : s.errors.counts.injected === s.errors.count ? "injected" : s.errors.counts.client === s.errors.count - s.errors.counts.injected ? "client" : "fail",
      series: few ? [] : s.errors.series,
      kind: "bars",
      // what found nothing, said beside the errors in the header's line: "0% errors" alone hid a run of 67% 404s
      aside: missed ? t("signal.missed", { pct: some ? t("signal.failedOf", { n: count(misses), of: count(s.rate.requests) }) : missed }) : undefined,
    },
    {
      id: "latency",
      label: t("signal.latency"),
      value: s.latency.p50Ms == null ? none : duration(s.latency.p50Ms),
      detail: tails,
      tone: s.latency.p50Ms == null ? "quiet" : "plain",
      series: over(s.latency.series),
      kind: "line",
    },
    {
      id: "bytes",
      label: t("signal.bytes"),
      // a log without times still knows how much moved, and a run of a moment has no pace: the amount
      value: few || s.bytes.value == null ? bytes(both) : bytesRate(s.bytes.value),
      detail: few || s.bytes.upPerSec == null || s.bytes.downPerSec == null ? transfer(s.bytes.upBytes, s.bytes.downBytes) : transfer(s.bytes.upPerSec, s.bytes.downPerSec, bytesRate),
      tone: "plain",
      series: over(s.bytes.series),
      kind: "bars",
    },
    {
      id: "inFlight",
      label: t("signal.inFlight"),
      value: s.inFlight.value == null ? none : count(s.inFlight.peak),
      // when the most were, then how many on average and on how many connections ("at +12 ms · mean 1.4 · 12 connections for 172 requests")
      detail: s.inFlight.value == null ? "" : [some ? t("signal.ofRequests", { n: s.rate.requests }) : t("signal.peakAt", { t: moment(s.inFlight.peakAtMs) }), concurrencySaid(s, meanInFlight)].filter(Boolean).join(" · "),
      tone: s.inFlight.value == null ? "quiet" : "plain",
      series: over(s.inFlight.series),
      kind: "steps",
    },
  ];
}

/** One kind of request in a run: how many, what share failed, how long. */
export interface KindStats {
  kind: string;
  count: number;
  errorShare: number;
  p50Ms: number | null;
  p95Ms: number | null;
  p99Ms: number | null;
  /** Under `FEW` requests: its percentiles are of too few to be told apart. */
  few: boolean;
}

/** A run by kind of request: Rust's own table (`summary.kinds`). */
export function kindStats(v: Pick<RunView, "summary">): KindStats[] {
  return v.summary.kinds.map((o) => ({ kind: o.kind, count: o.count, errorShare: o.errorShare, p50Ms: o.p50Ms, p95Ms: o.p95Ms, p99Ms: o.p99Ms, few: !!o.few || o.count < FEW }));
}

/** A size bucket by its upper bound, short enough for an axis: "empty", "≤ 1.0 KiB". */
export function sizeLabel(leBytes: number): string {
  return leBytes <= 0 ? t("sizes.empty") : `≤ ${bytes(leBytes)}`;
}

/** A size bucket by both its bounds (each is twice the last): "512 B – 1.0 KiB". */
export function sizeRange(leBytes: number): string {
  if (leBytes <= 0) return t("sizes.empty");
  // the one up to 1 B has no lower bound to say
  return leBytes <= 1 ? "1 B" : `${bytes(leBytes / 2)} – ${bytes(leBytes)}`;
}

/** The share of S3's limit for a prefix a run's busiest second reached: the nearer of reads and writes. */
export function nearestLimit(x: { readShare: number; writeShare: number }): { share: number; kind: "reads" | "writes" } {
  return x.writeShare > x.readShare ? { share: x.writeShare, kind: "writes" } : { share: x.readShare, kind: "reads" };
}
