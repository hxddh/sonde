// Splits the user drags are a preference: kept across launches (Storage),
// clamped by each panel's own minimum and maximum when they come back; and the
// sections the user folded, the same way.

import { signal, Storage, untracked } from "nsh";

const KEY = "sonde.sizes";
/** The sizes as the user left them (`restoreSizes`, before the app mounts: its first frame lays the splits out at them;
 * read after it, a split drawn at its default moved a moment after the window showed). */
const sizes = signal<Record<string, number>>({});
let timer: ReturnType<typeof setTimeout> | undefined;

/** Reads the sizes kept: the app mounts once they are in (Native Shell's storage is in memory, so at once). */
export async function restoreSizes() {
  try {
    const v = await Storage.getItem(KEY);
    if (v) sizes.set({ ...(JSON.parse(v) as Record<string, number>), ...untracked(sizes) });
  } catch {
    // none kept, or not JSON: the defaults
  }
  try {
    const v = await Storage.getItem(FOLDED_KEY);
    const kept = v ? (JSON.parse(v) as unknown) : null;
    // (a section the user folded or opened before they came in stays as the user left it)
    if (Array.isArray(kept)) folded.set([...new Set([...kept.filter((x): x is string => typeof x === "string" && !touched.has(x)), ...untracked(folded)])]);
  } catch {
    // none kept: every section open
  }
}

// What the user folded (the Time board's groups) is view state too, kept the same way: no setting, the board as left.
const FOLDED_KEY = "sonde.folded";
const folded = signal<string[]>([]);
// the sections folded or opened since launch: what the user did wins over what was kept
const touched = new Set<string>();

/** Whether the section `name` is folded, as the user last left it. */
export const isFolded = (name: string) => folded().includes(name);

/** Folds or opens the section `name`, and keeps it so across launches. */
export function setFolded(name: string, on: boolean) {
  touched.add(name);
  const now = untracked(folded);
  if (now.includes(name) === on) return;
  folded.set(on ? [...now, name] : now.filter((x) => x !== name));
  void Storage.setItem(FOLDED_KEY, JSON.stringify(folded())).catch(() => {});
}

/** A remembered size and its setter, for a ResizablePanel's `size` and `onResize`. */
export function rememberedSize(name: string, initial: number) {
  return {
    size: () => sizes()[name] ?? initial,
    onResize: (e: { size: number }) => {
      if (Math.round(e.size) === Math.round(sizes()[name] ?? -1)) return;
      sizes.set({ ...sizes(), [name]: Math.round(e.size) });
      clearTimeout(timer);
      timer = setTimeout(() => void Storage.setItem(KEY, JSON.stringify(sizes())).catch(() => {}), 400);
    },
  };
}
