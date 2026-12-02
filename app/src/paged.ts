// A run's operations from the bridge, in pages: what the app's tables
// read (`operations.ts` has the interface, and the whole-run source a
// shared page uses).

import { effect, signal, untracked } from "nsh";
import { api, asError } from "./native";
import type { Operations, OpQuery } from "./operations";
import type { EpisodePage, EpisodeRow, RunView } from "./types";

/** Rows asked for at a time, and how near the held rows' edge the table may come before more are asked for. */
export const PAGE = 500;
const WINDOW = 3 * PAGE;
const MARGIN = PAGE / 2;

const same = (a: OpQuery, b: OpQuery) => JSON.stringify(a) === JSON.stringify(b);

/** A run's operations from the bridge, in pages: `view`'s first page at
 * once, the rest as the table scrolls, sorts or narrows. A growing run's
 * view moves `operationsTotal`: the rows held are asked for again. Each ask
 * names the version of the file the view is of (`stamp`: none for a run
 * still recorded): a file another program wrote again since is refused, and
 * `onChanged` told, so the pane reads its view again rather than show pages of
 * one file under the view of another. */
export function pagedOperations(path: () => string, view: () => RunView | null, follow: { stamp?: () => string | null; onChanged?: () => void } = {}): Operations {
  const stamp = () => untracked(() => follow.stamp?.() ?? null);
  /** A refusal for a file written again: told, and answered as nothing. */
  const changed = (e: unknown) => {
    if (asError(e).kind === "changed") follow.onChanged?.();
  };
  const query = signal<OpQuery>({});
  // (with the run it is of: a page of another run is never kept for this one)
  const page = signal<EpisodePage & { path?: string }>({ total: 0, offset: 0, rows: [] });
  // the last answer wins: a page asked for before a newer query is dropped
  let asked = 0;
  const plain = (q: OpQuery) => !q.sort && !q.descending && q.finding === undefined && !q.slice && !q.text && !q.failed && !q.kind && !q.status && !q.latency && q.prefix === undefined && q.caller === undefined;
  // (the same range of the same order is asked for once: a table that reports its rows again does not ask again)
  let last = "";
  // the range on its way, if one is: a table scrolling on within it waits for it, it does not ask again
  let coming: { offset: number; limit: number } | null = null;
  const fetch = (offset: number, limit: number, again = false) => {
    const q = query();
    // (of this run: a new run in Run's one table, sorted the same and as long, is asked for again)
    const key = JSON.stringify([path(), q, offset, limit]);
    if (key === last && !again) return;
    last = key;
    coming = { offset, limit };
    const n = ++asked;
    const at = path();
    api.runs
      .episodes(at, { ...q, offset, limit }, stamp())
      .then((p) => {
        if (n !== asked) return;
        coming = null;
        page.set({ ...p, path: at });
      })
      .catch((e) => {
        // the file went, or is being written: the rows held stay until the view says what is there,
        // and the range is not taken as asked (scrolling within it asks again)
        if (n !== asked) return;
        changed(e);
        coming = null;
        last = "";
      });
  };
  // the view arrives, or (a live run) arrives again: its first page is the plain order's start
  let seen = -1;
  let seenPath = "";
  let seenStamp: string | undefined;
  effect(() => {
    const v = view();
    if (!v) return;
    untracked(() => {
      // (another version of the file, read again in place, as long as the last: its rows are others)
      const moved = v.operationsTotal !== seen || v.path !== seenPath || v.stamp !== seenStamp;
      seen = v.operationsTotal;
      seenPath = v.path;
      seenStamp = v.stamp;
      const at = page();
      // the view's first page stands in for what is held only where it holds as much: a live
      // run scrolled past its first page keeps its rows, asked for again as it grows
      if (plain(query()) && at.offset === 0 && (at.rows.length <= v.operations.length || v.path !== at.path)) {
        asked++;
        last = "";
        page.set({ total: v.operationsTotal, offset: 0, rows: v.operations, path: v.path });
      } else if (moved) fetch(at.offset, Math.max(PAGE, at.rows.length), true);
    });
  });
  return {
    total: () => page().total,
    start: () => page().offset,
    rows: () => page().rows,
    show(from, to) {
      // (a table with no window of its own reports every row: what it needs first is its start)
      to = Math.min(to, from + PAGE);
      const at = untracked(page);
      // held (or on its way), with room to scroll into: nothing to ask
      const within = (offset: number, count: number, margin: number) => from >= offset && to <= offset + count && (from - offset >= margin || offset === 0) && (offset + count - to >= margin || offset + count >= at.total);
      if (within(at.offset, at.rows.length, MARGIN)) return;
      if (coming && within(coming.offset, coming.limit, 0)) return;
      const mid = Math.floor((from + to) / 2);
      fetch(Math.max(0, mid - WINDOW / 2), WINDOW);
    },
    query,
    ask(q) {
      if (same(q, untracked(query))) return;
      query.set(q);
      const v = untracked(view);
      if (plain(q) && v) {
        asked++;
        last = "";
        page.set({ total: v.operationsTotal, offset: 0, rows: v.operations, path: v.path });
      } else fetch(0, PAGE, true);
    },
    episode(index) {
      try {
        return api.runs.episode(path(), index, stamp());
      } catch (e) {
        changed(e);
        return null;
      }
    },
    rowOf(index) {
      try {
        return api.runs.episodeRow(path(), untracked(query), index, stamp());
      } catch (e) {
        changed(e);
        return -1;
      }
    },
    ownerOf(recordId) {
      try {
        return api.runs.episodeOf(path(), recordId, stamp());
      } catch (e) {
        changed(e);
        return null;
      }
    },
    at(time) {
      try {
        return api.runs.episodesAt(path(), time, stamp());
      } catch (e) {
        changed(e);
        return [];
      }
    },
    async first(limit) {
      const out: EpisodeRow[] = [];
      let total = 0;
      // (a call answers with 5000 at most)
      while (out.length < limit) {
        // (a file written again since its view: told, and thrown on for the copy to say nothing of it)
        const p = await api.runs.episodes(path(), { ...untracked(query), offset: out.length, limit: Math.min(5000, limit - out.length) }, stamp()).catch((e) => {
          changed(e);
          throw e;
        });
        total = p.total;
        out.push(...p.rows);
        if (!p.rows.length || out.length >= p.total) break;
      }
      return { rows: out, total };
    },
  };
}
