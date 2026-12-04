// The moment the app says times against: a day called today or yesterday, an
// age ("3 min"). The system's clock, unless a test fixed it: the tour sets
// `SONDE_NOW` (scripts/shots.sh), which the bridge reads (`api.fixedNow`), so
// its pictures say the same each run. What the app measures (how long a program
// or a trial has run) reads the system's clock, never this one. No imports: the
// viewer shares format.ts, and has no bridge (its clock is the system's).

let fixed: number | null = null;

/** Now, in ms since the epoch, as what is said against it reads it. */
export const now = (): number => fixed ?? Date.now();

/** Fixes now at `iso` (RFC 3339; null or not a moment: the system's clock again). */
export function fixNow(iso: string | null | undefined) {
  const at = iso ? Date.parse(iso) : Number.NaN;
  fixed = Number.isNaN(at) ? null : at;
}
