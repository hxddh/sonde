// What sonde says, in the reader's language. Rust gives each title, note, finding, verdict, plan, job and probe
// sentence as phrases (a key and its arguments) beside its English. Their words are in the locale files, the one
// place a phrase lives in every language: a run's under `phrase.<key>` (sonde-proxy), a service's under
// `core.<key>` (sonde-core, probes); Rust reads the English ones too. A phrase with no words in the
// locale falls back to the English text, whole.

import { UNIT_GAP } from "./format";
import { grouped, type Key, lang, t, words } from "./i18n";
import type { CorePhrase, EpisodeRow, Observation, Phrase } from "./types";

/** An argument as said: its counts grouped as the app's own words group theirs ([`grouped`](./i18n.ts)), a figure
 * kept with its unit as the app's own figures are ("346 ms" never parted at a line's end: [`UNIT_GAP`](./format.ts)). */
export const said = (k: string, v: string) => `${grouped(k, v)}`.replace(/(\d) (?=(?:ms|s|min|h|B|KiB|MiB|GiB|TiB|PiB)(?![\w]))/g, `$1${UNIT_GAP}`);

/** A range whose ends read the same said as one figure ("513 ms", not "513 ms–513 ms"), as Rust says it
 * (`sonde_fmt::words::fill_with`): `%{a}–%{b}`, `%{a} – %{b}`, `%{lo} to %{hi}`. */
function oneFigure(tpl: string, args: Record<string, string>): string {
  const has = (k: string) => Object.prototype.hasOwnProperty.call(args, k);
  return tpl.replace(/%\{(\w+)\}(–| – | to )%\{(\w+)\}/g, (whole, a: string, _sep: string, b: string) => (has(a) && has(b) && said(a, args[a]) === said(b, args[b]) ? `%{${a}}` : whole));
}

/** The reasons sonde names for a request that had no answer (crates/analysis signals.rs `transport_cause`: the last of
 * the system's or HTTP client's error, or sonde's own "no answer"), each matched loosely and said in the reader's
 * language (English: as it came); any other is said as it came (40.0: English in every language). */
const CAUSES: [RegExp, Key][] = [
  [/^no answer$/i, "signal.why.noAnswer"],
  [/did not reach the program/i, "signal.why.unheard"],
  [/refused/i, "signal.why.refused"],
  [/reset/i, "signal.why.reset"],
  [/timed? ?out|deadline has elapsed/i, "signal.why.timedOut"],
  [/name or service not known|failed to lookup address|nodename nor servname|no such host|dns error|name resolution/i, "signal.why.dns"],
  [/broken pipe|connection closed|unexpected eof|end of file|connection aborted/i, "signal.why.closed"],
  [/^tls|certificate/i, "signal.why.tls"],
];
export const causeSaid = (cause: string): string => {
  // (English: as the system said it, its own words the most exact)
  if (lang() === "en") return cause;
  const known = CAUSES.find(([re]) => re.test(cause));
  return known ? t(known[1]) : cause;
};

/** `text` said from the locale's `<family>.<key>` words, each phrase filled with its arguments in one pass (an
 * argument's own `%{n}` is not read as a placeholder); `fallback` where a phrase has no words. */
function sayFrom(family: "phrase" | "core", text: { key: string; args?: Record<string, string> }[] | undefined | null, fallback: string): string {
  if (!text?.length) return fallback;
  let out = "";
  for (const p of text) {
    const tpl = words(`${family}.${p.key}`);
    if (tpl === null) return fallback;
    // (why a request had no answer: a reason sonde names, in the reader's language)
    const args = p.key.startsWith("unreachable") && p.args?.why ? { ...p.args, why: causeSaid(p.args.why) } : (p.args ?? {});
    out += oneFigure(tpl, args).replace(/%\{(\w+)\}/g, (whole, k: string) => (Object.prototype.hasOwnProperty.call(args, k) ? said(k, args[k]) : whole));
  }
  return out;
}

/** What sonde's services say (a finding, a verdict, a plan, a job, a probe's sentence), in the reader's language:
 * its phrases, else its English whole. The one way a page shows a sentence a service wrote. */
export const core = (text: CorePhrase[] | undefined | null, en: string | null | undefined): string => sayFrom("core", text, en ?? "");

/** An endpoint's name as the reader sees it: the built-in demo's is the app's own word, in its language. */
export const endpointName = (e: { id: string; name: string }): string => (e.id === "demo" ? t("endpoints.demoName") : e.name);

/** `text` (a run's phrases) in the reader's language; `fallback` (Rust's own English, where it was sent beside
 * them) when a phrase has no words. */
export const say = (text: Phrase[] | undefined, fallback: string | undefined): string => sayFrom("phrase", text, fallback ?? "");

export const episodeTitle = (e: Pick<EpisodeRow, "titleText" | "title">) => say(e.titleText, e.title);

/** An episode's notes, in the reader's language, less those nearly every operation of its format has
 * (`shared`, a conditional create on every SlateDB write): a table leaves those out of its rows; the
 * inspector, given none, says every note of its operation. */
export function episodeNotes(e: Pick<EpisodeRow, "notes" | "notesText">, shared: string[]): string[] {
  return e.notes.flatMap((n, i) => (shared.includes(n) ? [] : [say(e.notesText?.[i] ? [e.notesText[i]] : undefined, n)]));
}

export const observationText = (o: Observation) => say(o.phrases, o.text);

/** What acting on a finding would save, in the reader's language. */
export const observationSaving = (o: Observation): string | null => (o.saving ? say([o.saving], o.savingText ?? "") : null);

/** Why an observation matters, for the card it shows on hover: the key of its first phrase. */
export const observationWhy = (o: Observation): string | null => {
  // (said without its advice, a finding is still of its kind)
  const key = o.phrases?.[0]?.key.replace(/\.own$/, "");
  if (!key) return null;
  const k = `why.${key.startsWith("obs.orphans") ? "obs.orphans" : key.startsWith("obs.prefixrate") ? "obs.prefixrate" : key}`;
  const s = t(k as Key);
  return s === k ? null : s;
};
