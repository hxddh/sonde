// Latency: how long requests took — over the run, every one of them,
// by kind, as a distribution, the first byte against the rest, chains, and
// where the time went.

import { computed, signal, Text, token, View } from "nsh";
import { Button as BaseButton } from "nsh/base";
import { Area, Bar, Dot, Grid, Line, Plot, PlotAxis, PlotLabel, Rule, Cell } from "nsh/base/plot";
import { bytes, cost, count, duration, moment, percent, transfer } from "../../format";
import { t } from "../../i18n";
import type { Profile, Signals } from "../../types";
import { FEW } from "../../signals";
import { SPLIT_TONE, pressedRow, ChartNote, AXIS_LABEL, CROSS_BAND, CROSS_LINE, ChartTip, type Focus, GUTTER, GUTTER_CHARS, GUTTER_SCALE, GUTTER_SCALE_END, INACTIVE, LABEL, Legend, MOTION, NoneInStretch, PITCH, PLOT, ROW_FIGURE, ROW_FIGURE_BEFORE, ROW_LABEL, TICK_ROOM, axisName, decades, groupName, injectedLegend, log10, nearest, pct, rowsHeight, tipValue, toneOf, tones, tail, type LegendItem, OUTCOMES, TimeAxis, ValueAxis, runSpan, BARS, DASH, FOCUS_RULE, GRID, HEADROOM, STRIP, STROKE, TIP, CELLS, HOVER, sinceTick, slotMs, sliceAt, Budget, budgetTop, HEAT_RAMP, ZERO_SLIVER, runsOf, inRun } from "./system";
import { textual, SimpleTable, TEXT } from "../kit";
import { fewMark, kindRates, latencySaid, requestsIn, scatterSaid, type KindRate } from "./answers";

/** The two tones of latency's bands: the body of the requests (median to
 * p95) and their tail (p95 to p99). */
export const LATENCY_FILL = { body: "fill-latency-body", tail: "fill-latency-tail" } as const;
/** What the bands stand for, for a frame's legend. */
/** Requests in a slice of the profile. */
const inSlice = (b: Profile["rate"][number]) => b.ok + b.miss + b.client + b.server;
/** Whether a slice's p95 and p99 are drawn: of `FEW` requests or more (in a slice of two, its "p95" is its slower
 * request, and a spike of it says nothing of a tail). */
const tells = (b: Profile["rate"][number]) => inSlice(b) >= FEW;
/** Whether any slice has a tail to draw: enough requests, and a p99 past its p95. */
export const hasTail = (profile: Profile): boolean => profile.rate.some((b) => tells(b) && b.p99Ms > b.p95Ms + 1e-9);
/** The bands' legend: the tail is named where one is drawn; where no slice has one, that is said in its place; the run
 * before's median where a line of it is drawn in the time shown (`domainMs`, else the whole run). */
export const latencyLegend = (profile?: Profile, before?: Profile | null, domainMs?: [number, number] | null): LegendItem[] => [
  { label: t("latencyTime.p50"), swatch: "border-foreground", line: "solid" },
  ...(profile && before && beforeLinesOf(before, domainMs ?? runSpan(profile, profile.rate.length)).length > 0 ? [{ label: t("latencyTime.before"), swatch: "border-muted-foreground/70", line: "dashed" as const }] : []),
  ...(profile?.slowed?.length ? [{ label: t("latencyTime.slowedLine", { what: `${profile.slowed[0].kind} ${profile.slowed[0].place}` }), swatch: "border-status-client", line: "solid" as const }] : []),
  ...(!profile || profile.rate.some(tells) ? [{ label: t("latencyTime.p95"), swatch: "bg-latency-body" }] : []),
  ...(!profile || hasTail(profile) ? [{ label: t("latencyTime.p99"), swatch: "bg-latency-tail" }] : []),
];

/** The fewest requests a slice of latency's bands is drawn of, where two slices or more have as many. */
export const SLICE_LEAST = 3;
/** The fewest requests a slice of `p` is drawn of on latency's bands: `SLICE_LEAST`, or one where fewer than two slices
 * have that many (a run of a request or two a slice is drawn whole). */
export const bandLeast = (p: Pick<Profile, "rate">) => (p.rate.filter((b) => inSlice(b) >= SLICE_LEAST).length >= 2 ? SLICE_LEAST : 1);

/** The fewest requests a point of the median line is of: neighbouring slices are joined until they hold as many. */
export const MEDIAN_LEAST = 5;
/** Empty slices that end a window of the median line: a pause in the run is a gap, never bridged. */
const PAUSE = 3;
/** A point of the median line: the median of the requests of the slices `from`–`to`, at their middle. */
export type MedianPoint = { tMs: number; p50Ms: number; n: number; from: number; to: number };

/** The median over the run, honestly smoothed: where every request is a sample (a run of 4000 or fewer), slices are
 * joined in order until they hold `MEDIAN_LEAST` requests, and each window's point is the median of its own requests
 * (nearest rank, as every figure); a window does not reach over a pause of `PAUSE` empty slices, and one left short
 * of `MEDIAN_LEAST` is not drawn (its requests stay in the heat map and the scatter). Where the samples are not
 * every request, each slice of enough (`bandLeast`) is its own point, its own median. */
export function medianPoints(p: Pick<Profile, "rate" | "samples" | "binMs">): MedianPoint[] {
  const rows = p.rate;
  const total = rows.reduce((k, b) => k + inSlice(b), 0);
  if (p.samples.length < total || total === 0) {
    const least = bandLeast(p);
    return rows.flatMap((b, i) => (inSlice(b) >= least ? [{ tMs: b.tMs, p50Ms: b.p50Ms, n: inSlice(b), from: i, to: i }] : []));
  }
  const windows: { from: number; to: number; n: number }[] = [];
  let open: { from: number; to: number; n: number } | null = null;
  rows.forEach((b, i) => {
    const n = inSlice(b);
    if (n === 0) return;
    if (open && i - open.to - 1 >= PAUSE) open = null;
    if (!open) windows.push((open = { from: i, to: i, n: 0 }));
    open.to = i;
    open.n += n;
    if (open.n >= MEDIAN_LEAST) open = null;
  });
  // a short window at the end of a stretch joins the one before it when no pause is between
  for (let k = windows.length - 1; k > 0; k--) {
    const [a, b] = [windows[k - 1], windows[k]];
    if (b.n < MEDIAN_LEAST && b.from - a.to - 1 < PAUSE) windows.splice(k - 1, 2, { from: a.from, to: b.to, n: a.n + b.n });
  }
  // a run too small for any full window: each window as it is (nothing would be drawn otherwise)
  const full = windows.some((w) => w.n >= MEDIAN_LEAST) ? windows.filter((w) => w.n >= MEDIAN_LEAST) : windows;
  return full.map((w) => {
    const [a, b] = [rows[w.from].tMs, rows[w.to].tMs + p.binMs];
    const ms = p.samples.filter((x) => x.tMs >= a && x.tMs < b).map((x) => x.ms).sort((x, y) => x - y);
    const p50Ms = ms.length ? ms[Math.max(1, Math.ceil(ms.length / 2)) - 1] : rows[w.from].p50Ms;
    return { tMs: (rows[w.from].tMs + rows[w.to].tMs) / 2, p50Ms, n: w.n, from: w.from, to: w.to };
  });
}

/** A point of a slowed folder's own median. */
type SlowPoint = NonNullable<Profile["slowed"]>[number]["points"][number];

/** The median line's points in stretches: a new one after a pause of `PAUSE` empty slices or more. */
export const medianRuns = (points: MedianPoint[]): MedianPoint[][] =>
  points.reduce<MedianPoint[][]>((out, x, i) => {
    if (i > 0 && x.from - points[i - 1].to - 1 < PAUSE) out[out.length - 1].push(x);
    else out.push([x]);
    return out;
  }, []);

/** The run before's median lines, as smoothed, within the time `d` shown (its own start is this one's: 0 on one axis). */
const beforeLinesOf = (before: Pick<Profile, "rate" | "samples" | "binMs">, d: [number, number]) => medianRuns(medianPoints(before).filter((x) => x.tMs >= d[0] && x.tMs <= d[1]));

/** How long requests took over the run, on a log scale (a decade a step, as the scatter's): the median a line,
 * the band from it to p95 and the band on to p99 where a slice has `FEW` requests or more; slices without requests
 * leave a gap. */
export function LatencyBand(props: { profile: Profile; class?: string; testID?: string; domainMs?: [number, number] | null; focus?: Focus; /** on the board: its time axis under it */ axis?: boolean; /** the program's run before this one: its median, dashed, from its own start (before → after on one axis) */ before?: Profile | null }) {
  // every slice, so one without requests leaves a gap rather than a line across it
  const rows = () => props.profile.rate;
  // the median a point a window of `MEDIAN_LEAST` requests or more (one request's luck is no spike of the line);
  // each stretch between pauses its own line, each run of slices with a tail its own bands: never joined across a gap
  const points = computed(() => medianPoints(props.profile));
  const lines = computed(() => medianRuns(points()));
  const lg = (ms: number) => log10(Math.max(ms, 0.01));
  const bands = () => runsOf(rows(), tells);
  // the run before's median, as smoothed, within the time shown (its own start is this one's: 0 on one axis)
  const beforeLines = () => (props.before ? beforeLinesOf(props.before, domain()) : []);
  // a folder a log's finding says got slower: its own median, and where its slow time begins and ends
  const slowed = () => props.profile.slowed?.[0];
  const slowLine = () => inView(slowed()?.points ?? []);
  const edges = () => (slowed() ? [slowed()!.fromMs, ...(slowed()!.still ? [] : [slowed()!.toMs])] : []);
  // the scale of what is shown: the zoomed stretch's points and tails only
  const inView = <T extends { tMs: number }>(xs: T[]) => {
    const d = props.domainMs;
    return d ? xs.filter((b) => b.tMs >= d[0] && b.tMs < d[1]) : xs;
  };
  const domain = (): [number, number] => props.domainMs ?? runSpan(props.profile, props.profile.rate.length);
  // from under the fastest median to over the slowest drawn: a decade at least
  const yRange = computed((): [number, number] => {
    const v = [...inView(points()), ...beforeLines().flat(), ...slowLine()];
    const tails = inView(rows().filter(tells));
    const lo = lg(Math.min(...v.map((b) => b.p50Ms), ...tails.map((b) => b.p50Ms), 1e9));
    const hi = lg(Math.max(...v.map((b) => b.p50Ms), ...tails.map((b) => b.p99Ms), 0.01));
    const spare = Math.max(0, 1 - (hi - lo)) / 2;
    return [lo - spare - 0.1, hi + spare + 0.15];
  });
  // a decade's line and its words (1 ms, 10 ms…); a scale under a decade wide names its two ends
  const ticks = () => {
    const [a, b] = yRange();
    return decades(Math.ceil(a - 1e-9), b).filter((d) => d >= a && d <= b);
  };
  const hovered = signal<number | null>(null);
  // what a screen reader hears of it: the stretch shown, and its last slice
  // the stretch shown, then its last slice with a tail ("now")
  const label = () => {
    const last = [...rows()].reverse().find(tells);
    const now = last ? t("band.text", { p50: duration(last.p50Ms), p95: duration(last.p95Ms), p99: duration(last.p99Ms) }) : "";
    return [latencySaid(props.profile, props.domainMs ? [sliceAt(props.profile, props.domainMs[0]), sliceAt(props.profile, props.domainMs[1] - 1e-9)] : null), now].filter(Boolean).join(" ");
  };
  const tip = () => {
    const b = hovered() === null ? null : rows()[hovered()!];
    if (!b || inSlice(b) === 0) return null;
    // a slice with a tail: its own figures; else the window its median point is of (its stretch and its requests),
    // or, in none, how many
    if (tells(b)) return { title: moment(b.tMs), lines: [t("band.line", { p50: duration(b.p50Ms), p95: duration(b.p95Ms), p99: duration(b.p99Ms) }), t("runs.requestsN", { n: inSlice(b) })] };
    const w = points().find((x) => hovered()! >= x.from && hovered()! <= x.to);
    if (!w) return { title: moment(b.tMs), lines: [t("runs.requestsN", { n: inSlice(b) })] };
    return { title: `${moment(rows()[w.from].tMs)} – ${moment(rows()[w.to].tMs + props.profile.binMs)}`, lines: [t("band.lineFew", { p50: duration(w.p50Ms) }), t("runs.requestsN", { n: w.n })] };
  };
  return (
    // (one point is drawn too, as its dot: a run of one full window, a zoom of a few requests)
    <If when={points().length > 0}>
      <Plot
        testID={props.testID ?? "latency-band"}
        data={rows()}
        x="tMs"
        xScale={{ type: "linear", domain: domain() }}
        yScale={{ type: "linear", domain: yRange() }}
        accessibilityLabel={label()}
        accessibilityValue={tipValue(tip())}
        motion={MOTION}
        crossLineClass={CROSS_LINE}
        tooltipPlacement="pointer"
        tooltipOffset={10}
        tooltipContent={<ChartTip tip={tip()} />}
        onHoverChange={({ index }) => {
          hovered.set(index);
          props.focus?.set(index === null ? null : rows()[index].tMs);
        }}
        // the scale's room at its start: bands and the heat map beside it (one card) start at one edge
        class={`${GUTTER_SCALE} ${props.class ?? STRIP}`}
      >
        <Grid y={ticks()} class={GRID} />
        {/* straight between slices: a curve would show values no request had */}
        {/* two tones that tell apart from each other and from the card, in light and in dark
            (lint-charts checks their contrast): the body of the requests, and their tail */}
        <Each of={bands()}>
          {(run) => (
            <>
              <Area y0={(b: Profile["rate"][number], i: number) => inRun(run(), i, lg(b.p95Ms))} y1={(b: Profile["rate"][number], i: number) => inRun(run(), i, lg(b.p99Ms))} curve="linear" class={LATENCY_FILL.tail} />
              <Area y0={(b: Profile["rate"][number], i: number) => inRun(run(), i, lg(b.p50Ms))} y1={(b: Profile["rate"][number], i: number) => inRun(run(), i, lg(b.p95Ms))} curve="linear" class={LATENCY_FILL.body} />
            </>
          )}
        </Each>
        {/* the run before: under this one's, dashed and quiet */}
        <Each of={beforeLines()}>{(run) => <Line data={run()} x="tMs" y={(x: MedianPoint) => lg(x.p50Ms)} curve="linear" dot={run().length === 1} dotClass="size-1.5 rounded-full bg-muted-foreground" class={`stroke-muted-foreground/70 ${STROKE.line}`} style={{ strokeDasharray: DASH.reference }} hoverDotClass="hidden" />}</Each>
        {/* a slice alone between gaps: its dot, as a line of one point draws nothing */}
        <Each of={lines()}>{(run) => <Line data={run()} x="tMs" y={(x: MedianPoint) => lg(x.p50Ms)} curve="linear" dot={run().length === 1} dotClass="size-1.5 rounded-full bg-foreground" class={`stroke-foreground ${STROKE.line}`} hoverDotClass="hidden" />}</Each>
        <If when={slowLine().length > 1}>
          <Line data={slowLine()} x="tMs" y={(x: SlowPoint) => lg(x.p50Ms)} curve="linear" class={`stroke-status-client ${STROKE.line}`} hoverDotClass="hidden" />
          <Rule value={(_, i) => (edges().some((e) => i === nearest(rows(), e)) ? yRange()[1] : (undefined as unknown as number))} class={`stroke-status-client/70 ${STROKE.hair}`} />
        </If>
        <Rule value={(_, i) => (hovered() === null && i === nearest(rows(), props.focus?.() ?? null) ? yRange()[1] : (undefined as unknown as number))} class={FOCUS_RULE} />
        <PlotAxis placement="left" tickValues={ticks()} format={(v) => duration(10 ** v)} labelClass={LABEL.scale} />
        <If when={props.axis}>
          <TimeAxis domain={domain()} />
        </If>
      </Plot>
    </If>
  );
}

/** How many latency buckets a decade is cut in (each about 2.15× the last). */
const PER_DECADE = 3;

/** Latency over the run as a grid: a column a slice of time, a row a
 * bucket of latency on a log scale, a cell's tone how many requests fell in
 * it. What bands average away shows here: two modes, a slow few, a shift.
 * Counted by Rust over every request (`latencyHeat`), never from a sample. */
export function LatencyHeat(props: { profile: Profile; range?: [number, number] | null; focus?: Focus }) {
  const p = () => props.profile;
  const from = () => props.range?.[0] ?? 0;
  const to = () => props.range?.[1] ?? p().rate.length - 1;
  const bins = () => p().rate.map((_, i) => `${i}`).slice(from(), to() + 1);
  const cells = computed(() => p().latencyHeat.filter((c) => c.bin >= from() && c.bin <= to()));
  // every bucket from the slowest seen down to the fastest, slowest on top: a gap in latency is a gap in rows
  const buckets = () => {
    const all = cells().map((c) => c.bucket);
    if (!all.length) return [];
    const lo = Math.min(...all);
    const hi = Math.max(...all, lo + 1);
    return Array.from({ length: hi - lo + 1 }, (_, i) => hi - i);
  };
  const edge = (bucket: number) => 10 ** (bucket / PER_DECADE);
  const rows = computed(() => cells().map((c) => ({ x: `${c.bin}`, y: `${c.bucket}`, n: c.n, bin: c.bin, bucket: c.bucket })));
  const max = () => cells().reduce((m, c) => Math.max(m, c.n), 1);
  const hovered = signal<number | null>(null);
  const tip = () => {
    const r = hovered() === null ? null : rows()[hovered()!];
    return r ? { title: `${sinceTick(slotMs(p(), r.bin))} – ${sinceTick(slotMs(p(), r.bin + 1))}`, lines: [`${duration(edge(r.bucket - 1))} – ${duration(edge(r.bucket))}`, t("runs.requestsN", { n: r.n })] } : null;
  };
  const label = () => t("latencyHeat.text", { p50: duration(p().p50Ms ?? 0), p99: duration(p().p99Ms ?? 0) });
  // a decade's edge is named on the scale; the buckets between are not
  const decade = (i: number) => {
    const b = buckets()[i];
    return b !== undefined && b % PER_DECADE === 0 ? `≤ ${duration(edge(b))}` : "";
  };
  return (
    <If when={bins().length > 1}>
      <If when={rows().length > 0} else={<NoneInStretch />}>
        <Plot
          testID="latency-heat"
          data={rows()}
          xScale={{ type: "band", domain: bins(), paddingInner: CELLS.heat }}
          yScale={{ type: "band", domain: buckets().map((b) => `${b}`), paddingInner: CELLS.heat }}
          colorScale={{ type: "sequential", domain: [0, Math.sqrt(max())], range: HEAT_RAMP() }}
          accessibilityLabel={label()}
          accessibilityValue={tipValue(tip())}
          appearGeneration={1}
          motion={MOTION}
          tooltipPlacement="pointer"
          tooltipOffset={10}
          tooltipContent={<ChartTip tip={tip()} />}
          onHoverChange={({ index }) => {
            hovered.set(index);
            props.focus?.set(index === null ? null : slotMs(p(), rows()[index].bin + 0.5));
          }}
          // its scale outside, in the room bands have too (the two share a card): never on a cell
          class={`${TICK_ROOM} ${GUTTER_SCALE} ${PLOT}`}
        >
          <Cell x="x" y="y" value={(_, i) => Math.sqrt(rows()[i]?.n ?? 0)} cornerRadii={TIP.cell} inactiveOpacity={INACTIVE} hoverCellClass={HOVER} />
          <PlotAxis placement="left" format={decade} labelClass={LABEL.scale} />
          <TimeAxis domain={[slotMs(p(), from()), slotMs(p(), to() + 1)]} slices={bins().length} />
        </Plot>
      </If>
    </If>
  );
}

// --- requests that waited on each other ------------------------------------------

/** Chains of requests that each waited for the one before: how long each took
 * in turn, beside how long the same requests would take eight at once. */
export function Chains(props: { profile: Profile; max?: number; /** the stretch chosen on the timeline (ms from the start): the chains in it, over it */ domainMs?: [number, number] | null }) {
  const span = (): [number, number] => props.domainMs ?? runSpan(props.profile, props.profile.rate.length);
  const inSpan = (c: { startMs: number; endMs: number }) => !props.domainMs || (c.endMs > props.domainMs[0] && c.startMs < props.domainMs[1]);
  const rows = computed(() => (props.profile.chains ?? []).filter(inSpan).slice(0, props.max ?? 5).map((c, i) => ({ ...c, name: t("chains.row", { i: i + 1, n: c.requests }), soon: c.startMs + c.atOnceMs })));
  const hovered = signal<number | null>(null);
  // "59 ms · ≈ 10 ms at once": past the bars where there is more room after them than before
  const figures = (c: { startMs: number; endMs: number; atOnceMs: number }) => `${duration(c.endMs - c.startMs)} · ${t("chains.bar", { fast: duration(c.atOnceMs) })}`;
  const after = (c: { startMs: number; endMs: number }) => span()[1] - c.endMs >= c.startMs - span()[0];
  const label = () => {
    const c = rows()[0];
    return c ? t("chains.text", { n: c.requests, time: duration(c.endMs - c.startMs), fast: duration(c.atOnceMs) }) : "";
  };
  const tip = () => {
    const c = hovered() === null ? null : rows()[hovered()!];
    return c ? { title: c.name, lines: [t("chains.line", { from: moment(c.startMs), to: moment(c.endMs) }), t("chains.fast", { fast: duration(c.atOnceMs), saved: duration(c.endMs - c.startMs - c.atOnceMs) })] } : null;
  };
  return (
    <If
      when={!textual()}
      else={<SimpleTable columns={[t("chains.chain"), t("chains.from"), t("profile.time"), t("chains.atOnce")]} rows={rows().map((c) => [c.name, moment(c.startMs), duration(c.endMs - c.startMs), duration(c.atOnceMs)])} />}
    >
      <If when={rows().length > 0} else={<NoneInStretch />}>
      <View class="gap-2">
        <Plot
          testID="chains"
          data={rows()}
          yScale={{ type: "band", ...BARS.pairs }}
          xScale={{ type: "linear", domain: span() }}
          accessibilityLabel={label()}
          accessibilityValue={tipValue(tip())}
          appearGeneration={1}
          motion={MOTION}
          crossLineClass={CROSS_BAND}
          tooltipPlacement="pointer"
          tooltipOffset={10}
          tooltipContent={<ChartTip tip={tip()} />}
          onHoverChange={({ index }) => hovered.set(index)}
          class={`${TICK_ROOM} ${GUTTER}`}
          style={{ height: rowsHeight(rows().length) }}
        >
          {/* as it ran: one after another */}
          <Bar base="startMs" value="endMs" class="fill-muted-foreground/45" cornerRadii={TIP.span} inactiveOpacity={INACTIVE} />
          {/* the same requests eight at once */}
          <Bar base="startMs" value="soon" class="fill-chart-1" cornerRadii={TIP.span} inactiveOpacity={INACTIVE} />
          {/* the row's two figures on one line, the row's own middle: past its bars, or before them where they reach the far edge */}
          <PlotLabel class={LABEL.figure} texts={rows().map((c, i) => (after(c) ? { text: figures(c), x: c.endMs, y: i, align: "left" as const, class: ROW_FIGURE } : { text: figures(c), x: c.startMs, y: i, align: "right" as const, class: ROW_FIGURE_BEFORE }))} />
          <PlotAxis placement="left" format={(i) => axisName(rows()[i]?.name ?? "")} labelClass={AXIS_LABEL} />
          <TimeAxis domain={span()} />
        </Plot>
        <Legend gutter items={[{ label: t("chains.asRan"), swatch: "bg-muted-foreground/45" }, { label: t("chains.atOnce"), swatch: "bg-chart-1" }]} />
      </View>
      </If>
    </If>
  );
}

// --- where the time went --------------------------------------------------------

/** Where a run's time went: a bar per kind of request, its share of the time the program waited. */
export function TimeSpent(props: { profile: Profile; max?: number }) {
  // (by line of the program, the waiting is Group by's table: "Which lines of the program were slow or failed?")
  const rows = computed(() => props.profile.groups.slice(0, props.max ?? 8).map((g) => ({ ...g, name: groupName(g) })));
  const hovered = signal<number | null>(null);
  const label = () => {
    const top = rows()[0];
    return top ? t("profile.spentText", { what: top.name, pct: pct(top.share), time: duration(top.waitedMs) }) : "";
  };
  const tip = () => {
    const g = hovered() === null ? null : rows()[hovered()!];
    if (!g) return null;
    const spent = t("profile.spentLine", { time: duration(g.waitedMs), pct: pct(g.share), n: g.requests });
    return { title: g.name, lines: [spent, t("profile.latencyLine", { p50: duration(g.p50Ms), p95: duration(g.p95Ms), max: duration(g.maxMs) }), `${transfer(g.bytesUp, g.bytesDown)} · ${cost(g.cost, props.profile.cost.currency)}`] };
  };
  return (
    <If
      when={!textual()}
      else={<SimpleTable columns={[t("profile.kind"), t("profile.share"), t("profile.time"), t("figure.requests")]} rows={rows().map((g) => [g.name, pct(g.share), duration(g.waitedMs), count(g.requests)])} />}
    >
      <Plot
        testID="time-spent"
        data={rows()}
        yScale={{ type: "band", ...BARS.rows }}
        xScale={{ type: "linear", domain: [0, Math.max(...rows().map((g) => g.waitedMs), 1) * 1.45] }}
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
        <Bar
          value="waitedMs"
          class="fill-chart-1"
          cornerRadii={TIP.across}
          inactiveOpacity={INACTIVE}
          stagger={0.3}
          label={(_, i) => `${pct(rows()[i].share)} · ${duration(rows()[i].waitedMs)}`}
          labelClass={LABEL.bar}
        />
        {/* a kind keeps both its ends */}
        <PlotAxis placement="left" format={(i) => axisName(rows()[i]?.name ?? "")} labelClass={AXIS_LABEL} />
      </Plot>
    </If>
  );
}

// --- how long, every request -----------------------------------------------------

/** How long requests took, every one of them: a bar per bucket (each about
 * 2.5× the one before), the share at or under each as a line; the median,
 * p95 and p99 named above it. */
export function Distribution(props: { profile: Profile; /** the bucket chosen (the edge under it and its own, null: the last), and a press on a bar: the operations with a request that took that long (pressed again, let go) */ selected?: [number, number | null] | null; onSelect?: (bucket: [number, number | null] | null) => void }) {
  const buckets = () => props.profile.latency ?? [];
  const total = computed(() => Math.max(1, buckets().reduce((s, b) => s + b.n, 0)));
  const rows = computed(() => {
    let run = 0;
    return buckets().map((b, i) => {
      run += b.n;
      const prev = i > 0 ? buckets()[i - 1].leMs : null;
      const name = b.leMs === null ? `> ${duration(prev ?? 0)}` : `≤ ${duration(b.leMs)}`;
      return { name, n: b.n, cum: (run * 100) / total(), p95: b.leMs === null || b.leMs >= (props.profile.p95Ms ?? 0), bucket: [prev ?? 0, b.leMs] as [number, number | null] };
    });
  });
  /** The bar chosen, by its upper edge. */
  const chosen = computed(() => (props.selected ? rows().findIndex((r) => r.bucket[1] === props.selected![1]) : -1));
  const label = () => t("dist.text", { p50: duration(props.profile.p50Ms ?? 0), p95: duration(props.profile.p95Ms ?? 0), p99: duration(props.profile.p99Ms ?? 0) });
  const hovered = signal<number | null>(null);
  const tip = () => {
    const r = hovered() === null ? null : rows()[hovered()!];
    return r ? { title: r.name, lines: [t("dist.line", { n: r.n, cum: Math.round(r.cum) }), ...(props.onSelect && r.n > 0 ? [t(chosen() >= 0 && rows()[chosen()] === r ? "plots.pressAgain" : "dist.press")] : [])] } : null;
  };
  /** A bar pressed (under the pointer; with Return, the fullest): its operations, or, pressed again, all of them. */
  const press = () => {
    const i = pressedRow(hovered(), rows(), (r) => r.n);
    const r = i === null ? null : rows()[i];
    if (!r || r.n === 0) return;
    props.onSelect?.(i === chosen() ? null : r.bucket);
  };
  // the tail in its own color: the buckets at or past the p95
  const first95 = computed(() => rows().findIndex((r) => r.p95));
  // what those buckets hold of the requests: said as it is, not as "5%" (a bucket is not cut at the p95)
  const tailShare = () => (first95() < 0 ? 0 : rows().slice(first95()).reduce((n, r) => n + r.n, 0) / total());
  const peak = computed(() => Math.max(1, ...rows().map((r) => r.n)));
  // between the first bucket that holds a request and the last
  const inside = (i: number) => rows().findIndex((r) => r.n > 0) < i && i < rows().length - 1 - [...rows()].reverse().findIndex((r) => r.n > 0);
  return (
    // the frame says the figures (its sentence)
    <If when={buckets().length > 1} else={<Text class={TEXT.note}>{label()}</Text>}>
      <View class="gap-2">
        <If when={!textual()} else={<SimpleTable columns={[t("dist.took"), t("figure.requests"), "%"]} rows={rows().map((r) => [r.name, count(r.n), percent(r.cum / 100)])} selected={chosen() >= 0 ? chosen() : null} onSelect={props.onSelect ? (i) => props.onSelect!(i === null || i === chosen() ? null : (rows()[i]?.bucket ?? null)) : undefined} />}>
          <BaseButton testID="distribution-press" accessibilityLabel={label()} disabled={!props.onSelect} onPress={press} class="rounded-(--radius)">
          <Plot
            testID="distribution"
            data={rows()}
            xScale={{ type: "band", ...BARS.buckets, maxBandWidth: 64 }}
            yScale={{ type: "linear", domain: [0, peak() * HEADROOM.plot] }}
            // the share done by each time, on a scale of its own: a line apart from the bars
            y2Scale={{ type: "linear", domain: [0, 100 * HEADROOM.plot] }}
            alignTicks={false}
            // a bar chosen keeps its colour; what it leaves out turns the track's
            colorScale={{ type: "ordinal", domain: ["body", "tail", "out"], range: [token("chart-1"), token("chart-tail" as never) as unknown as string, token("bar-track" as never) as unknown as string] }}
            accessibilityLabel={label()}
            accessibilityValue={tipValue(tip())}
            appearGeneration={1}
            motion={MOTION}
            crossLineClass={CROSS_BAND}
            tooltipPlacement="pointer"
            tooltipOffset={10}
            tooltipContent={<ChartTip tip={tip()} />}
            onHoverChange={({ index }) => hovered.set(index)}
            // the share done's scale outside, at the far edge: its words never on the line or a bar
            class={`${TICK_ROOM} ${GUTTER_SCALE_END} ${PLOT}`}
          >
            {/* each bar says how many it holds; the share done by then is the line, never a bar's label */}
            {/* a bucket of none between two that hold some says "0" on a sliver of a bar (a bar of no value is not drawn, nor its label) */}
            <Bar value={(r, i) => (r.n > 0 ? r.n : inside(i) ? peak() * ZERO_SLIVER : 0)} color={(_, i) => (chosen() >= 0 && i !== chosen() ? "out" : first95() >= 0 && i >= first95() ? "tail" : "body")} cornerRadii={TIP.up} inactiveOpacity={INACTIVE} stagger={0.2} label={(_, i) => ((rows()[i]?.n ?? 0) > 0 || inside(i) ? count(rows()[i]?.n ?? 0) : "")} labelClass={LABEL.top} />
            <Line y="cum" scale="y2" curve="linear" class={`stroke-muted-foreground ${STROKE.hair}`} style={{ strokeDasharray: DASH.reference }} hoverDotClass="size-1.5 rounded-full bg-muted-foreground" />
            <PlotAxis format={(i) => rows()[i]?.name ?? ""} labelClass={LABEL.bucket} />
            <ValueAxis marked peak={peak()} say={(v) => t("run.bandRequests", { n: v })} />
            <PlotAxis placement="right" scale="y2" tickValues={[50, 100]} format={(v) => percent(v / 100)} labelClass={LABEL.scaleEnd} />
          </Plot>
          </BaseButton>
          <Legend items={[{ label: t("dist.requests"), swatch: "bg-chart-1" }, ...(tailShare() > 0 ? [{ label: t("dist.tail", { pct: percent(tailShare()) }), swatch: "bg-chart-tail" }] : []), { label: t("dist.cumulative"), swatch: "border-muted-foreground", line: "dashed" }]} />
        </If>
      </View>
    </If>
  );
}

/** Each request as a dot: when it started (or how large it was) across, how
 * long it took up, on a log scale, in its outcome's color; the p95 dashed.
 * A press opens the request. The shape a summary hides: a slow tail, a
 * cluster of 404s, large objects that take long. */
export function RequestScatter(props: { profile: Profile; by: "time" | "size"; domainMs?: [number, number] | null; onRequest?: (id: number) => void; /** the requests a fault scenario answered, by id */ injected?: number[]; /** the moment the pointer rests on, shared by the pane's charts (by time) */ focus?: Focus }) {
  const marked = computed(() => new Set(props.injected ?? []));
  // a sampled run's dots: its slowest 400 each themselves, ringed, and an even spread of the rest, each standing for
  // many (drawn as they are, a tail would read some 25 times its share: D-625)
  const slowest = computed(() => slowestOf(props.profile));
  const all = computed(() => {
    const d = props.domainMs;
    return props.profile.samples
      .filter((x) => !d || (x.tMs >= d[0] && x.tMs < d[1]))
      .map((x) => ({ ...x, y: log10(Math.max(x.ms, 0.1)), x: props.by === "time" ? x.tMs : log10(Math.max(x.bytes ?? 0, 1)), tone: toneOf(x, marked()), slow: slowest()?.has(x.id) ?? false }));
  });
  // the scale is the dots' own range (a decade at least, the dots in its middle), a little over it each way
  const range = computed(() => {
    const ys = all().map((r) => r.y);
    const lo = Math.min(...ys);
    const hi = Math.max(...ys);
    const spare = Math.max(0, 1 - (hi - lo)) / 2;
    return [lo - spare - 0.12, hi + spare + 0.15] as const;
  });
  const yLo = () => range()[0];
  const yHi = () => range()[1];
  // every dot inside the plot: clamped to the scale, whatever a stray value is
  const rows = computed(() => {
    const [a, b] = range();
    return all().map((r) => ({ ...r, y: Math.min(Math.max(r.y, a), b) }));
  });
  // a little room either side: a dot at the first or last instant is drawn whole
  const xDomain = (): [number, number] => {
    if (props.by !== "time") return [-0.1, Math.max(...rows().map((r) => r.x), 3) + 0.2];
    const [a, b] = span();
    const pad = (b - a) * 0.015;
    return [a - pad, b + pad];
  };
  const span = (): [number, number] => props.domainMs ?? runSpan(props.profile, props.profile.rate.length);
  const p95 = () => log10(Math.max(props.profile.p95Ms ?? 0, 0.1));
  // a decade's line and its words (1 ms, 10 ms…); a scale under a decade wide names its two ends
  const ticks = () => decades(Math.ceil(yLo() - 1e-9), yHi()).filter((d) => d >= yLo() && d <= yHi());
  const hovered = signal<number | null>(null);
  const tip = () => {
    const r = hovered() === null ? null : rows()[hovered()!];
    if (!r) return null;
    const g = props.profile.groups[r.group];
    return { title: g ? groupName(g) : "", lines: [`${duration(r.ms)} · ${r.status ?? "—"} · ${bytes(r.bytes ?? 0)}`, moment(r.tMs)] };
  };
  const label = () => scatterSaid(props.profile, props.domainMs);
  return (
    // a stretch with one request draws its one dot; with none, says so in the chart's room
    <If when={rows().length > 0} else={<NoneInStretch />}>
      <BaseButton
        accessibilityLabel={label()}
        disabled={!props.onRequest}
        onPress={() => {
          // the dot under the pointer; with Return (no pointer), the slowest request
          const i = pressedRow(hovered(), rows(), (x) => x.ms);
          const r = i === null ? null : rows()[i];
          if (r) props.onRequest?.(r.id);
        }}
        // the plot as wide as the card, less its scale's room
        class="items-stretch"
      >
        <Plot
          testID="request-scatter"
          data={rows()}
          x="x"
          xScale={{ type: "linear", domain: xDomain() }}
          yScale={{ type: "linear", domain: [yLo(), yHi()] }}
          colorScale={tones()}
          accessibilityLabel={label()}
          accessibilityValue={tipValue(tip())}
          motion={MOTION}
          tooltipPlacement="pointer"
          tooltipOffset={10}
          tooltipContent={<ChartTip tip={tip()} />}
          onHoverChange={({ index }) => {
            hovered.set(index);
            if (props.by === "time") props.focus?.set(index === null ? null : rows()[index].tMs);
          }}
          // its scale outside, in the room for one: a decade's words never on a dot
          class={`${TICK_ROOM} ${GUTTER_SCALE} ${PLOT}`}
        >
          <Grid y={ticks()} class={GRID} />
          <Grid y={[p95()]} class={`stroke-muted-foreground/60 ${STROKE.hair}`} style={{ strokeDasharray: DASH.reference }} />
          <Dot value="y" r={2.5} hitRadius={6} color="tone" inactiveOpacity={INACTIVE} hoverDotClass="size-2 rounded-full border border-card bg-foreground" />
          {/* a sampled run's slowest, every one: ringed */}
          <If when={slowest()}>
            <Dot value={(r: { y: number; slow: boolean }) => (r.slow ? r.y : (undefined as unknown as number))} r={4} class={`fill-none stroke-foreground/70 ${STROKE.hair}`} inactiveOpacity={INACTIVE} hoverDotClass="hidden" />
          </If>
          {/* the moment another chart's pointer rests on */}
          <If when={props.by === "time" && props.focus}>
            <Rule value={(_, i) => (hovered() === null && i === nearest(rows(), props.focus?.() ?? null) ? yHi() : (undefined as unknown as number))} base={yLo()} class={FOCUS_RULE} />
          </If>
          <PlotAxis placement="left" tickValues={ticks()} format={(v) => duration(10 ** v)} labelClass={LABEL.scale} />
          <If when={props.by === "time"} else={<PlotAxis tickValues={sizeTicks(xDomain())} format={(v) => bytes(Math.round(10 ** v))} labelClass={LABEL.bucket} />}>
            <TimeAxis domain={span()} />
          </If>
        </Plot>
        {/* every colour a dot may have, named: the outcomes this stretch holds, and a scenario's answers */}
        {/* (a p95 of a handful is one of them: marked, as every percentile of fewer than FEW) */}
        <Legend items={[...OUTCOMES.filter((o) => rows().some((r) => r.tone === o.tone)).map((o) => ({ label: t(o.key), swatch: o.swatch })), ...injectedLegend(props.injected), ...(slowest() && rows().some((r) => r.slow) ? [{ label: t("scatter.slowest", { n: count(SLOWEST) }), swatch: "border border-foreground/70 bg-card" }] : []), { label: `${t("scatter.p95Line")} ${duration(props.profile.p95Ms ?? 0)}${fewMark(requestsIn(props.profile))}`, swatch: "border-muted-foreground", line: "dashed" }]} />
      </BaseButton>
    </If>
  );
}

/** What a sampled run keeps of its slowest requests, each itself (profile.rs's `SLOWEST`). */
export const SLOWEST = 400;
/** A sampled run's slowest requests, by id: the `SLOWEST` slowest of its samples (the rest are an even spread, each
 * standing for many). None where the samples are every request. */
export function slowestOf(p: Pick<Profile, "samples" | "rate">): Set<number> | null {
  const all = p.samples;
  if (all.length <= SLOWEST || requestsIn(p as Profile) <= all.length) return null;
  return new Set([...all].sort((a, b) => b.ms - a.ms).slice(0, SLOWEST).map((x) => x.id));
}

/** The ticks of a scale of sizes (as logs of bytes): at powers of 1024 (1 KiB, 1 MiB…), each a round figure in its
 * unit; a scale under two of them wide is ticked at powers of 32 (32 KiB, 1 MiB, 32 MiB). */
export function sizeTicks([a, b]: [number, number]): number[] {
  const at = (step: number) => {
    const out: number[] = [];
    for (let k = Math.ceil(Math.max(a, 0) / step - 1e-9); k * step <= b + 1e-9; k++) out.push(k * step);
    return out;
  };
  const kib = at(Math.log10(1024));
  return kib.length >= 2 ? kib : at(Math.log10(32));
}

/** The store's time to an answer's first byte, the rest of the answer, and what the program took to send the body
 * and take the answer, by kind: a row each, stacked (medians). */
export function FirstByte(props: { signals: Signals; max?: number }) {
  const rows = computed(() => (props.signals.firstByte?.kinds ?? []).slice(0, props.max ?? 8));
  const hovered = signal<number | null>(null);
  const label = () => t("firstByte.text", { pct: percent(props.signals.firstByte?.share ?? 0), n: count(props.signals.firstByte?.count ?? 0) });
  const own = (r: ReturnType<typeof rows>[number]) => r.programMs ?? 0;
  const whole = (r: ReturnType<typeof rows>[number]) => r.firstByteMs + r.restMs + own(r);
  const line = (r: ReturnType<typeof rows>[number]) => t("firstByte.line", { first: duration(r.firstByteMs), rest: duration(r.restMs) }) + (own(r) >= 0.05 ? t("firstByte.lineProgram", { t: duration(own(r)) }) : "");
  const tip = () => {
    const r = hovered() === null ? null : rows()[hovered()!];
    return r ? { title: r.kind, lines: [line(r), t("run.bandRequests", { n: r.count })] } : null;
  };
  return (
    <If when={!textual()} else={<SimpleTable columns={[t("profile.kind"), t("firstByte.first"), t("firstByte.rest"), t("firstByte.program"), t("figure.requests")]} rows={rows().map((r) => [r.kind, duration(r.firstByteMs), duration(r.restMs), duration(own(r)), count(r.count)])} />}>
      <Plot
        testID="first-byte"
        data={rows()}
        yScale={{ type: "band", ...BARS.rows }}
        xScale={{ type: "linear", domain: [0, Math.max(...rows().map(whole), 1e-3) * 1.3] }}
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
        <Bar value="firstByteMs" stack="t" class="fill-chart-1" inactiveOpacity={INACTIVE} />
        <Bar value="restMs" stack="t" class="fill-chart-4" inactiveOpacity={INACTIVE} />
        <Bar value={(r) => own(r)} stack="t" class={SPLIT_TONE.program.fill} cornerRadii={TIP.across} inactiveOpacity={INACTIVE} label={(_, i) => duration(whole(rows()[i]))} labelClass={LABEL.bar} />
        <PlotAxis placement="left" format={(i) => axisName(rows()[i]?.kind ?? "")} labelClass={AXIS_LABEL} />
      </Plot>
    </If>
  );
}

/** The busiest kinds of request, each its own row on one time axis: its median to p95 as a band, slice by
 * slice. Which kind got slow, and when (v21's "by kind of request", a chart of its own since 24.0). */
export function KindsOverTime(props: { profile: Profile; domainMs?: [number, number] | null; /** the kinds' rates, reckoned once by the pane (`kindRates`) */ kinds?: KindRate[]; focus?: Focus }) {
  const kinds = () => props.kinds ?? kindRates(props.profile, props.domainMs);
  // a kind's rows are its slices with requests: a run of them each its own line, a slice without any a gap
  const runs = (k: KindRate) => runsOf(k.rows, () => true, (a, b) => b.tMs - a.tMs < props.profile.binMs * 1.5);
  // one scale for every row, a log one as latency's others (a decade a step): rows compare by their height
  const lg = (ms: number) => log10(Math.max(ms, 0.01));
  const scale = (): [number, number] => kindsScale(kinds());
  const ticks = () => {
    const [a, b] = scale();
    return decades(Math.ceil(a - 1e-9), b).filter((d) => d >= a && d <= b);
  };
  const topTick = () => ticks()[ticks().length - 1] ?? scale()[1];
  const domain = (): [number, number] => props.domainMs ?? runSpan(props.profile, props.profile.rate.length);
  const hovered = signal<{ group: number; index: number } | null>(null);
  const tipOf = (k: { group: number; name: string; rows: { tMs: number; n: number; p50: number; p95: number }[] }) => {
    const r = hovered()?.group === k.group ? k.rows[hovered()!.index] : null;
    return r ? { title: k.name, lines: [moment(r.tMs), `${t("kinds.median")} ${duration(r.p50)} · p95 ${duration(r.p95)}`] } : null;
  };
  return (
    <If when={!textual()} else={<SimpleTable columns={[t("profile.kind"), t("kinds.slowest"), t("kinds.at")]} rows={kinds().map((k) => { const r = k.rows.reduce((m, x) => (x.p95 > m.p95 ? x : m), k.rows[0]); return [k.name, duration(r.p95), moment(r.tMs)]; })} />}>
      <View testID="kinds-over-time" class="gap-1">
        <Each of={kinds()} key={(k) => `${k.group}`}>
          {(k, i) => (
            <View class="flex-row items-center">
              <Text class={ROW_LABEL}>{axisName(k().name)}</Text>
              <Plot
                data={k().rows}
                x="tMs"
                xScale={{ type: "linear", domain: domain() }}
                yScale={{ type: "linear", domain: scale() }}
                accessibilityLabel={`${k().name}: p95 ${duration(Math.max(...k().rows.map((r) => r.p95)))}`}
                motion={MOTION}
                crossLineClass={CROSS_LINE}
                tooltipPlacement="pointer"
                tooltipOffset={10}
                tooltipContent={<ChartTip tip={tipOf(k())} />}
                onHoverChange={({ index }) => {
                  hovered.set(index === null ? null : { group: k().group, index });
                  props.focus?.set(index === null ? null : k().rows[index].tMs + props.profile.binMs / 2);
                }}
                style={{ height: PITCH }}
                // the scale's room at the far edge of every row (its top said on the first): rows stand level
                class={`flex-1 ${GUTTER_SCALE_END} ${i() === kinds().length - 1 ? TICK_ROOM : ""}`}
              >
                <Grid y={ticks()} class={GRID} />
                {/* the body of the requests, median to p95, in latency's own tone (the bands'): seen on the card */}
                <Each of={runs(k())}>
                  {(run) => (
                    <>
                      <Area y0={(r: KindRow, j: number) => inRun(run(), j, lg(r.p50))} y1={(r: KindRow, j: number) => inRun(run(), j, lg(r.p95))} curve="linear" class={LATENCY_FILL.body} />
                      <Line y={(r: KindRow, j: number) => inRun(run(), j, lg(r.p95))} curve="linear" dot={run().from === run().to} dotClass="size-1.5 rounded-full bg-chart-1" class={`stroke-chart-1 ${STROKE.line}`} hoverDotClass="size-1.5 rounded-full bg-chart-1" />
                      <Line y={(r: KindRow, j: number) => inRun(run(), j, lg(r.p50))} curve="linear" class={`stroke-foreground ${STROKE.hair}`} hoverDotClass="hidden" />
                    </>
                  )}
                </Each>
                {/* the moment another chart's pointer rests on */}
                <Rule value={(_, j) => (hovered()?.group !== k().group && j === nearest(k().rows, props.focus?.() ?? null) ? scale()[1] : (undefined as unknown as number))} base={scale()[0]} class={FOCUS_RULE} />
                {/* one scale for every row: its top said once, on the first */}
                <If when={i() === 0}>
                  <PlotAxis placement="right" tickValues={[topTick()]} format={(v) => duration(10 ** v)} labelClass={LABEL.scaleEnd} />
                </If>
                <If when={i() === kinds().length - 1}>
                  <TimeAxis domain={domain()} />
                </If>
              </Plot>
            </View>
          )}
        </Each>
        {/* the one scale, said once: what it reaches, the fastest median drawn to the slowest p95 (its decades'
            lines are no ends of it: a p95 of 19 ms stands over the line at 10 ms) */}
        <ChartNote gutter testID="kinds-scale">{t("kinds.scale", { ...kindsReach(kinds()) })}</ChartNote>
      </View>
    </If>
  );
}

type KindRow = { p50: number; p95: number };

/** The kinds' one scale, as logs: from under the fastest median to over the slowest p95 of every kind drawn, a decade
 * at least, so every row is drawn on the same one. */
export function kindsScale(kinds: { rows: KindRow[] }[]): [number, number] {
  const lg = (ms: number) => log10(Math.max(ms, 0.01));
  const all = kinds.flatMap((k) => k.rows);
  if (!all.length) return [0, 1];
  const lo = lg(Math.min(...all.map((r) => r.p50)));
  const hi = lg(Math.max(...all.map((r) => r.p95)));
  const spare = Math.max(0, 1 - (hi - lo)) / 2;
  return [lo - spare - 0.05, hi + spare + 0.1];
}

/** What the kinds' one scale reaches, said: the fastest median drawn and the slowest p95. */
export function kindsReach(kinds: { rows: KindRow[] }[]): { a: string; b: string } {
  const all = kinds.flatMap((k) => k.rows);
  return all.length ? { a: duration(Math.min(...all.map((r) => r.p50))), b: duration(Math.max(...all.map((r) => r.p95))) } : { a: "", b: "" };
}

/** The kinds chart's legend: p95 as a line, the median-to-p95 band. */
export const kindsLegend = (): LegendItem[] => [
  { label: t("latencyTime.p50"), swatch: "border-foreground", line: "solid" },
  { label: "p95", swatch: "border-chart-1", line: "solid" },
  { label: t("kinds.band"), swatch: "bg-latency-body" },
];
