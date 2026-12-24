// What of a run is chosen in one of its charts, and what the others show of it.

import type { RunState, Why } from "../../types";

/** A line of the program or a kind of operation (by their place in the timeline), a place in the code by its name, a
 * state of the run, a process, a problem. */
export type Picked = { line: number } | { operation: number } | { place: string } | { state: RunState } | { process: number } | { problem: string };

/** The place in the code chosen, by its name. */
export function placeOf(p: Picked | null, w: Why | null | undefined): string | null {
  if (!p) return null;
  if ("place" in p) return p.place;
  return "line" in p ? (w?.timeline?.lines[p.line] ?? null) : null;
}

/** The slices of the run what is chosen is about: none where it is not of a stretch. */
export function slicesOf(p: Picked | null, w: Why): Set<number> | null {
  if (!p) return null;
  const at = (strip: number[], has: (s: RunState) => boolean) => new Set(strip.flatMap((s, i) => (has(w.whole!.states[s]) ? [i] : [])));
  if ("state" in p && w.whole) return at(w.whole.strip, (s) => s === p.state);
  if ("process" in p && w.whole) {
    const own = w.whole.processes?.find((x) => x.pid === p.process);
    return own ? at(own.strip, (s) => s !== "unknown") : null;
  }
  if ("problem" in p) return new Set(w.timeline?.problems?.find((x) => x.diagnosis === p.problem)?.slices ?? []);
  return null;
}

/** A place, and each that it led to: what a frame chosen covers. */
export function placesOf(place: string, w: Why): Set<string> {
  const out = new Set([place]);
  const nodes = w.paths?.nodes ?? [];
  const inside = nodes.map((n) => n.place === place);
  // (a frame is after its caller)
  nodes.forEach((n, i) => {
    if (n.parent >= 0 && inside[n.parent]) inside[i] = true;
    if (inside[i]) out.add(n.place);
  });
  return out;
}

export const picksState = (p: Picked | null, s: RunState) => !p || !("state" in p) || p.state === s;

/** Whether a place is of what is chosen: the place itself, or one a state's time was at. */
export function picksPlace(p: Picked | null, place: string, w: Why): boolean {
  if (!p) return true;
  const chosen = placeOf(p, w);
  if (chosen !== null) return placesOf(chosen, w).has(place);
  if ("state" in p) return !!w.whole?.parts.find((x) => x.state === p.state)?.lines?.some((l) => l.place === place);
  return true;
}
