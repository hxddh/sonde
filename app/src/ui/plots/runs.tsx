// Runs compared: one workload on two stores, two runs of a program, and a
// program over its runs.

import { computed, signal, token, View, Text } from "nsh";
import { Button as BaseButton } from "nsh/base";
import { Area, Bar, Dot, Grid, Line, Plot, PlotAxis, PlotLabel, Rule, Treemap } from "nsh/base/plot";
import { change, clock, count, day, duration, factor, hm, percent } from "../../format";
import { t } from "../../i18n";
import type { GitStamp, LatencyChange, ProgramHistory, RunChange, Profile, RunPoint, RunState } from "../../types";
import { areasWithRoom, AXIS_LABEL, CROSS_BAND, CROSS_LINE, Chart, ChartTip, DASH, GUTTER, GUTTER_SCALE, HEADROOM, HOVER, INACTIVE, LABEL, Legend, type LegendItem, MOTION, PLOT, TICK_ROOM, TREEMAP, axisName, decades, groupName, log10, rowsHeight, tipValue, BARS, GRID, STRIP, STROKE, TIP, TimeAxis, ValueAxis, runSpan, sinceTick, ROW_FIGURE, Budget, budgetTop, runsOf, inRun, FAMILY_FILL, familyOf, STATE_FAMILIES, type StateFamily } from "./system";
import { stateLegend, stateName } from "./whole";
import { prefixNames } from "./where";
import { Figure, textual, SimpleTable, SURFACE, TONE } from "../kit";

// --- a trial over its clean run ------------------------------------------------------

/** The share of a thin strip's height a decade's words take over their hairline: a decade nearer its top than this
 * is drawn without them. */
const LABEL_ROOM = 0.25;

/** A trial drawn over the clean run it is judged against, on one time axis:
 * the requests sent so far (a count that climbs, so a run of a few requests
 * is not drawn as a rate that leaps between nothing and hundreds a second)
 * and the median latency of the slices that sent any, and a rule at every
 * moment sonde answered in the store's place (one band from the first to the
 * last when it answered every request). What the faults cost shows as the gap
 * between the two lines after a rule. */
export function TrialOverClean(props: { trial: Profile; clean: Profile; faults: number[]; /** sonde answered every request of the trial: one band, not a rule per request */ every?: boolean; /** the stretch chosen on the timeline (ms from the start): both runs over it */ domainMs?: [number, number] | null; /** what it says of itself (two runs compared: theirs; a trial: how long each took) */ label?: string; /** two runs compared: each run's slices with failed requests marked on its count */ failures?: boolean }) {
  // (inside the stretch, with the slice that starts before it: the line enters the plot at its edge)
  const within = (tMs: number, binMs: number) => !props.domainMs || (tMs + binMs > props.domainMs[0] && tMs < props.domainMs[1]);
  const lineOf = (p: Profile) => {
    let sent = 0;
    // the count so far at each slice's end (counted from the run's start, whatever stretch is shown)
    return p.rate
      .map((b) => ({ tMs: b.tMs, n: b.ok + b.miss + b.client + b.server, p50: b.p50Ms, failed: b.client + b.server }))
      .map((b) => ({ tMs: b.tMs, sent: (sent += b.n), p50: b.p50, has: b.n > 0, failed: b.failed }))
      .filter((b) => within(b.tMs, p.binMs));
  };
  const trial = () => lineOf(props.trial);
  const clean = () => lineOf(props.clean);
  // one axis for both: the longer of the two runs, or the stretch chosen
  const span = (): [number, number] => {
    if (props.domainMs) return props.domainMs;
    const a = runSpan(props.trial, props.trial.rate.length);
    const b = runSpan(props.clean, props.clean.rate.length);
    return [0, Math.max(a[1], b[1])];
  };
  const sentTop = () => Math.max(1, ...trial().map((r) => r.sent), ...clean().map((r) => r.sent));
  // the median on a log scale, as every other chart of latency: a decade a step, from under the fastest to over the
  // slowest slice of either run
  const answered = computed(() => [...trial(), ...clean()].filter((r) => r.has));
  const p50Scale = computed((): [number, number] => {
    const v = answered();
    if (!v.length) return [-1, 1];
    const lo = log10(Math.min(...v.map((r) => r.p50)));
    const hi = log10(Math.max(...v.map((r) => r.p50)));
    const spare = Math.max(0, 1 - (hi - lo)) / 2;
    return [lo - spare - 0.1, hi + spare + (hi + spare - lo) * (HEADROOM.strip - 1)];
  });
  // (its words stand over their hairline: a decade near the strip's top would be cut there)
  const p50Ticks = () => {
    const [a, b] = p50Scale();
    return decades(Math.ceil(a - 1e-9), b).filter((d) => d >= a && d <= b - (b - a) * LABEL_ROOM);
  };
  // a line at each decade, words at the lowest and the highest only: three in a strip's height stood on each other
  // and over the lines (39.0)
  const p50Said = () => {
    const d = p50Ticks();
    return d.length > 2 ? [d[0], d[d.length - 1]] : d;
  };
  // the plot's own rows are the faults: the pointer rests on one, and the tooltip says when
  const faults = () => [...props.faults].filter((tMs) => within(tMs, 0)).sort((a, b) => a - b).map((tMs) => ({ tMs }));
  // every request answered by sonde: the stretch from the first to the last (a rule where that is one moment)
  const band = () => {
    const f = faults();
    return props.every && f.length > 1 && f[f.length - 1].tMs > f[0].tMs ? [f[0], f[f.length - 1]] : null;
  };
  const hovered = signal<number | null>(null);
  const tip = () => {
    const f = hovered() === null ? null : faults()[hovered()!];
    return f ? { title: sinceTick(f.tMs), lines: [t("trialOver.fault")] } : null;
  };
  const label = () => props.label ?? t("trialOver.took", { trial: duration(props.trial.wallMs), clean: duration(props.clean.wallMs) });
  // the count steps up at each slice's end; the median of a slice that sent nothing is no median: the line breaks
  // there, never joined across it
  type Row = ReturnType<typeof lineOf>[number];
  const domainOf = (key: "sent" | "p50"): [number, number] => (key === "sent" ? [0, sentTop() * HEADROOM.strip] : p50Scale());
  const topOf = (key: "sent" | "p50") => domainOf(key)[1];
  const plot = (key: "sent" | "p50", axis: boolean, testID: string) => (
    <Plot
      testID={testID}
      data={faults()}
      x="tMs"
      xScale={{ type: "linear", domain: span() }}
      yScale={{ type: "linear", domain: domainOf(key) }}
      accessibilityLabel={label()}
      accessibilityValue={tipValue(tip())}
      motion={MOTION}
      crossLineClass={CROSS_LINE}
      tooltipPlacement="pointer"
      tooltipOffset={10}
      tooltipContent={<ChartTip tip={tip()} />}
      onHoverChange={({ index }) => hovered.set(index)}
      class={`${axis ? TICK_ROOM : ""} ${STRIP} w-full`}
    >
      {/* where sonde answered in the store's place: every request, one band; else a rule at each */}
      <If when={band()} else={<Rule value={() => topOf(key)} class={`stroke-status-injected ${STROKE.line}`} />}>
        <Area data={band()!} x="tMs" y1={() => topOf(key)} y0={domainOf(key)[0]} curve="linear" class="fill-status-injected/15" hoverDotClass="hidden" />
      </If>
      {/* the clean run under, dashed and quiet; the trial over it */}
      {/* (the median: a run of slices that sent requests each its own line, a slice alone its dot; D-622) */}
      <If
        when={key === "p50"}
        else={
          <>
            <Line data={clean()} x="tMs" y="sent" curve="stepAfter" class={`stroke-muted-foreground ${STROKE.line}`} style={{ strokeDasharray: DASH.reference }} hoverDotClass="hidden" />
            <Line data={trial()} x="tMs" y="sent" curve="stepAfter" class={`stroke-chart-1 ${STROKE.line}`} hoverDotClass="hidden" />
            {/* two runs compared: where each one's requests failed, a dot on its count (its line joins none) */}
            <If when={props.failures}>
              <Line data={clean().filter((r) => r.failed > 0)} x="tMs" y="sent" curve="linear" dot dotClass="size-2 rounded-full border border-status-server bg-card" class="stroke-transparent" hoverDotClass="hidden" />
              <Line data={trial().filter((r) => r.failed > 0)} x="tMs" y="sent" curve="linear" dot dotClass="size-2 rounded-full bg-status-server" class="stroke-transparent" hoverDotClass="hidden" />
            </If>
          </>
        }
      >
        <Each of={runsOf(clean(), (r) => r.has)}>{(run) => <Line data={clean()} x="tMs" y={(r: Row, i: number) => inRun(run(), i, log10(r.p50))} curve="linear" dot={run().from === run().to} dotClass="size-1.5 rounded-full bg-muted-foreground" class={`stroke-muted-foreground ${STROKE.line}`} style={{ strokeDasharray: DASH.reference }} hoverDotClass="hidden" />}</Each>
        <Each of={runsOf(trial(), (r) => r.has)}>{(run) => <Line data={trial()} x="tMs" y={(r: Row, i: number) => inRun(run(), i, log10(r.p50))} curve="linear" dot={run().from === run().to} dotClass="size-1.5 rounded-full bg-chart-1" class={`stroke-chart-1 ${STROKE.line}`} hoverDotClass="hidden" />}</Each>
      </If>
      {/* the count from zero to its peak; the median's decades, each a hairline with its words at the plot's edge */}
      <If when={key === "sent"} else={<><Grid y={p50Ticks()} class={GRID} /><PlotAxis placement="left" labelPlacement="inside" tickValues={p50Said()} format={(v) => t("trialOver.median", { t: duration(10 ** v) })} labelClass={LABEL.peak} /></>}>
        <ValueAxis peak={sentTop()} say={(v) => t("shape.peak", { n: count(Math.round(v)) })} />
      </If>
      <If when={axis}>
        <TimeAxis domain={span()} />
      </If>
    </Plot>
  );
  return (
    <View testID="trial-over-clean" class="mt-4 gap-2">
      {plot("sent", false, "trial-over-rate")}
      {plot("p50", true, "trial-over-latency")}
    </View>
  );
}

/** What the trial's chart draws: its line, the clean run's dashed under it, and a rule where sonde answered. Two
 * runs compared draw the same, named for what they are (`names`: the earlier, the later). */
export function trialLegend(faults: boolean, names?: [string, string], failed = false): LegendItem[] {
  const later = { label: names?.[1] ?? t("trialOver.trial"), swatch: "border-chart-1", line: "solid" } as const;
  const earlier = { label: names?.[0] ?? t("trialOver.clean"), swatch: "border-muted-foreground", line: "dashed" } as const;
  // two runs compared: the earlier first, as every chart of the two names them
  return [
    ...(names ? [earlier, later] : [later, earlier]),
    ...(faults ? [{ label: t("trialOver.faults"), swatch: TONE.injected.fill }] : []),
    ...(failed ? [{ label: t("compare.failedMark"), swatch: "bg-status-server" }] : []),
  ];
}

// --- one workload on two stores ---------------------------------------------------

/** The same requests on two stores: each kind's p95 on one beside the other,
 * the kind that slowed most first; the median as a dot on each bar. */
export function StoreLatency(props: { changes: LatencyChange[]; names: [string, string]; max?: number }) {
  const rows = computed(() => props.changes.slice(0, props.max ?? 8).map((c) => ({ ...c, name: groupName(c), a95: c.p95Ms[0], b95: c.p95Ms[1], a50: c.p50Ms[0], b50: c.p50Ms[1] })));
  const hovered = signal<number | null>(null);
  const ratio = (c: LatencyChange) => c.p95Ms[1] / Math.max(c.p95Ms[0], 0.01);
  const label = () => {
    const c = rows()[0];
    return c ? t("latency.text", { what: c.name, a: duration(c.a95), b: duration(c.b95), x: factor(ratio(c)) }) : "";
  };
  const tip = () => {
    const c = hovered() === null ? null : rows()[hovered()!];
    return c ? { title: c.name, lines: [`${props.names[0]}: p50 ${duration(c.a50)} · p95 ${duration(c.a95)} · ${count(c.requests[0])}`, `${props.names[1]}: p50 ${duration(c.b50)} · p95 ${duration(c.b95)} · ${count(c.requests[1])}`] } : null;
  };
  const top = () => Math.max(...rows().flatMap((c) => [c.a95, c.b95]), 1) * 1.6;
  return (
    <If
      when={!textual()}
      else={<SimpleTable columns={[t("profile.kind"), `p50 ${props.names[0]} → ${props.names[1]}`, `p95 ${props.names[0]} → ${props.names[1]}`, "×"]} rows={rows().map((c) => [c.name, `${duration(c.a50)} → ${duration(c.b50)}`, `${duration(c.a95)} → ${duration(c.b95)}`, `${factor(ratio(c))}×`])} />}
    >
      <View class="gap-2">
        <Plot
          testID="store-latency"
          data={rows()}
          yScale={{ type: "band", ...BARS.pairs }}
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
          {/* each kind's p95 on the first store (hollow) joined to the second's */}
          <Rule base="a95" value="b95" class={`stroke-chart-1/60 ${STROKE.link}`} inactiveOpacity={INACTIVE} />
          <Dot value="a95" r={4} class={`fill-card stroke-muted-foreground ${STROKE.line}`} inactiveOpacity={INACTIVE} />
          <Dot value="b95" r={4.5} class={`fill-chart-1 stroke-card ${STROKE.line}`} inactiveOpacity={INACTIVE} />
          <PlotLabel class={LABEL.figureStrong} texts={rows().map((r, i) => ({ text: `${duration(r.a95)} → ${duration(r.b95)} · ${factor(ratio(r))}×`, x: Math.max(r.a95, r.b95), y: i, align: "left" as const, class: ROW_FIGURE }))} />
          <PlotAxis placement="left" format={(i) => axisName(rows()[i]?.name ?? "")} labelClass={AXIS_LABEL} />
        </Plot>
        <Legend gutter items={[{ label: `p95 · ${props.names[0]}`, swatch: "border border-muted-foreground bg-card" }, { label: `p95 · ${props.names[1]}`, swatch: "bg-chart-1" }]} />
      </View>
    </If>
  );
}

// --- two runs ---------------------------------------------------------------------

/** Two runs of a program by kind of request: the requests before (muted) and after (in color). */
export function RunBars(props: { change: RunChange; max?: number; /** two different programs: fewer is not better, more is not worse */ neutral?: boolean }) {
  const rows = computed(() =>
    props.change.groups
      .filter((g) => g.requests[0] !== g.requests[1] || Math.abs(g.waitingMs[0] - g.waitingMs[1]) >= 1)
      .slice(0, props.max ?? 8)
      .map((g) => ({ name: groupName(g), before: g.requests[0], after: g.requests[1], tone: props.neutral ? "plain" : g.requests[1] < g.requests[0] ? "fewer" : g.requests[1] > g.requests[0] ? "more" : "same" })));
  const peak = () => Math.max(1, ...rows().map((r) => Math.max(r.before, r.after)));
  const hovered = signal<number | null>(null);
  const tip = () => {
    const r = hovered() === null ? null : rows()[hovered()!];
    return r ? { title: r.name, lines: [t("profile.beforeAfter", { a: count(r.before), b: count(r.after) })] } : null;
  };
  return (
    <If
      when={!textual()}
      else={<SimpleTable columns={[t("profile.kind"), t("profile.before"), t("profile.after")]} rows={rows().map((r) => [r.name, count(r.before), count(r.after)])} />}
    >
      <If when={rows().length > 0}>
        <Plot
          testID="run-bars"
          data={rows()}
          yScale={{ type: "band", ...BARS.pairs }}
          // room for the labels at the bars' ends
          xScale={{ type: "linear", domain: [0, peak() * 1.35] }}
          colorScale={{ type: "ordinal", domain: ["fewer", "more", "same", "plain"], range: [token("chart-1" as never) as unknown as string, token("chart-4" as never) as unknown as string, token("muted-foreground" as never) as unknown as string, token("chart-1" as never) as unknown as string] }}
          accessibilityLabel={rows().map((r) => `${r.name} ${r.before} → ${r.after}`).join(", ")}
          accessibilityValue={tipValue(tip())}
          motion={MOTION}
          appearGeneration={props.change.requests.join("-")}
          crossLineClass={CROSS_BAND}
          tooltipPlacement="pointer"
          tooltipOffset={10}
          tooltipContent={<ChartTip tip={tip()} />}
          onHoverChange={({ index }) => hovered.set(index)}
          class={`${TICK_ROOM} ${GUTTER}`}
          style={{ height: rowsHeight(rows().length) }}
        >
          {/* a dumbbell: before (hollow) joined to after (in color); a drop to none still has its dot */}
          <Rule base="before" value="after" color="tone" class={STROKE.link} inactiveOpacity={INACTIVE} />
          <Dot value="before" r={4} class={`fill-card stroke-muted-foreground ${STROKE.line}`} inactiveOpacity={INACTIVE} />
          <Dot value="after" color="tone" r={4.5} class={`stroke-card ${STROKE.line}`} inactiveOpacity={INACTIVE} />
          {/* its figures on its own line (the label's middle on the row's), past the further dot */}
          <PlotLabel class={LABEL.figureStrong} texts={rows().map((r, i) => ({ text: r.before === r.after ? count(r.after) : `${count(r.before)} → ${count(r.after)}`, x: Math.max(r.before, r.after), y: i, align: "left" as const, class: ROW_FIGURE }))} />
          <PlotAxis placement="left" format={(i) => axisName(rows()[i]?.name ?? "")} labelClass={AXIS_LABEL} />
          {/* how many: none, and the most of either run */}
          <PlotAxis placement="bottom" tickValues={[0, peak()]} format={(v) => (v === 0 ? "0" : t("run.bandRequests", { n: v }))} labelClass={LABEL.bucket} />
        </Plot>
        {/* which dot is which run: the earlier hollow, the later in the colour of its change */}
        <Legend
          gutter
          // the dots drawn, and no other: "more" under a run that only fell is a colour nothing has
          items={[
            { label: t("profile.before"), swatch: "border border-muted-foreground bg-card" },
            ...(props.neutral
              ? [{ label: t("profile.after"), swatch: "bg-chart-1" }]
              : [...(rows().some((r) => r.tone === "fewer") ? [{ label: t("runBars.fewer"), swatch: "bg-chart-1" }] : []), ...(rows().some((r) => r.tone === "more") ? [{ label: t("runBars.more"), swatch: "bg-chart-4" }] : []), ...(rows().some((r) => r.tone === "same") ? [{ label: t("profile.after"), swatch: "bg-muted-foreground" }] : [])]),
          ]}
        />
      </If>
    </If>
  );
}

/** Two runs by prefix: a rectangle per prefix, its area the later run's
 * requests (or the earlier's, for one it left), its color how it changed —
 * fewer cool, more warm, the same neutral — on one scale either side of none. */
export function PrefixChangeMap(props: { prefixes: { prefix: string; requests: [number, number] }[]; /** two different programs: fewer is not better, more is not worse */ neutral?: boolean }) {
  // a change as a share of the larger run, from −1 (all gone) to +1 (all new)
  const change = (a: number, b: number) => (a === b ? 0 : (b - a) / Math.max(a, b));
  const named = computed(() => prefixNames(props.prefixes, 28));
  const rows = computed(() =>
    props.prefixes
      .filter((x) => x.requests[0] + x.requests[1] > 0)
      .map((x) => ({ id: x.prefix, parent: "", label: named().name(x.prefix), value: Math.max(x.requests[1], x.requests[0] > 0 && x.requests[1] === 0 ? x.requests[0] : 0), change: change(x.requests[0], x.requests[1]), x })));
  // the areas with room for their name whole: the others say nothing (their tooltip does), and Native Shell writes a figure only under a name
  const size = signal<[number, number]>([0, 0]);
  const room = computed(() => areasWithRoom(rows(), size()[0], size()[1], TIP.areaGap, 0, (i) => rows()[i].label.length));
  const hovered = signal<number | null>(null);
  // (the same in both runs: one figure)
  const line = (x: { requests: [number, number] }) => (x.requests[0] === x.requests[1] ? count(x.requests[1]) : t("prefixChange.line", { a: count(x.requests[0]), b: count(x.requests[1]) }));
  const tip = () => {
    const r = hovered() === null ? null : rows()[hovered()!];
    return r ? { title: r.x.prefix === "other" ? r.label : r.x.prefix, lines: [line(r.x)] } : null;
  };
  const biggest = () => [...rows()].sort((p, q) => Math.abs(q.x.requests[1] - q.x.requests[0]) - Math.abs(p.x.requests[1] - p.x.requests[0]))[0];
  const label = () => (biggest() ? t("prefixChange.text", { prefix: biggest()!.label, line: line(biggest()!.x) }) : "");
  return (
    <If when={rows().length > 1}>
      <If when={!textual()} else={<SimpleTable columns={[t("common.prefix"), t("profile.before"), t("profile.after")]} rows={rows().map((r) => [r.label, count(r.x.requests[0]), count(r.x.requests[1])])} />}>
        <View class="gap-2">
          <Plot
            testID="prefix-change"
            data={rows()}
            colorScale={{ type: "diverging", domain: [-1, 1], pivot: 0, range: props.neutral ? [token("muted-foreground" as never) as unknown as string, token("muted"), token("chart-1")] : [token("chart-1"), token("muted"), token("chart-4")] }}
            accessibilityLabel={label()}
            accessibilityValue={tipValue(tip())}
            appearGeneration={rows().length}
            motion={MOTION}
            tooltipPlacement="pointer"
            tooltipOffset={10}
            tooltipContent={<ChartTip tip={tip()} />}
            onHoverChange={({ index }) => hovered.set(index)}
            onLayout={({ bounds }) => size.set([bounds.size.width, bounds.size.height])}
            class={TREEMAP}
          >
            <Treemap
              id="id"
              parent="parent"
              value="value"
              colorValue="change"
              paddingInner={TIP.areaGap}
              cornerRadii={TIP.area}
              inactiveOpacity={INACTIVE}
              label={(_, i) => (room()[i] ? rows()[i].label : "")}
              valueLabel={(_, __, i) => line(rows()[i]!.x)}
              // on a tile its change made dark, the words turn light (Native Shell marks it `data-dark`)
              labelClass={`${LABEL.area} data-dark:text-white`}
              valueLabelClass={`${LABEL.areaValue} data-dark:text-white/80`}
              hoverClass={HOVER}
            />
          </Plot>
          {/* the changes there are, and no other */}
          <Legend items={[...(rows().some((r) => r.change < 0) ? [{ label: t("prefixChange.fewer"), swatch: props.neutral ? "bg-muted-foreground" : "bg-chart-1" }] : []), ...(rows().some((r) => r.change === 0) ? [{ label: t("prefixChange.same"), swatch: "bg-muted" }] : []), ...(rows().some((r) => r.change > 0) ? [{ label: t("prefixChange.more"), swatch: props.neutral ? "bg-chart-1" : "bg-chart-4" }] : [])]} />
        </View>
      </If>
    </If>
  );
}

// --- a program over its runs ------------------------------------------------------------

type Measure = "requests" | "waitingMs" | "cost" | "warnings" | "errors" | "p95Ms" | "bytesOut";

/** What a figure did over a program's runs, in a sentence: against the baseline where one is set, else since the
 * first run shown ("−56% against the baseline (120 → 53)"); the same in every run, said once. */
export function trendSaid(runs: { created: string; v: number }[], base: number | null, format: (v: number) => string): string {
  if (runs.length === 0) return "";
  const last = runs[runs.length - 1].v;
  if (runs.every((r) => format(r.v) === format(last)) && (base === null || format(base) === format(last))) return t("trend.textSame", { v: format(last) });
  const ab = (a: number) => (a === 0 ? t("trend.fromNone") : change(a, last));
  if (base !== null) return t("trend.textBaseline", { change: ab(base), a: format(base), b: format(last) });
  return t("trend.textFirst", { change: ab(runs[0].v), day: when(runs[0].created, runs[runs.length - 1].created), a: format(runs[0].v), b: format(last) });
}

/** A run's moment beside another's: its time where both are of one day (to the second where they are of one minute),
 * else its day. */
export const when = (s: string | undefined, other: string | undefined): string => (!s || !other || day(s) !== day(other) ? day(s) : hm(s) !== hm(other) ? hm(s) : clock(s, "s"));

/** One figure of a program over its runs: a line through them, the baseline dashed, the latest run labelled. */
export function RunTrend(props: { history: ProgramHistory; measure: Measure | `trend-${number}`; /** its figure of a run, where it is none of a run's own ([`Trend`]) */ of?: (r: RunPoint) => number | null | undefined; title: string; format: (v: number) => string; /** the figures' unit where the format does not say it (a cost's): in the sentence, not the title */ unit?: string; onOpen?: (path: string) => void; /** the project's own limit on this measure (sonde.toml's `max-waiting`): its line */ budget?: number | null }) {
  const at = (r: RunPoint): number => (props.of ? props.of(r) : (r[props.measure as Measure] as number | undefined)) ?? 0;
  const runs = () => props.history.runs;
  const values = computed(() => runs().map((r) => at(r)));
  const base = computed(() => {
    const b = props.history.baselinePoint ?? runs().find((r) => r.path === props.history.baseline);
    return b && (!props.of || typeof props.of(b) === "number") ? at(b) : null;
  });
  // what a run may grow to before sonde check fails it (no band for warnings)
  const limit = () => {
    const l = props.history.limits;
    if (!l) return null;
    return props.measure === "requests" ? l.requests : props.measure === "waitingMs" ? l.waitingMs : props.measure === "cost" ? l.cost : null;
  };
  const hi = () => budgetTop(Math.max(...values(), base() ?? 0, limit() ?? 0, 1e-9) * 1.25, props.budget);
  const hovered = signal<number | null>(null);
  const shown = () => runs()[hovered() ?? runs().length - 1];
  const last = () => runs().length - 1;
  // the run under the pointer: when it ran, its figure, and the baseline's beside it
  const tip = () => {
    const r = hovered() === null ? null : runs()[hovered()!];
    return r ? { title: day(r.created), lines: [props.format(at(r)), ...(base() !== null ? [t("trend.baseline", { v: props.format(base()!) })] : [])] } : null;
  };
  const label = () => `${props.title}: ${values().map(props.format).join(", ")}`;
  const said = () => [trendSaid(runs().map((r) => ({ created: r.created, v: at(r) })), base(), props.format), props.unit ? t("trend.unit", { unit: props.unit }) : ""].filter(Boolean).join(" · ");
  return (
    // the latest run's figure (or the one under the pointer) where a chart's control is
    <Chart testID={`trend-${props.measure}`} class={`${SURFACE.trend} flex-1`} title={props.title} text={said()} figure={<Figure value={props.format(at(shown()))} label={day(shown().created)} />}>
      <BaseButton
        accessibilityLabel={label()}
        disabled={!props.onOpen}
        onPress={() => {
          // the run under the pointer; with Return (no pointer), the latest
          const r = runs()[hovered() ?? runs().length - 1];
          if (r) props.onOpen?.(r.path);
        }}
      >
        <Plot
          data={runs().map((r, i) => ({ v: at(r), i }))}
          y="v"
          yScale={{ type: "linear", domain: [0, hi()] }}
          accessibilityLabel={label()}
          accessibilityValue={tipValue(tip())}
          appearGeneration={props.history.program}
          motion={MOTION}
          crossLineClass={CROSS_LINE}
          tooltipPlacement="pointer"
          tooltipOffset={10}
          tooltipContent={<ChartTip tip={tip()} />}
          onHoverChange={({ index }) => hovered.set(index)}
          // a line through a few runs, not rows; the first and last runs' days under it
          class={`mr-1 ${TICK_ROOM} ${STRIP}`}
        >
          <PlotAxis tickValues={last() > 0 ? [0, last()] : [0]} format={(i) => when(runs()[i]?.created, runs()[i === 0 ? last() : 0]?.created)} labelClass={LABEL.bucket} />
          <If when={base() !== null}>
            {/* the baseline, and up to what sonde check allows */}
            <If when={limit() !== null}>
              <Area y0={() => base()!} y1={() => limit()!} curve="linear" class="fill-muted-foreground/12" />
            </If>
            <Grid y={[base()!]} class={`stroke-muted-foreground/60 ${STROKE.hair}`} style={{ strokeDasharray: DASH.reference }} />
          </If>
          <Budget value={props.budget} say={props.format} />
          <Line curve="linear" class={`stroke-chart-1 ${STROKE.trend}`} dot dotClass="size-1.5 rounded-full bg-chart-1" hoverDotClass="size-2.5 rounded-full border-2 border-card bg-chart-1" />
        </Plot>
      </BaseButton>
    </Chart>
  );
}

// --- what each run's time went to ---

type Makeup = { path: string; created: string; total: number; commit: string; moved: boolean; retry: number; states: Partial<Record<RunState, number>> } & Record<StateFamily | "track", number>;

/** A commit as it is said beside a run: its first seven, and + where the code was changed past it. */
export const commitText = (g?: GitStamp | null) => (g ? `${g.commit.slice(0, 7)}${g.dirty ? "+" : ""}` : "");

/** The runs whose time is known from start to exit, each with what it went to and whether its code was at another
 * commit than the run's before it. */
export function makeupRows(h: ProgramHistory): Makeup[] {
  let before: string | null = null;
  return h.runs.flatMap((r, i) => {
    if (!r.programMs || !r.states?.length) return [];
    const of = { around: 0, computing: 0, store: 0, waiting: 0, track: 0 };
    for (const x of r.states) of[familyOf(x.state)] += x.ms;
    const commit = commitText(h.commits?.[i]);
    const moved = before !== null && commit !== "" && commit !== before;
    if (commit) before = commit;
    return [{ path: r.path, created: r.created, total: r.programMs, commit, moved, retry: r.retryMs ?? 0, states: Object.fromEntries(r.states.map((x) => [x.state, x.ms])), ...of }];
  });
}

/** A commit is said to have changed how long the program takes when it moved its median by this share or more. */
const MOVED = 0.2;

/** The commit that moved the program's time the most, and what of it moved; where none did, what most of it goes to. */
export function makeupSaid(rows: Makeup[]): string {
  if (!rows.length) return "";
  const parts = [...new Set(rows.flatMap((r) => Object.keys(r.states) as RunState[]))];
  // the runs in a row at one commit
  const spells: Makeup[][] = [];
  for (const r of rows) {
    if (!spells.length || r.moved) spells.push([]);
    spells[spells.length - 1].push(r);
  }
  const mid = (of: Makeup[], at: (r: Makeup) => number) => {
    const v = of.map(at).sort((a, b) => a - b);
    return v.length % 2 ? v[(v.length - 1) / 2] : (v[v.length / 2 - 1] + v[v.length / 2]) / 2;
  };
  const steps = spells.slice(1).map((after, i) => ({ after, before: spells[i], a: mid(spells[i], (r) => r.total), b: mid(after, (r) => r.total) }));
  const most = steps.filter((s) => Math.abs(s.b - s.a) >= MOVED * Math.max(1e-9, Math.min(s.a, s.b))).sort((x, y) => Math.abs(y.b - y.a) - Math.abs(x.b - x.a))[0];
  if (most) {
    const by = (k: RunState) => (mid(most.after, (r) => r.states[k] ?? 0) - mid(most.before, (r) => r.states[k] ?? 0)) * Math.sign(most.b - most.a);
    const what = parts.reduce((m, k) => (by(k) > by(m) ? k : m));
    return t("makeup.moved", { commit: most.after[0].commit, a: duration(most.a), b: duration(most.b), change: change(most.a, most.b), what: stateName(what) });
  }
  const all = rows.reduce((n, r) => n + r.total, 0);
  const sum = (k: RunState) => rows.reduce((n, r) => n + (r.states[k] ?? 0), 0);
  const what = parts.reduce((m, k) => (sum(k) > sum(m) ? k : m));
  return t("makeup.most", { what: stateName(what), pct: percent(sum(what) / Math.max(1e-9, all)) });
}
export const makeupLegend = (rows: Makeup[]): LegendItem[] => [
  ...stateLegend(STATE_FAMILIES.filter((k) => rows.some((r) => r[k] > 0))),
  ...(rows.some((r) => r.track > 0.01 * r.total) ? [{ label: t("state.unknown"), swatch: "bg-bar-track" }] : []),
];

/** The commits named over their bars, before they stand on each other. */
const NAMED = 9;

/** A bar a run, oldest first: its time from start to exit, stacked by what it went to; over the first run of another
 * commit, that commit. A bar pressed opens its run. */
export function RunMakeup(props: { rows: Makeup[]; onOpen?: (path: string) => void }) {
  const rows = () => props.rows;
  const peak = () => Math.max(1e-9, ...rows().map((r) => r.total));
  const hovered = signal<number | null>(null);
  const label = () => makeupSaid(rows());
  const named = () => {
    const every = Math.ceil(rows().length / NAMED);
    let last = -Infinity;
    return rows().flatMap((r, i) => {
      if (!r.moved || i - last < every) return [];
      last = i;
      return [{ text: r.commit, x: i, y: r.total, align: "center" as const, class: "-translate-y-full pb-1" }];
    });
  };
  const tip = () => {
    const r = hovered() === null ? null : rows()[hovered()!];
    if (!r) return null;
    const lines = [...STATE_FAMILIES, "track" as const].filter((k) => r[k] >= 0.005 * r.total).map((k) => `${t(k === "track" ? "state.unknown" : `family.${k}`)}: ${duration(r[k])} · ${percent(r[k] / r.total)}`);
    return { title: `${when(r.created, rows()[rows().length - 1].created)} · ${duration(r.total)}`, lines: [...lines, ...(r.retry > 0 ? [t("makeup.retry", { t: duration(r.retry) })] : []), ...(r.commit ? [t(r.moved ? "makeup.newCommit" : "makeup.commit", { commit: r.commit })] : [])] };
  };
  return (
    <If when={!textual()} else={<SimpleTable columns={[t("column.time"), t("makeup.total"), ...STATE_FAMILIES.map((k) => t(`family.${k}`)), t("makeup.commitColumn")]} end={[1, 2, 3, 4, 5]} rows={rows().map((r) => [day(r.created), duration(r.total), ...STATE_FAMILIES.map((k) => duration(r[k])), r.commit || "—"])} />}>
      <BaseButton
        testID="makeup-press"
        accessibilityLabel={label()}
        disabled={!props.onOpen}
        onPress={() => {
          const r = rows()[hovered() ?? rows().length - 1];
          if (r) props.onOpen?.(r.path);
        }}
      >
        <Plot
          testID="makeup"
          data={rows()}
          xScale={{ type: "band", ...BARS.slices }}
          yScale={{ type: "linear", domain: [0, peak() * HEADROOM.plot] }}
          accessibilityLabel={label()}
          accessibilityValue={tipValue(tip())}
          appearGeneration={1}
          motion={MOTION}
          crossLineClass={CROSS_BAND}
          tooltipPlacement="pointer"
          tooltipOffset={10}
          tooltipContent={<ChartTip tip={tip()} />}
          onHoverChange={({ index }) => hovered.set(index)}
          class={`${TICK_ROOM} ${GUTTER_SCALE} ${PLOT}`}
        >
          <Bar value="around" stack="t" class={FAMILY_FILL.around} inactiveOpacity={INACTIVE} />
          <Bar value="computing" stack="t" class={FAMILY_FILL.computing} inactiveOpacity={INACTIVE} />
          <Bar value="store" stack="t" class={FAMILY_FILL.store} inactiveOpacity={INACTIVE} />
          <Bar value="waiting" stack="t" class={FAMILY_FILL.waiting} inactiveOpacity={INACTIVE} />
          <Bar value="track" stack="t" class={FAMILY_FILL.track} inactiveOpacity={INACTIVE} />
          <PlotLabel class={`font-mono ${LABEL.figure}`} texts={named()} />
          <ValueAxis outside peak={peak()} say={duration} />
          <PlotAxis tickValues={rows().length > 1 ? [0, rows().length - 1] : [0]} format={(i) => when(rows()[i]?.created, rows()[i === 0 ? rows().length - 1 : 0]?.created)} labelClass={LABEL.bucket} />
        </Plot>
      </BaseButton>
    </If>
  );
}

/** Two runs' latency as cumulative curves on the same edges: the share of
 * requests done within each time, before dashed and after solid. A curve to
 * the left is faster; where they part says for which requests. */
export function DistributionCompare(props: { latency: [{ leMs: number | null; n: number }[], { leMs: number | null; n: number }[]]; names: [string, string] }) {
  const rows = () => {
    const edges = [...new Set([...props.latency[0], ...props.latency[1]].map((b) => b.leMs).filter((e): e is number => e !== null))].sort((a, b) => a - b);
    const cum = (bs: { leMs: number | null; n: number }[]) => {
      const total = Math.max(1, bs.reduce((s, b) => s + b.n, 0));
      return edges.map((e) => (bs.filter((b) => b.leMs !== null && b.leMs <= e).reduce((s, b) => s + b.n, 0) * 100) / total);
    };
    const a = cum(props.latency[0]);
    const b = cum(props.latency[1]);
    return edges.map((e, i) => ({ e, x: log10(e), a: a[i], b: b[i] }));
  };
  const label = () => t("cdf.text", { a: props.names[0], b: props.names[1] });
  const hovered = signal<number | null>(null);
  // the share of each run's requests done within the time under the pointer
  const tip = () => {
    const r = hovered() === null ? null : rows()[hovered()!];
    return r ? { title: `≤ ${duration(r.e)}`, lines: [`${props.names[0]}: ${percent(r.a / 100)}`, `${props.names[1]}: ${percent(r.b / 100)}`] } : null;
  };
  return (
    <If when={rows().length > 1}>
      <Plot
        testID="distribution-compare"
        data={rows()}
        x="x"
        xScale={{ type: "linear", domain: [rows()[0].x, rows()[rows().length - 1].x] }}
        yScale={{ type: "linear", domain: [0, 100] }}
        accessibilityLabel={label()}
        accessibilityValue={tipValue(tip())}
        motion={MOTION}
        crossLineClass={CROSS_LINE}
        tooltipPlacement="pointer"
        tooltipOffset={10}
        tooltipContent={<ChartTip tip={tip()} />}
        onHoverChange={({ index }) => hovered.set(index)}
        // its scale outside, in the room for one: "95%" never on a curve
        class={`${TICK_ROOM} ${GUTTER_SCALE} ${PLOT}`}
      >
        {/* the median and p95 */}
        <Grid y={[50, 95]} class={GRID} />
        <Line y="a" curve="stepAfter" class={`stroke-muted-foreground/70 ${STROKE.line}`} style={{ strokeDasharray: DASH.reference }} hoverDotClass="size-1.5 rounded-full bg-muted-foreground" />
        <Line y="b" curve="stepAfter" class={`stroke-chart-1 ${STROKE.line}`} hoverDotClass="size-1.5 rounded-full bg-chart-1" />
        <PlotAxis placement="left" tickValues={[50, 95]} format={(v) => percent(v / 100)} labelClass={LABEL.scale} />
        {/* a log scale ticks at its decades: 1 ms, 10 ms, 100 ms, never 3.16 ms */}
        <PlotAxis tickValues={decades(rows()[0].x, rows()[rows().length - 1].x)} format={(v) => duration(10 ** v)} labelClass={LABEL.bucket} />
      </Plot>
    </If>
  );
}
