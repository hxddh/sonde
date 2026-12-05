// The fix loop in the app: a finding followed across a program's runs.
// A run's findings carry their state against the program's run before
// (new, less; open says nothing new and is left unmarked), and what the run
// before had that this one has not is said once, in the run's headline
// (`sinceShort`, its sentence whole in its tooltip: runview.tsx), and in
// full on the run's History.

import { resource } from "nsh";
import { api } from "../native";
import type { FindingChange, SinceLast } from "../types";


/** A run against its program's run before it, read off the interface's thread: null for a run that is no run of a program, or while it is read.
 * Read again when `live` turns (a run opened as it starts has nothing to compare until it ends), and when `again`
 * changes (its file written anew by another program: a newer run of it, said against the one before). */
export function sinceLastOf(path: () => string | null, live: () => boolean = () => false, again: () => number = () => 0) {
  return resource(() => { const p = path(); return p ? `${live() ? 1 : 0}${again()}\n${p}` : null; }, async (k): Promise<SinceLast | null> => {
    const p = k?.slice(k.indexOf("\n") + 1);
    if (!p) return null;
    try {
      return await api.runs.sinceLast(p);
    } catch {
      return null;
    }
  });
}

/** Each finding's state by its identity, once there is a run before to hold it to. */
export function statesOf(s: SinceLast | null | undefined): Record<string, FindingChange> {
  if (!s?.previous) return {};
  return Object.fromEntries(s.findings.map((f) => [f.identity, f]));
}

export { findingsSaid } from "./runview";
