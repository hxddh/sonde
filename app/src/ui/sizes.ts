// Splits the user drags are a preference: kept across launches (Storage),
// clamped by each panel's own minimum and maximum when they come back.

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
