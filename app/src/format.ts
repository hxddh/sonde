// Presentation helpers: sizes, dates, durations, money. Dates and counts
// follow the app's language and the user's clock (12 or 24 hours).

import { localeSettings, signal } from "nsh";
import { now } from "./clock";
import { lang, t } from "./i18n";

/** The locale to write dates and numbers in: the app's language, the user's region where it matches. */
export function locale(): string {
  const want = lang();
  const own = localeSettings().languages.find((l) => l.toLowerCase().startsWith(want));
  return own ?? (want === "zh" ? "zh-CN" : "en-US");
}

const formats = new Map<string, Intl.DateTimeFormat>();
function dateFormat(parts: "full" | "day" | "time" | "seconds" = "full"): Intl.DateTimeFormat | null {
  const { hourCycle, timeZone } = localeSettings();
  const key = `${parts}|${locale()}|${hourCycle}|${timeZone}`;
  let f = formats.get(key);
  if (!f) {
    const day = { year: "numeric", month: "short", day: "numeric" } as const;
    const time = { hour: "numeric", minute: "2-digit", hourCycle } as const;
    try {
      const at = parts === "seconds" ? { ...time, second: "2-digit" as const } : parts !== "day" ? time : {};
      f = new Intl.DateTimeFormat(locale(), { ...(parts === "full" || parts === "day" ? day : {}), ...at, timeZone });
    } catch {
      return null;
    }
    formats.set(key, f);
  }
  return f;
}

const p2 = (x: number) => String(x).padStart(2, "0");

const numbers = new Map<string, Intl.NumberFormat>();
/** A figure as the reader's region writes it ("12,345.6", "12.345,6"), to `digits` decimals (left out: as a count
 * is, up to three), its minus "−": the one way this file writes a number, so a figure and a count beside it never
 * mix their marks. Each formatter is made once per locale. */
export function decimal(v: number, digits?: number): string {
  const loc = locale();
  const key = `${loc}|${digits ?? ""}`;
  let f = numbers.get(key);
  if (!f) {
    const fixed = digits === undefined ? {} : { minimumFractionDigits: digits, maximumFractionDigits: digits };
    try {
      f = new Intl.NumberFormat(loc, fixed);
    } catch {
      f = new Intl.NumberFormat("en-US", fixed);
    }
    numbers.set(key, f);
  }
  return f.format(v).replace("-", "−");
}

/** A day as the reader writes it: "7 Nov 2026". */
export function day(s: string | null | undefined): string {
  if (!s) return "—";
  const d = new Date(s);
  if (Number.isNaN(d.getTime())) return s;
  return dateFormat("day")?.format(d) ?? `${d.getFullYear()}-${p2(d.getMonth() + 1)}-${p2(d.getDate())}`;
}

/** Two days as one stretch, what they share said once: "Nov 2 → Nov 3, 2026" (another year each: both whole). */
export function dayRange(a: string, b: string): string {
  const x = new Date(a);
  const y = new Date(b);
  if (Number.isNaN(x.getTime()) || Number.isNaN(y.getTime()) || x.getFullYear() !== y.getFullYear()) return `${day(a)} → ${day(b)}`;
  try {
    const { timeZone } = localeSettings();
    const md = new Intl.DateTimeFormat(locale(), { month: "short", day: "numeric", timeZone });
    const year = new Intl.DateTimeFormat(locale(), { year: "numeric", timeZone }).format(x);
    return lang() === "zh" ? `${year} ${md.format(x)} → ${md.format(y)}` : `${md.format(x)} → ${md.format(y)}, ${year}`;
  } catch {
    return `${day(a)} → ${day(b)}`;
  }
}

/** A time of day as the reader's clock writes it: "14:05" or "2:05 PM". */
export function hm(s: string | null | undefined): string {
  if (!s) return "—";
  const d = new Date(s);
  if (Number.isNaN(d.getTime())) return s;
  return dateFormat("time")?.format(d) ?? `${p2(d.getHours())}:${p2(d.getMinutes())}`;
}

/** How moments listed together are told apart: by the time of day while they all fall on one day, else by
 * their date and time ("14:05", or "Nov 6, 2026, 14:05" beside "Nov 7, 2026, 09:12"). */
export function moments(isos: (string | null | undefined)[]): (iso: string) => string {
  const days = new Set(isos.filter((x): x is string => !!x).map(day));
  return days.size > 1 ? (iso) => date(iso) : hm;
}

/** Between a figure and its unit: a space that does not break, in every language ("346" at one line's end and
 * "ms" at the next's start read as two things). */
export const UNIT_GAP = "\u00a0";

export function bytes(n: number | null | undefined): string {
  if (n === null || n === undefined) return "—";
  const units = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
  let v = n;
  let i = 0;
  // under 1000 of its unit: no figure has four digits (1020 B is 1.0 KiB)
  while (v >= 1000 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  // the unit after rounding: 1,048,575 B is 1.0 MiB, not 1024 KiB
  if (i < units.length - 1 && Number(v.toFixed(v >= 100 ? 0 : 1)) >= 1000) {
    v /= 1024;
    i++;
  }
  return i === 0 ? `${decimal(Math.round(n))}${UNIT_GAP}B` : `${decimal(v, v >= 100 ? 0 : 1)}${UNIT_GAP}${units[i]}`;
}

/** Bytes sent and received, the one way everywhere: "↑ 78.1 KiB ↓ 75.1 KiB". */
export function transfer(up: number | null | undefined, down: number | null | undefined, each: (n: number) => string = bytes): string {
  return `↑ ${each(up ?? 0)} ↓ ${each(down ?? 0)}`;
}

export function count(n: number): string {
  return decimal(n);
}

/** A moment (ISO 8601 or an HTTP date) as the reader writes dates: "Nov 7,
 * 2026, 14:05". The one form of a date with its time: to the millisecond
 * (`precision` "ms": a request's own moment) it is the same writing with the
 * seconds after the minutes, "Nov 7, 2026, 14:05:11.204". */
export function date(s: string | null | undefined, precision: "m" | "ms" = "m"): string {
  if (!s) return "—";
  const d = new Date(s);
  if (Number.isNaN(d.getTime())) return s;
  const fine = `:${p2(d.getSeconds())}.${String(d.getMilliseconds()).padStart(3, "0")}`;
  const f = dateFormat();
  if (f) {
    if (precision === "m") return f.format(d);
    try {
      return f
        .formatToParts(d)
        .map((x) => (x.type === "minute" ? `${x.value}${fine}` : x.value))
        .join("");
    } catch {
      return f.format(d);
    }
  }
  return `${d.getFullYear()}-${p2(d.getMonth() + 1)}-${p2(d.getDate())} ${p2(d.getHours())}:${p2(d.getMinutes())}${precision === "ms" ? fine : ""}`;
}


/** A figure under a hundredth to two significant figures, written out however small: 0.0040, 0.00000026 (never
 * JavaScript's "2.6e-7", which `toPrecision` writes under a millionth). */
function small(v: number): string {
  const r = Number(v.toPrecision(2));
  return decimal(r, Math.min(20, Math.max(2, 1 - Math.floor(Math.log10(r)))));
}

/** An amount of money: two decimals, or two significant figures under a cent (0.0040 USD), never "<0.01". */
export function money(v: number, currency: string): string {
  return `${v < 0.01 && v > 0 ? small(v) : decimal(v, 2)} ${currency}`;
}

/** A length of time, the one way everywhere. As measured (the default):
 * 0.4 ms, 84 ms, 2.35 s, 41.2 s, 3 min 05 s, 2 h 05 min — the unit chosen
 * after rounding, so nothing reads "1000 ms" or "60.0 s". As an `age` (how
 * long ago, how old): whole and coarse, in the reader's words — now, 5 min,
 * 3 h, 86 d. As a `counter` (a run's time so far): 0:07, 12:40, 1:05:09.
 * No other function writes one. */
export function duration(v: number, as: "measured" | "age" | "counter" = "measured"): string {
  if (!Number.isFinite(v)) return "—";
  if (as === "age") {
    const m = Math.round(v / 60000);
    if (m < 1) return t("time.now");
    if (m < 60) return t("time.minutes", { n: m });
    const h = Math.round(m / 60);
    return h < 48 ? t("time.hours", { n: h }) : t("time.days", { n: count(Math.round(h / 24)) });
  }
  if (as === "counter") {
    const s = Math.max(0, Math.floor(v / 1000));
    const h = Math.floor(s / 3600);
    return h ? `${h}:${p2(Math.floor((s % 3600) / 60))}:${p2(s % 60)}` : `${Math.floor(s / 60)}:${p2(s % 60)}`;
  }
  const a = Math.abs(v);
  const g = UNIT_GAP;
  if (a === 0) return `0${g}ms`;
  if (a < 9.95) return `${decimal(v, 1)}${g}ms`;
  if (a < 999.5) return `${decimal(Math.round(v))}${g}ms`;
  if (a < 9995) return `${decimal(v / 1000, 2)}${g}s`;
  if (a < 59950) return `${decimal(v / 1000, 1)}${g}s`;
  const s = Math.round(a / 1000);
  const sign = v < 0 ? "−" : "";
  if (s < 3600) return `${sign}${Math.floor(s / 60)}${g}min ${p2(s % 60)}${g}s`;
  const m = Math.round(s / 60);
  return `${sign}${Math.floor(m / 60)}${g}h ${p2(m % 60)}${g}min`;
}

/** How long ago a moment was, as an age: "now", "5 min", "3 h", "86 d". */
export const since = (iso: string | null | undefined): number => (iso ? now() - new Date(iso).getTime() : Number.NaN);

/** A share as people read it: whole percents, "<1%" for a sliver, "0%" for none. */
export function percent(fraction: number): string {
  if (!Number.isFinite(fraction) || fraction === 0) return "0%";
  const r = Math.round(fraction * 100);
  if (r === 0) return fraction > 0 ? "<1%" : ">−1%";
  return `${r}%`;
}

export function pct(part: number, whole: number): string {
  return whole === 0 ? "0%" : percent(part / whole);
}

/** How many times over, to one decimal: "1.5" (the caller writes its "×"). */
export function factor(x: number): string {
  return Number.isFinite(x) ? decimal(x, 1) : "—";
}

/** So many a second, as a live counter reads: a decimal under ten, whole from there. */
export function rate(perSecond: number): string {
  return Number.isFinite(perSecond) ? (perSecond < 10 ? decimal(perSecond, 1) : count(Math.round(perSecond))) : "—";
}

/** A change from `a` to `b` as a signed share of `a`: "+12%", "−3%", "0%"
 * only for no change at all ("+<1%" for one too small to round). */
export function change(a: number, b: number): string {
  if (a === b) return "0%";
  if (a === 0) return "+∞";
  const sign = b > a ? "+" : "−";
  const r = Math.round((Math.abs(b - a) * 100) / Math.abs(a));
  return r === 0 ? `${sign}<1%` : `${sign}${r}%`;
}

/** The import on screen: when its log begins, by its own clock, and how long it is (ms); null for a program's run, whose
 * moments are said from its start. The run's header sets it (`RunHeader`); `moment`, `tick` and `cost` read it. */
export const logClock = signal<{ from: number; wallMs: number } | null>(null);
/** A moment of a log by its clock, in UTC as a log writes it: `12-09 12:34`, with seconds where the log is of an hour. */
const byLog = (c: { from: number; wallMs: number }, ms: number): string => {
  const iso = new Date(c.from + ms).toISOString();
  const at = c.wallMs < 3_600_000 ? iso.slice(11, 19) : iso.slice(11, 16);
  return c.wallMs < 24 * 3_600_000 ? at : `${iso.slice(5, 10)} ${at}`;
};
/** A moment in a run, in a sentence or a tooltip: from its start (`+230 ms`), a log's by its clock (`12-09 12:34 UTC`). */
export const moment = (ms: number): string => (logClock() ? `${byLog(logClock()!, ms)} UTC` : ms < 0 ? `−${duration(-ms)}` : `+${duration(ms)}`);
/** The same on an axis, where many stand in a row. */
export const tick = (ms: number): string => (logClock() ? byLog(logClock()!, ms) : moment(ms));

/** A cost as its figure and its unit apart: a run's requests often cost
 * thousandths of a cent, which read as a thousand runs' worth ("0.28" in
 * "USD per 1,000 runs"). Two costs in one unit can then be said with the
 * unit once. */
export function costParts(v: number, currency: string): { figure: string; unit: string; per1000: boolean } {
  if (!Number.isFinite(v) || v < 0) return { figure: "—", unit: currency, per1000: false };
  // (a log is no program's run: no "per 1,000 runs" of it)
  if (v > 0 && v < 0.01 && logClock()) return { figure: small(v), unit: currency, per1000: false };
  if (v > 0 && v < 0.01) {
    const k = v * 1000;
    // two significant figures under one (0.010 beside 0.0078, never 0.01 beside it), else two decimals
    return { figure: k < 1 ? small(k) : decimal(k, 2), unit: t("cost.unitPerThousand", { cur: currency }), per1000: true };
  }
  return { figure: decimal(v, 2), unit: currency, per1000: false };
}

/** A column of costs in one unit, said once in its title: the largest
 * decides it ("USD", or "USD per 1,000 runs" when every one is under a
 * cent), and every figure is in it. A figure under a hundredth of its unit
 * is written as `costParts` writes it, to two significant figures ("0.0072"):
 * one cost is written one way on a pane, never "<0.01" beside "0.0072". */
export function costColumn(values: number[], currency: string): { unit: string; figures: string[] } {
  const top = Math.max(0, ...values.filter(Number.isFinite));
  const per1000 = top > 0 && top < 0.01 && !logClock();
  const unit = per1000 ? t("cost.unitPerThousand", { cur: currency }) : currency;
  const figure = (v: number) => {
    if (!Number.isFinite(v) || v < 0) return "—";
    if (v === 0) return "0";
    const x = per1000 ? v * 1000 : v;
    return x < 0.01 ? small(x) : decimal(x, 2);
  };
  return { unit, figures: values.map(figure) };
}

/** What a run's requests cost, as people read it: "0.42 USD", or (under a
 * cent) "0.28 USD per 1,000 runs". */
export function cost(v: number, currency: string): string {
  const c = costParts(v, currency);
  // (a language says the figure and its unit in its own order)
  return c.per1000 ? t("cost.perThousand", { v: c.figure, cur: currency }) : `${c.figure} ${c.unit}`;
}

/** A moment on the reader's clock (its hour cycle: one clock everywhere, `hm`'s), to the precision its list
 * needs: `14:02` or `2:02 PM`, `14:02:11`, `14:02:11.204` or `2:02:11.204 PM` (operations and output). */
export function clock(iso: string, precision: "m" | "s" | "ms" = "ms"): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  // (a log's, as its charts and findings say them)
  if (logClock() && precision === "ms") return d.toISOString().slice(11, d.getUTCMilliseconds() ? 23 : 19);
  if (precision === "m") return hm(iso);
  const ss = p2(d.getSeconds());
  const s = dateFormat("seconds")?.format(d) ?? `${p2(d.getHours())}:${p2(d.getMinutes())}:${ss}`;
  if (precision === "s") return s;
  // the thousandths after the seconds, wherever the locale puts them (before "PM", after "上午 2:02")
  const ms = String(d.getMilliseconds()).padStart(3, "0");
  const at = s.search(new RegExp(`\\d[:.]${ss}(?![\\d:.])`));
  return at < 0 ? `${s}.${ms}` : `${s.slice(0, at + 4)}.${ms}${s.slice(at + 4)}`;
}

/** A long key cut in its middle, so the end that tells keys apart stays:
 * `slate/db/wal/…0000127.wal`. */
export function middle(text: string, max = 48): string {
  if (text.length <= max) return text;
  const tail = Math.ceil((max - 1) * 0.55);
  // no space left against the cut: "curl …$AWS", never "curl  … $AWS"
  return `${text.slice(0, max - 1 - tail).trimEnd()}…${text.slice(-tail).trimStart()}`;
}

/** Keys listed together, what they share said short: where they share a
 * long prefix and differ only at their end, the shared folders go to "…/"
 * and each keeps the folder it is in and what tells it apart
 * (`slate/db/wal/001.sst`, `slate/db/wal/002.sst` → `…/wal/001.sst`,
 * `…/wal/002.sst`). Keys that differ early, or one key, stay whole. */
export function shortKeys(keys: string[]): string[] {
  if (keys.length < 2) return keys;
  const split = keys.map((k) => k.split("/"));
  let shared = 0;
  const least = Math.min(...split.map((s) => s.length - 1));
  while (shared < least && split.every((s) => s[shared] === split[0][shared])) shared++;
  // keep the last shared folder: the place the keys are in
  const drop = shared - 1;
  if (drop < 1) return keys;
  return split.map((s) => `…/${s.slice(drop).join("/")}`);
}

/** The characters this locale groups thousands with and marks decimals with. */
export function separators(): { group: string; decimal: string } {
  const parts = new Intl.NumberFormat(locale()).formatToParts(12345.6);
  return {
    group: parts.find((p) => p.type === "group")?.value ?? ",",
    decimal: parts.find((p) => p.type === "decimal")?.value ?? ".",
  };
}
