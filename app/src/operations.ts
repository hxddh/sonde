// A run's operations as their table reads them: a window of rows over
// however many there are, sorted and narrowed where they are kept. The app
// asks the bridge for pages as the table scrolls (`paged.ts`: a run of a
// hundred thousand operations is never whole in the interface); a shared
// page holds its operations whole and answers from them, here. The table,
// the inspector and what lines output up with operations all read through
// one `Operations`.

import { batch, computed, signal, untracked } from "nsh";
import { tookMs } from "./signals";
import type { Episode, EpisodeQuery, EpisodeRow, RequestRecord, RunView, WholeRun } from "./types";

/** What narrows and orders the operations: a query without its range. */
export type OpQuery = Omit<EpisodeQuery, "offset" | "limit">;

export interface Operations {
  /** How many operations the query matches: the table's rows. */
  total(): number;
  /** The rows held now: `rows()[k]` is the table's row `start() + k`. */
  start(): number;
  rows(): EpisodeRow[];
  /** The table shows rows `from` up to `to`: have them held, with room either side. */
  show(from: number, to: number): void;
  /** How they are sorted and narrowed, and a change of it. */
  query(): OpQuery;
  ask(q: OpQuery): void;
  /** One operation by its index, with every request's id (the inspector's). */
  episode(index: number): EpisodeRow | null;
  /** The row the table shows an operation at; -1 where the query leaves it out. */
  rowOf(index: number): number;
  /** The operation a request belongs to. */
  ownerOf(recordId: number): number | null;
  /** The operations running at a moment (an output line's), else the nearest one. */
  at(time: string): number[];
  /** The first `limit` rows in the query's order (to copy the table), and how many there are in all. */
  first(limit: number): Promise<{ rows: EpisodeRow[]; total: number }>;
}

const time = (iso: string) => new Date(iso).getTime();

/** An operation of a whole run as a row: its index, how many requests, whether it is a lookup that found nothing. */
export const rowOf = (e: Episode, index: number): EpisodeRow => ({ ...e, index, requests: e.records.length, ...(e.shape === "probe" || e.title.includes("found nothing") ? { miss: true as const } : {}) });

/** A whole run (a shared page's) in the shape a view has: its operations as rows, its span, its families, each finding's count and start. */
export function viewOfWhole<T extends WholeRun>(d: T): Omit<T, "operations"> & RunView {
  const episodes = d.operations.map(rowOf);
  const formats: Record<string, number> = {};
  const kinds: Record<string, number> = {};
  let a = Infinity;
  let b = -Infinity;
  for (const e of episodes) {
    if (e.format) formats[e.format] = (formats[e.format] ?? 0) + 1;
    kinds[e.shape] = (kinds[e.shape] ?? 0) + 1;
    a = Math.min(a, time(e.start));
    b = Math.max(b, time(e.end));
  }
  return {
    ...d,
    operations: episodes,
    operationsTotal: episodes.length,
    span: episodes.length ? { start: new Date(a).toISOString(), end: new Date(b).toISOString() } : null,
    families: { formats, kinds },
    observations: d.observations.map((o) => ({ ...o, operationsTotal: o.operations.length, firstStart: o.operations.length ? episodes[o.operations[0]]?.start : undefined })),
  };
}

/** S3's error code in an answer's body, as Rust reads it (`signals::s3_code`): `<Code>…</Code>`, else a word before a colon. */
export function s3Code(body: string | null | undefined): string | null {
  if (!body) return null;
  const m = /<Code>([\s\S]*?)<\/Code>/.exec(body);
  if (m) return m[1];
  const at = body.indexOf(":");
  const code = at < 0 ? "" : body.slice(0, at).trim();
  return code && code.length <= 64 && /^[A-Za-z0-9._]+$/.test(code) ? code : null;
}

/** A header's value as the hook writes it, read as written: `\xXX`, `\uXXXX` and `\UXXXXXXXX` are the characters
 * they name (Rust's `callers::unescape`). */
const unescape = (v: string) =>
  v.replace(/\\(?:x([0-9a-fA-F]{2})|u([0-9a-fA-F]{4})|U([0-9a-fA-F]{8}))/g, (all, x?: string, u?: string, w?: string) => {
    const code = Number.parseInt(x ?? u ?? w ?? "", 16);
    try {
      return String.fromCodePoint(code);
    } catch {
      return all;
    }
  });

/** Who sent a request, as Rust names its caller (`callers::caller`): the place in the program's code its
 * `x-sonde-caller` header says, else an imported log's requester; null when neither says. */
export function callerOf(r: Pick<RequestRecord, "requestHeaders" | "requester">): string | null {
  const h = r.requestHeaders?.find((x) => x.name.toLowerCase() === "x-sonde-caller")?.value.trim();
  if (h) return [...unescape(h)].slice(0, 200).join("");
  return r.requester ?? null;
}

/** A request's folder with its bucket, as Rust names it (`profile::folder_of`): `b/logs/2026/`. */
const folderOf = (r: Pick<RequestRecord, "bucket" | "key">) => {
  const b = r.bucket ?? "";
  const k = r.key ?? "";
  const dir = k.includes("/") ? k.slice(0, k.lastIndexOf("/") + 1) : "";
  return !b && !dir ? "/" : !b ? dir : `${b}/${dir}`;
};

/** A whole run's operations, answered from memory as the bridge answers a paged one: the same order (ties by index),
 * the same narrowing. What narrows by an operation's requests (a kind, a status, a latency, a prefix, a caller) reads them
 * from `records` (a shared page holds every one). A prefix is the longest of the run's prefixes a request's folder
 * is under, "other" where it is under none (Rust counts by the groups behind the rows, which a page does not hold:
 * a folder folded under one row and shown under another may differ). */
export function wholeOperations(view: () => RunView, records?: () => Map<number, RequestRecord>): Operations {
  const query = signal<OpQuery>({});
  const all = () => view().operations;
  const t0 = computed(() => all().reduce((m, e) => Math.min(m, time(e.start)), Infinity));
  const order = computed(() => {
    const q = query();
    const v = view();
    let list = q.finding === undefined ? all().map((_, i) => i) : [...(v.observations[q.finding]?.operations ?? [])];
    if (q.slice) list = list.filter((i) => time(all()[i].start) - t0() < q.slice![1] && time(all()[i].end) - t0() >= q.slice![0]);
    if (q.failed) list = list.filter((i) => all()[i].outcome.kind !== "ok");
    const byId = records?.();
    const sent = (i: number, ok: (r: RequestRecord) => boolean) =>
      all()[i].records.some((id) => {
        const r = byId?.get(id);
        return !!r && ok(r);
      });
    if (q.kind !== undefined) list = list.filter((i) => sent(i, (r) => r.kind === q.kind));
    if (q.status) {
      const want = q.status;
      list = list.filter((i) => sent(i, (r) => r.status === want.status && (s3Code(r.errorBody) === (want.code ?? null) || (!!want.bare && s3Code(r.errorBody) === null))));
    }
    if (q.latency) {
      const [lo, hi] = q.latency;
      // (by the bucket's upper edge, as view.rs: the first bucket holds 0 ms too, a log's untimed requests)
      list = list.filter((i) => sent(i, (r) => (lo <= 0 || tookMs(r) > lo) && (hi === null || tookMs(r) <= hi)));
    }
    if (q.prefix !== undefined) {
      const rows = (v.profile?.prefixes ?? []).map((x) => x.prefix).filter((x) => x !== "other");
      const want = q.prefix;
      // a row of the run's: the longest it is under; a stretch's (no row of them): every folder under it
      const rowOf = (f: string) => rows.filter((x) => f.startsWith(x)).sort((a, b) => b.length - a.length)[0] ?? "other";
      const under = rows.includes(want) || want === "other" ? (f: string) => rowOf(f) === want : (f: string) => f.startsWith(want);
      list = list.filter((i) => sent(i, (r) => under(folderOf(r))));
    }
    if (q.caller !== undefined) {
      const want = q.caller;
      list = list.filter((i) => sent(i, (r) => callerOf(r) === want));
    }
    const text = q.text?.trim().toLowerCase();
    if (text) list = list.filter((i) => `${all()[i].title ?? ""} ${all()[i].notes.join(" ")}`.toLowerCase().includes(text));
    const by = (i: number) => (q.sort === "duration" ? time(all()[i].end) - time(all()[i].start) : q.sort === "requests" ? all()[i].requests : time(all()[i].start));
    const dir = q.descending ? -1 : 1;
    if (q.sort || q.descending) list.sort((x, y) => (by(x) - by(y)) * dir || x - y);
    return list;
  });
  const rows = computed(() => order().map((i) => all()[i]));
  return {
    total: () => order().length,
    start: () => 0,
    rows,
    show() {},
    query,
    ask: (q) => batch(() => query.set(q)),
    episode: (index) => all()[index] ?? null,
    rowOf: (index) => untracked(order).indexOf(index),
    ownerOf: (id) => {
      const i = all().findIndex((e) => e.records.includes(id));
      return i < 0 ? null : i;
    },
    at(at) {
      const moment = time(at);
      const running = all().flatMap((e, i) => (time(e.start) <= moment && moment <= time(e.end) ? [i] : []));
      if (running.length) return running;
      let best = -1;
      let gap = Infinity;
      all().forEach((e, i) => {
        const d = moment < time(e.start) ? time(e.start) - moment : moment - time(e.end);
        if (d < gap) (gap = d), (best = i);
      });
      return best >= 0 ? [best] : [];
    },
    first: async (limit) => ({ rows: untracked(rows).slice(0, limit), total: untracked(order).length }),
  };
}
