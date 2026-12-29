// Where the time went and what to do about it: what the run's time was spent on (and its slowest requests'), what
// fixing each finding would save, and what more at once bought.

import { computed, signal, View } from "nsh";
import { Button as BaseButton } from "nsh/base";
import { Bar, Dot, Line, Plot, PlotAxis, PlotLabel, Rule } from "nsh/base/plot";
import { cost, count, duration, percent, rate } from "../../format";
import { t } from "../../i18n";
import { bytesRate } from "../../signals";
import type { Limit, Parts, Profile, RunView, Tail } from "../../types";
import { textual, SimpleTable } from "../kit";
import { pressedRow, AXIS_LABEL, axisName, BARS, ChartTip, CROSS_BAND, DASH, type Focus, FOCUS_RULE, GUTTER, HEADROOM, INACTIVE, LABEL, Legend, type LegendItem, MOTION, nearest, PLOT, ROW_FIGURE, rowsHeight, SPLIT_TONE, STROKE, TICK_ROOM, TIP, tipValue, ValueAxis } from "./system";

// --- what the run's time was spent on ------------------------------------------------

/** A part of where a run's time went, in the order a bar stacks them. */
export const SPLIT_KEYS = ["program", "firstByte", "transfer", "throttled", "failed", "unsplit"] as const;
export type SplitKey = (typeof SPLIT_KEYS)[number];
/** A bar of where some time went: its name, each part in ms, their sum, and the figure said at its end. */
export interface SplitRow {
  name: string;
  parts: Record<SplitKey, number>;
  total: number;
  figure: string;
}

const none = (): Record<SplitKey, number> => ({ program: 0, firstByte: 0, transfer: 0, throttled: 0, failed: 0, unsplit: 0 });
/** A run's parts (`Limit.parts`, `RunChange.limit`) as a bar's. */
export const partsOf = (x: Parts): Record<SplitKey, number> => ({ ...none(), program: x.programMs, firstByte: x.firstByteMs, transfer: x.transferMs, throttled: x.throttledMs, failed: x.failedMs });

/** The bars of what a run's time was spent on: the run's own (`limit.parts`, adding up to its time) and its slowest
 * requests' (`tail`: their own times, added up, split the same way). None where the run's times are not known. */
export function splitRows(limit: Limit | null | undefined, tail: Tail | null | undefined): SplitRow[] {
  const out: SplitRow[] = [];
  if (limit?.parts && (!limit.why || limit.why === "unheard")) {
    const parts = partsOf(limit.parts);
    const total = SPLIT_KEYS.reduce((n, k) => n + parts[k], 0);
    if (total > 0) out.push({ name: t("spent.run"), parts, total, figure: duration(limit.wallMs) });
  }
  if (tail && (tail.ms ?? 0) > 0 && tail.firstByteMs != null) {
    const parts = { ...none(), program: tail.programMs ?? 0, firstByte: tail.firstByteMs ?? 0, transfer: tail.transferMs ?? 0, failed: tail.failedMs ?? 0, unsplit: tail.unsplitMs ?? 0 };
    // (a request whose first byte is not recorded is counted whole as first bytes in `firstByteMs` too: once here)
    parts.firstByte = Math.max(0, parts.firstByte - parts.unsplit);
    const total = SPLIT_KEYS.reduce((n, k) => n + parts[k], 0);
    // (a bar all "not recorded" says nothing of where their time went: none)
    if (total > 0 && parts.unsplit < total) out.push({ name: t("spent.tail", { n: count(tail.requests) }), parts, total, figure: t("spent.tailFigure", { t: duration(tail.thresholdMs ?? 0) }) });
  }
  return out;
}

/** Two runs' bars, before and after (`RunChange.limit`), on one scale of ms: each its time, split. */
export function changeSplitRows(limit: [Parts, Parts]): SplitRow[] {
  return limit.map((x, i) => {
    const parts = partsOf(x);
    const total = SPLIT_KEYS.reduce((n, k) => n + parts[k], 0);
    return { name: t(i === 0 ? "profile.before" : "profile.after"), parts, total, figure: duration(total) };
  });
}

/** The run as it was, and as it would be on a store as far as S3 is (`why.atStore`, modelled), on one scale of ms: the
 * program's own time, and waiting for the store. None where the store was as far already. */
export function atStoreSplit(v: Pick<RunView, "why" | "limit">): SplitRow[] {
  const far = v.why?.atStore;
  if (!far) return [];
  const own = Math.max(0, far.wallMs - far.waitingMs);
  const row = (name: string, waiting: number): SplitRow => ({ name, parts: { ...none(), program: own, firstByte: waiting }, total: own + waiting, figure: duration(own + waiting) });
  const here = v.limit?.wallMs ? [row(t("atStore.here"), Math.max(0, v.limit.wallMs - own))] : [];
  return [...here, row(t("atStore.there", { ms: duration(far.firstByteMs) }), far.waitingMs)];
}

/** A bar's largest part, and its share. */
const largest = (r: SplitRow): { key: SplitKey; share: number } => {
  const key = SPLIT_KEYS.reduce((m, k) => (r.parts[k] > r.parts[m] ? k : m), SPLIT_KEYS[0]);
  return { key, share: r.total > 0 ? r.parts[key] / r.total : 0 };
};

/** What the bars say: each one's largest part, its share and its time. */
export function splitSaid(rows: SplitRow[]): string {
  return rows
    .map((r) => {
      const l = largest(r);
      return t("spent.text", { what: r.name, part: t(`spent.${l.key}`).toLowerCase(), pct: percent(l.share), time: duration(r.parts[l.key]) });
    })
    .join(" · ");
}

/** The parts the bars hold, named: for a legend. */
export const splitLegend = (rows: SplitRow[]): LegendItem[] => SPLIT_KEYS.filter((k) => rows.some((r) => r.parts[k] > 0)).map((k) => ({ label: t(`spent.${k}`), swatch: SPLIT_TONE[k].swatch }));

/** Where time went, a bar each across: each part in its tone, stacked. `share`: every bar to its own whole (a run's
 * time and its slowest requests' are not one length); else one scale of ms for every bar (two runs, before and
 * after). The bar's figure stands past its end. */
export function TimeSplit(props: { rows: SplitRow[]; share?: boolean }) {
  const scale = (r: SplitRow, k: SplitKey) => (props.share ? (r.total > 0 ? (100 * r.parts[k]) / r.total : 0) : r.parts[k]);
  const rows = computed(() => props.rows.map((r) => ({ ...r, ...Object.fromEntries(SPLIT_KEYS.map((k) => [k, scale(r, k)])), end: props.share ? 100 : r.total })));
  const top = () => Math.max(1e-9, ...rows().map((r) => r.end)) * 1.35;
  const hovered = signal<number | null>(null);
  const label = () => splitSaid(props.rows);
  const tip = () => {
    const r = hovered() === null ? null : props.rows[hovered()!];
    return r ? { title: `${r.name} · ${r.figure}`, lines: SPLIT_KEYS.filter((k) => r.parts[k] > 0).map((k) => `${t(`spent.${k}`)} ${percent(r.parts[k] / r.total)} · ${duration(r.parts[k])}`) } : null;
  };
  return (
    <If
      when={!textual()}
      else={<SimpleTable columns={[t("spent.bar"), ...SPLIT_KEYS.filter((k) => props.rows.some((r) => r.parts[k] > 0)).map((k) => t(`spent.${k}`))]} rows={props.rows.map((r) => [`${r.name} · ${r.figure}`, ...SPLIT_KEYS.filter((k) => props.rows.some((x) => x.parts[k] > 0)).map((k) => `${percent(r.parts[k] / r.total)} · ${duration(r.parts[k])}`)])} />}
    >
      <Plot
        testID="time-split"
        data={rows()}
        yScale={{ type: "band", ...BARS.rows }}
        xScale={{ type: "linear", domain: [0, top()] }}
        accessibilityLabel={label()}
        accessibilityValue={tipValue(tip())}
        appearGeneration={1}
        motion={MOTION}
        crossLineClass={CROSS_BAND}
        tooltipPlacement="pointer"
        tooltipOffset={10}
        tooltipContent={<ChartTip tip={tip()} />}
        onHoverChange={({ index }) => hovered.set(index)}
        class={GUTTER}
        style={{ height: rowsHeight(rows().length) }}
      >
        <Bar value="program" stack="t" class={SPLIT_TONE.program.fill} inactiveOpacity={INACTIVE} />
        <Bar value="firstByte" stack="t" class={SPLIT_TONE.firstByte.fill} inactiveOpacity={INACTIVE} />
        <Bar value="transfer" stack="t" class={SPLIT_TONE.transfer.fill} inactiveOpacity={INACTIVE} />
        <Bar value="throttled" stack="t" class={SPLIT_TONE.throttled.fill} inactiveOpacity={INACTIVE} />
        <Bar value="failed" stack="t" class={SPLIT_TONE.failed.fill} inactiveOpacity={INACTIVE} />
        <Bar value="unsplit" stack="t" class={SPLIT_TONE.unsplit.fill} cornerRadii={TIP.across} inactiveOpacity={INACTIVE} />
        {/* each bar's figure past its end, on the row's own line */}
        <PlotLabel class={LABEL.figure} texts={rows().map((r, i) => ({ text: r.figure, x: r.end, y: i, align: "left" as const, class: ROW_FIGURE }))} />
        <PlotAxis placement="left" format={(i) => axisName(rows()[i]?.name ?? "")} labelClass={AXIS_LABEL} />
      </Plot>
    </If>
  );
}

// --- what fixing each finding would save ---------------------------------------------

/** A finding's saving, as a bar: its number in the plan and headline, what it saves in the chart's measure (held
 * within its modelled range, as Rust holds it), and that range. */
export interface SavingRow {
  name: string;
  value: number;
  low?: number;
  high?: number;
  /** its share of the run's time (a saving of time) */
  share?: number;
  figure: string;
  all?: boolean;
  /** the diagnosis it is of, by its place in the plan (none: all of them) */
  index?: number;
}
/** What the bars are of: time saved where the run's times are known, else money, else requests. */
export type SavingMeasure = "ms" | "cost" | "requests";

/** A saving said in its measure. */
const savedSaid = (v: number, measure: SavingMeasure, currency: string) => (measure === "ms" ? duration(v) : measure === "cost" ? cost(v, currency) : t("run.bandRequests", { n: v }));

/** The bars of what each fix saves, from the run's diagnoses (in their plan's order and number) and what acting on
 * them all saves (`all`), in one measure: the time where any saves time, else the money, else the requests. A
 * saving of time is held within its modelled range (`Range::bound`: a bar never stands outside its whisker). */
export function savingRows(
  ds: { name: string; savesMs?: number; savesCost?: number; savesRequests?: number; simulated?: { low: number; high: number }; index?: number }[],
  wallMs: number,
  timed: boolean,
  currency: string,
  all?: { ms?: number; cost?: number; requests?: number; simulated?: { low: number; high: number } } | null,
): { measure: SavingMeasure; rows: SavingRow[] } {
  const measure: SavingMeasure = timed && ds.some((d) => (d.savesMs ?? 0) > 0) ? "ms" : ds.some((d) => (d.savesCost ?? 0) > 0) ? "cost" : "requests";
  const of = (d: { savesMs?: number; savesCost?: number; savesRequests?: number; ms?: number; cost?: number; requests?: number; simulated?: { low: number; high: number } }, name: string, isAll?: boolean): SavingRow | null => {
    const raw = measure === "ms" ? (d.savesMs ?? d.ms ?? 0) : measure === "cost" ? (d.savesCost ?? d.cost ?? 0) : (d.savesRequests ?? d.requests ?? 0);
    const r = measure === "ms" ? d.simulated : undefined;
    const value = r ? Math.min(Math.max(raw, r.low), Math.max(r.high, r.low)) : raw;
    if (!(value > 0)) return null;
    const share = measure === "ms" && wallMs > 0 ? value / wallMs : undefined;
    return { name, value, low: r?.low, high: r ? Math.max(r.high, r.low) : undefined, share, figure: [savedSaid(value, measure, currency), share !== undefined ? percent(share) : ""].filter(Boolean).join(" · "), all: isAll };
  };
  const rows = ds.flatMap((d) => {
    const r = of(d, d.name);
    return r ? [{ ...r, ...(d.index !== undefined ? { index: d.index } : {}) }] : [];
  });
  const whole = all && rows.length > 1 ? of(all, t("saves.all"), true) : null;
  return { measure, rows: whole ? [...rows, whole] : rows };
}

/** What fixing each saves, said: the one that saves the most, and all of them. */
export function savingSaid(s: { measure: SavingMeasure; rows: SavingRow[] }, currency: string): string {
  const each = s.rows.filter((r) => !r.all);
  if (!each.length) return "";
  const top = each.reduce((m, r) => (r.value > m.value ? r : m), each[0]);
  const whole = s.rows.find((r) => r.all);
  return [t("saves.text", { what: top.name, saved: top.figure }), whole ? t("saves.textAll", { saved: savedSaid(whole.value, s.measure, currency) }) : ""].filter(Boolean).join(" · ");
}

/** What fixing each finding would save: a bar each, in the plan's order, its modelled range a whisker over it where
 * the run was replayed without its requests, and its share of the run's time past it; all of them last. With
 * `onOpen`, a bar pressed opens its finding (with Return, the one that saves the most). */
export function FixSavings(props: { saving: { measure: SavingMeasure; rows: SavingRow[] }; currency: string; onOpen?: (index: number) => void }) {
  const rows = () => props.saving.rows;
  const top = computed(() => Math.max(1e-12, ...rows().map((r) => Math.max(r.value, r.high ?? 0))) * 1.45);
  const hovered = signal<number | null>(null);
  const label = () => savingSaid(props.saving, props.currency);
  const tip = () => {
    const r = hovered() === null ? null : rows()[hovered()!];
    return r ? { title: r.name, lines: [r.figure, ...(r.low !== undefined && r.high !== undefined ? [t("saves.range", { a: duration(r.low), b: duration(r.high) })] : []), ...(props.onOpen && r.index !== undefined ? [t("saves.press")] : [])] } : null;
  };
  /** A bar pressed (under the pointer; with Return, the one that saves the most): its finding (all of them: none). */
  const press = () => {
    const i = pressedRow(hovered(), rows(), (r) => (r.all ? -1 : r.value));
    const r = i === null ? null : rows()[i];
    if (r?.index !== undefined) props.onOpen?.(r.index);
  };
  const plot = () => (
    <Plot
      testID="fix-savings"
      data={rows()}
      yScale={{ type: "band", ...BARS.rows }}
      xScale={{ type: "linear", domain: [0, top()] }}
      accessibilityLabel={label()}
      accessibilityValue={tipValue(tip())}
      appearGeneration={1}
      motion={MOTION}
      crossLineClass={CROSS_BAND}
      tooltipPlacement="pointer"
      tooltipOffset={10}
      tooltipContent={<ChartTip tip={tip()} />}
      onHoverChange={({ index }) => hovered.set(index)}
      class={GUTTER}
      style={{ height: rowsHeight(rows().length) }}
    >
      {/* (SIDE_BY_SIDE.saves: the bar and its whisker) */}
      <Bar value="value" class="fill-chart-1" cornerRadii={TIP.across} inactiveOpacity={INACTIVE} stagger={0.3} />
      <Rule base={(r: SavingRow) => (r.low ?? (undefined as unknown as number))} value={(r: SavingRow) => (r.high ?? (undefined as unknown as number))} class={`stroke-muted-foreground/60 ${STROKE.link}`} inactiveOpacity={INACTIVE} />
      <PlotLabel class={LABEL.figure} texts={rows().map((r, i) => ({ text: r.figure, x: Math.max(r.value, r.high ?? 0), y: i, align: "left" as const, class: ROW_FIGURE }))} />
      <PlotAxis placement="left" format={(i) => axisName(rows()[i]?.name ?? "")} labelClass={AXIS_LABEL} />
    </Plot>
  );
  return (
    <If when={!textual()} else={<SimpleTable columns={[t("saves.fix"), t("saves.saves")]} rows={rows().map((r) => [r.name, r.figure])} />}>
      <View class="gap-2">
        {/* a press opens a finding where there is one to open (the app's); the shared viewer's is the chart alone, not
            a dimmed button */}
        <If when={!!props.onOpen} else={plot()}>
          <BaseButton testID="fix-savings-press" accessibilityLabel={label()} onPress={press} class="rounded-(--radius)">
            {plot()}
          </BaseButton>
        </If>
        <Legend gutter items={[{ label: t(`saves.basis.${props.saving.measure}`), swatch: "bg-chart-1" }, ...(rows().some((r) => r.low !== undefined) ? [{ label: t("saves.modelled"), swatch: "border-muted-foreground/60", line: "solid" as const }] : [])]} />
      </View>
    </If>
  );
}

// --- what more at once bought ---------------------------------------------------------

/** A slice of the run as the saturation chart draws it: how many were in flight on average (`x`), what it got done
 * a second (`y`: requests, or bytes), its moment and requests. */
export interface SatPoint {
  tMs: number;
  x: number;
  y: number;
  n: number;
  /** of its requests, those the store throttled (503 SlowDown, 429): the store pushing back */
  throttled: number;
}
/** Whether more at once bought more: `rises` (throughput grew with it), `flat` (from `knee` at once it held near
 * `level`), `narrow` (about the same many at once throughout: too little change to tell). */
export interface Saturation {
  points: SatPoint[];
  bytes: boolean;
  /** what one more in flight bought, at the slices' median: the reference line's slope */
  slope: number;
  verdict: "rises" | "flat" | "narrow" | null;
  knee?: number;
  level?: number;
}
/** The fewest slices a verdict is read of. */
const SAT_LEAST = 6;
const median = (xs: number[]) => {
  const s = [...xs].sort((a, b) => a - b);
  return s.length ? s[Math.floor((s.length - 1) / 2)] : 0;
};

/** Each slice that sent requests as a point (its mean in flight, what it got done a second: requests, or with
 * `bytes` the bytes each way), and what they say: whether more at once bought more. Every request is in it (the
 * profile's counts, never its samples); a run written before 37.0 has no mean in flight a slice, and none. */
export function saturationOf(p: Pick<Profile, "rate" | "binMs" | "startMs" | "wallMs">, bytes: boolean): Saturation {
  const end = p.startMs + p.wallMs;
  const points: SatPoint[] = p.rate.flatMap((b) => {
    const n = b.ok + b.miss + b.client + b.server;
    const x = b.meanInFlight ?? 0;
    const span = Math.min(b.tMs + p.binMs, end) - b.tMs;
    if (n === 0 || !(x > 0) || !(span > 0)) return [];
    const done = bytes ? (b.bytesUp ?? 0) + (b.bytesDown ?? 0) : n;
    return [{ tMs: b.tMs, x, y: (done * 1000) / span, n, throttled: b.throttled ?? 0 }];
  });
  const slope = median(points.map((q) => q.y / q.x));
  if (points.length < SAT_LEAST) return { points, bytes, slope, verdict: null };
  const by = [...points].sort((a, b) => a.x - b.x);
  const third = Math.max(1, Math.floor(by.length / 3));
  const lo = by.slice(0, third);
  const hi = by.slice(-third);
  const xr = median(hi.map((q) => q.x)) / Math.max(1e-9, median(lo.map((q) => q.x)));
  if (xr < 1.5) return { points, bytes, slope, verdict: "narrow", knee: median(points.map((q) => q.x)) };
  const level = median(hi.map((q) => q.y));
  const yr = level / Math.max(1e-9, median(lo.map((q) => q.y)));
  // throughput that grew three quarters as fast as what was in flight rose with it; less, it held
  if (yr >= 0.75 * xr) return { points, bytes, slope, verdict: "rises" };
  const knee = by.find((q) => q.y >= 0.9 * level)?.x ?? median(hi.map((q) => q.x));
  return { points, bytes, slope, verdict: "flat", knee, level };
}

/** A throughput said: requests a second, or bytes. */
const throughputOf = (v: number, bytes: boolean) => (bytes ? bytesRate(v) : t("saturation.perSecond", { n: rate(v) }));

/** What the saturation chart says: whether more at once bought more, and from where it did not. */
export function saturationSaid(s: Saturation): string {
  const verdict = saturationVerdict(s);
  // where the store pushed back: how many it throttled, from how many at once (the fewest of a slice it did so in)
  const pushed = s.points.filter((q) => q.throttled > 0);
  const back = pushed.length ? t("saturation.throttledFrom", { n: count(pushed.reduce((n, q) => n + q.throttled, 0)), at: count(Math.round(Math.min(...pushed.map((q) => q.x)) * 10) / 10) }) : "";
  return [verdict, back].filter(Boolean).join(" · ");
}

function saturationVerdict(s: Saturation): string {
  const at = (x: number) => count(Math.round(x * 10) / 10);
  if (s.verdict === "flat") return t(s.bytes ? "saturation.flatBytes" : "saturation.flat", { n: at(s.knee ?? 0), rate: throughputOf(s.level ?? 0, s.bytes) });
  if (s.verdict === "rises") return t(s.bytes ? "saturation.risesBytes" : "saturation.rises");
  if (s.verdict === "narrow") return t("saturation.narrow", { n: at(s.knee ?? 0) });
  return "";
}

/** Did more at once mean more done? A dot a slice: how many were in flight on average across, what it got done a
 * second up; dashed through the origin, every request in flight as fast as the slices' median one. Dots that climb
 * along the line: more at once bought more; dots that level off: a limit past the program (its pool, the store, the
 * network). A slice's dot sets the pane's moment. */
export function Saturation(props: { saturation: Saturation; binMs: number; focus?: Focus }) {
  const s = () => props.saturation;
  const xTop = () => Math.max(1, ...s().points.map((q) => q.x)) * 1.08;
  const yTop = computed(() => Math.max(1e-9, ...s().points.map((q) => q.y)));
  const reference = computed(() => {
    const x = Math.min(xTop(), (yTop() * HEADROOM.plot) / Math.max(s().slope, 1e-12));
    return [
      { x: 0, y: 0 },
      { x, y: x * s().slope },
    ];
  });
  const hovered = signal<number | null>(null);
  const tip = () => {
    const q = hovered() === null ? null : s().points[hovered()!];
    return q ? { title: `+${duration(q.tMs)}`, lines: [t("saturation.line", { n: count(Math.round(q.x * 10) / 10), rate: throughputOf(q.y, s().bytes) }), [t("runs.requestsN", { n: q.n }), q.throttled > 0 ? t("saturation.throttledN", { n: q.throttled }) : ""].filter(Boolean).join(" · ")] } : null;
  };
  return (
    <Plot
      testID="saturation"
      data={s().points}
      x="x"
      xScale={{ type: "linear", domain: [0, xTop()] }}
      yScale={{ type: "linear", domain: [0, yTop() * HEADROOM.plot] }}
      accessibilityLabel={saturationSaid(s())}
      accessibilityValue={tipValue(tip())}
      motion={MOTION}
      tooltipPlacement="pointer"
      tooltipOffset={10}
      tooltipContent={<ChartTip tip={tip()} />}
      onHoverChange={({ index }) => {
        hovered.set(index);
        props.focus?.set(index === null ? null : s().points[index].tMs + props.binMs / 2);
      }}
      class={`${TICK_ROOM} ${PLOT}`}
    >
      <Line data={reference()} x="x" y="y" curve="linear" class={`stroke-muted-foreground/60 ${STROKE.hair}`} style={{ strokeDasharray: DASH.reference }} hoverDotClass="hidden" />
      <Dot value="y" r={3} hitRadius={6} class="fill-chart-1" inactiveOpacity={INACTIVE} hoverDotClass="size-2 rounded-full border border-card bg-foreground" />
      {/* a slice the store throttled in: a ring round its dot, in the throttle's tone (the store pushing back, where
          more at once stopped buying more) */}
      <Dot value={(q: SatPoint) => (q.throttled > 0 ? q.y : (undefined as unknown as number))} r={6} class={`fill-transparent stroke-status-throttled ${STROKE.line}`} inactiveOpacity={INACTIVE} hoverDotClass="hidden" />
      {/* the slice another chart's pointer rests on */}
      <Rule value={(_, i) => (hovered() === null && i === nearest(s().points, props.focus?.() ?? null) ? yTop() * HEADROOM.plot : (undefined as unknown as number))} base={0} class={FOCUS_RULE} />
      <PlotAxis tickValues={atOnceTicks(xTop())} format={(v) => (v === 0 ? "0" : t("saturation.atOnce", { n: count(v) }))} labelClass={LABEL.bucket} />
      <ValueAxis peak={yTop()} say={(v) => throughputOf(v, s().bytes)} />
    </Plot>
  );
}

/** The saturation chart's legend: the slices, the line of every request as fast as the median, and the ring of a
 * slice the store throttled in, where one was. */
export const saturationLegend = (s?: Saturation): LegendItem[] => [
  { label: t("saturation.slice"), swatch: "bg-chart-1" },
  { label: t("saturation.reference"), swatch: "border-muted-foreground/60", line: "dashed" },
  ...(s?.points.some((q) => q.throttled > 0) ? [{ label: t("saturation.throttled"), swatch: "bg-status-throttled" }] : []),
];

/** The whole numbers of requests at once the saturation chart's axis names, from 0 to under `top`: every one up to
 * five, else every 2, 5, 10… so there are four to six. */
export function atOnceTicks(top: number): number[] {
  const last = Math.floor(top);
  const step = [1, 2, 5, 10, 20, 50, 100, 200, 500, 1000].find((k) => last / k <= 5) ?? Math.ceil(last / 5);
  return Array.from({ length: Math.floor(last / step) + 1 }, (_, i) => i * step);
}
