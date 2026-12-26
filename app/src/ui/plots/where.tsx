// Where: prefixes named, where requests went (flows), when each prefix was
// busy, the map of prefixes, and what the requests cost.

import { computed, signal, Text, token, View } from "nsh";
import { Button as BaseButton } from "nsh/base";
import { Bar, Cell, Grid, Plot, PlotAxis, Rule, Sankey } from "nsh/base/plot";
import { cost, count, duration, percent, costParts } from "../../format";
import { t } from "../../i18n";
import { nearestLimit } from "../../signals";
import type { Profile, Signals } from "../../types";
import { pressedRow, AXIS_LABEL, CROSS_BAND, ChartNote, ChartTip, FLOWS, GUTTER, GUTTER_BOTH, GUTTER_CHARS, HOVER, INACTIVE, LABEL, Legend, MOTION, NoneInStretch, TICK_ROOM, axisName, pct, rowsHeight, tipValue, tail, TimeAxis, BARS, CELLS, TIP, HEAT_RAMP, log10, STROKE, slotMs, type Focus, type LegendItem, FOCUS_RULE, GRID, HEADROOM, PLOT, ValueAxis, nearest, stretch } from "./system";
import { Options, textual, SimpleTable, TONE } from "../kit";
import { costTimeRows, costTimeSaid, prefixLatencySaid, prefixSaid } from "./answers";

// --- prefixes, named ---------------------------------------------------------------


/** How a chart names a set of prefixes: what they all start with is said
 * once (`common`), and each is named by the rest — whole where it fits, cut
 * at its start where it does not, with `…` after one that stands for the
 * folders under it. No two get the same name. */
export function prefixNames(prefixes: { prefix: string; folders?: number }[], max = 20): { common: string; name: (prefix: string) => string } {
  const real = prefixes.filter((x) => x.prefix !== "other" && x.prefix !== "/");
  // what they all start with, as written (`a//b/` and `/a/b/` keep their slashes), back to a folder's edge
  let common = "";
  if (real.length > 1) {
    common = real[0].prefix;
    for (const x of real) while (!x.prefix.startsWith(common)) common = common.slice(0, -1);
    common = common.slice(0, common.lastIndexOf("/") + 1);
    // each keeps a name of its own after it
    const bare = (rest: string) => rest.replace(/\/+/g, "") === "";
    while (common && real.some((x) => bare(x.prefix.slice(common.length)))) common = common.slice(0, common.replace(/\/+$/, "").lastIndexOf("/") + 1);
    // slashes alone are nothing shared
    if (bare(common)) common = "";
  }
  const names = new Map<string, string>();
  const taken = new Set<string>();
  for (const x of real) {
    const own = `${x.prefix.slice(common.length)}${x.folders ? "…" : ""}`;
    let shown = tail(own, max);
    // two cut to the same name: the whole of it rather than a name that lies
    if (taken.has(shown)) shown = own;
    taken.add(shown);
    names.set(x.prefix, shown);
  }
  // the rest of them, in words: never the raw "other"
  return { common, name: (prefix) => names.get(prefix) ?? (prefix === "other" ? t("flows.otherPrefixes") : prefix) };
}

/** Under a chart of prefixes: what they all start with, and that `…` marks one shown with the folders under it. */
export function PrefixNote(props: { prefixes: { prefix: string; folders?: number }[]; common: string; gutter?: boolean }) {
  const folded = () => props.prefixes.some((x) => (x.folders ?? 0) > 0);
  return (
    <If when={props.common || folded()}>
      <ChartNote testID="prefix-note" gutter={props.gutter}>
        {[props.common ? t("prefix.under", { path: props.common }) : "", folded() ? t("prefix.foldedNote") : ""].filter(Boolean).join(" · ")}
      </ChartNote>
    </If>
  );
}

/** A prefix in full, for a tooltip: its whole path, and the folders it stands for. */
const prefixTitle = (x: { prefix: string; folders?: number }) => (x.folders ? `${x.prefix} ${t("prefix.folders", { n: x.folders })}` : x.prefix);

// --- where requests went -----------------------------------------------------------

/** The flows' colours are roles, as every chart's: the requests in the bar's colour from the kind of
 * request through its prefix, and each answer in its outcome's tone (`TONE`), the ribbons into it
 * turning to that tone. */
const OUTCOME_FILL: Record<string, string> = { ok: "fill-bar", "not found": "fill-status-miss", "client error": "fill-status-client", "server error": "fill-status-server" };
const OUTCOME_TO: Record<string, string> = { ok: "to-bar/40", "not found": "to-status-miss/40", "client error": "to-status-client/40", "server error": "to-status-server/40" };

/**
 * Where a run's requests went: from each kind of request to the
 * prefixes it touched, and from each prefix to how it was answered. The
 * widths are requests; the pointer over a node keeps its flows and fades the rest.
 */
export function Flows(props: { profile: Profile }) {
  const nodes = computed(() => {
    const names: string[] = [];
    for (const f of props.profile.flows) for (const n of [f.source, f.target]) if (!names.includes(n)) names.push(n);
    return names.map((name) => ({ name, stage: OUTCOME_FILL[name] ? 2 : props.profile.groups.some((g) => g.kind === name) || name === "other operations" ? 0 : 1 }));
  });
  const links = () => {
    const at = new Map(nodes().map((n, i) => [n.name, i]));
    return props.profile.flows.map((f) => ({ source: at.get(f.source)!, target: at.get(f.target)!, value: f.value }));
  };
  // prefixes by what tells them apart; what they share is said once under the chart
  const named = () => prefixNames(props.profile.prefixes, GUTTER_CHARS - 6);
  const short = (n: string) => named().name(n);
  const name = (n: { name: string }) => (n.name === "other operations" ? t("flows.otherOps") : n.name === "other prefixes" ? t("flows.otherPrefixes") : OUTCOME_FILL[n.name] ? t(`flows.${n.name.replace(" ", "")}` as never) : short(n.name));
  const fill = (n: { name: string; stage: number }) => (n.stage === 2 ? OUTCOME_FILL[n.name] : "fill-bar");
  const to = (n: { name: string; stage: number }) => (n.stage === 2 ? OUTCOME_TO[n.name] : "to-bar/25");
  // a node's requests: what came in, or (the first column) what went out
  const through = (n: { name: string }) => {
    const sum = (side: "source" | "target") => props.profile.flows.reduce((s, f) => (f[side] === n.name ? s + f.value : s), 0);
    return Math.max(sum("source"), sum("target"));
  };
  // the middle column's nodes (the prefixes), most requests first, each with its count: what their labels would say
  const ranked = computed(() => nodes().filter((n) => n.stage === 1).sort((a, b) => through(b) - through(a)));
  const middle = () => ranked().map((n, i) => `${i + 1}: ${name(n)} ${count(through(n))}`);
  // a middle node's label: its number in the note (a name there would stand over the ribbons that cross its column)
  const rank = (n: { name: string }) => ranked().findIndex((x) => x.name === n.name) + 1;
  const hovered = signal<number | null>(null);
  // the node under the pointer: its name whole, what went through it and its share
  const tip = () => {
    const n = hovered() === null ? null : nodes()[hovered()!];
    if (!n) return null;
    const all = props.profile.flows.filter((f) => OUTCOME_FILL[f.target]).reduce((s, f) => s + f.value, 0);
    const whole = n.stage === 1 && n.name !== "other prefixes" ? prefixTitle(props.profile.prefixes.find((x) => x.prefix === n.name) ?? { prefix: n.name }) : name(n);
    return { title: whole, lines: [`${t("runs.requestsN", { n: through(n) })} · ${pct(through(n) / Math.max(all, 1))}`] };
  };
  const label = () => {
    const ok = props.profile.flows.filter((f) => f.target === "ok").reduce((s, f) => s + f.value, 0);
    const all = props.profile.flows.filter((f) => OUTCOME_FILL[f.target]).reduce((s, f) => s + f.value, 0);
    const top = props.profile.prefixes[0];
    return t("flows.text", { n: all, ok: pct(ok / Math.max(all, 1)), prefix: top?.prefix ?? "", share: pct((top?.requests ?? 0) / Math.max(all, 1)) });
  };
  return (
    <If when={props.profile.flows.length > 0}>
      <View class="gap-1">
      <Plot
        testID="flows"
        data={nodes()}
        accessibilityLabel={label()}
        accessibilityValue={tipValue(tip())}
        tooltipPlacement="pointer"
        tooltipOffset={10}
        tooltipContent={<ChartTip tip={tip()} />}
        onHoverChange={({ index }) => hovered.set(index)}
        appearGeneration={1}
        motion={MOTION}
        // not rows: names stand at both edges, in the one gutter either side
        class={`${GUTTER_BOTH} mt-2 ${FLOWS}`}
      >
        <Sankey
          links={links()}
          nodeWidth={7}
          nodePadding={30}
          nodeCornerRadius={TIP.cell}
          valueScale="linear"
          minLinkWidth={1.5}
          nodeClass={(n) => fill(n)}
          linkBackgroundClass={(l) => `bg-linear-to-r from-bar/25 ${to(nodes()[l.target])}`}
          hoverDim={1 - INACTIVE}
          // one line, name then count, beside the first and last columns' nodes, in the gutters; a middle node's
          // (a prefix) would stand over the ribbons that cross its column (Native Shell places it above its node:
          // docs/dev/nsh-issues.md), so it is labelled with its number, its name and count the note's under the chart
          nodeLabel={(n) => (n.stage === 1 ? `${rank(n)}` : `${axisName(name(n))} · ${count(through(n))}`)}
          nodeLabelClass={LABEL.node}
        />
      </Plot>
      <If when={middle().length > 0}>
        <ChartNote gutter testID="flows-prefixes">{t("flows.middle", { list: middle().join(" · ") })}</ChartNote>
      </If>
      <PrefixNote prefixes={props.profile.prefixes} common={named().common} gutter />
      </View>
    </If>
  );
}

// --- when, and where ---------------------------------------------------------------

/** Requests by prefix and slice of the run: when each part of the key space was busy. */
export function Heat(props: { profile: Profile; range?: [number, number] | null }) {
  const p = () => props.profile;
  // a stretch chosen on the timeline: its slices only, as every chart over time
  const from = () => props.range?.[0] ?? 0;
  const to = () => props.range?.[1] ?? p().rate.length - 1;
  const bins = () => p().rate.map((_, i) => `${i}`).slice(from(), to() + 1);
  // a row's name keeps its end (what tells two prefixes apart); the tooltip has it whole
  const named = computed(() => prefixNames(p().prefixes, GUTTER_CHARS));
  const names = computed(() => p().prefixes.map((x) => (x.prefix === "other" ? t("flows.otherPrefixes") : named().name(x.prefix))));
  const whole = (i: number) => {
    const x = p().prefixes[i];
    return !x ? "" : x.prefix === "other" ? t("flows.otherPrefixes") : prefixTitle(x);
  };
  const rows = computed(() => p().heat.filter((c) => c.bin >= from() && c.bin <= to()).map((c) => ({ x: `${c.bin}`, y: names()[c.prefix] ?? "", n: c.n, bin: c.bin, prefix: c.prefix })));
  const hovered = signal<number | null>(null);
  // of the whole run, so a stretch keeps the colors it had
  const max = () => p().heat.reduce((m, r) => Math.max(m, r.n), 1);
  const tip = () => {
    const r = hovered() === null ? null : rows()[hovered()!];
    return r ? { title: whole(r.prefix), lines: [`+${duration(slotMs(p(), r.bin))} – +${duration(slotMs(p(), r.bin + 1))}`, t("runs.requestsN", { n: r.n })] } : null;
  };
  const label = () => {
    const top = p().prefixes[0];
    return top ? t("heat.text", { prefix: top.prefix, n: top.peakPerSecond }) : "";
  };
  return (
    <If
      when={p().heat.length > 0 && bins().length > 1}
      // too few slices for a map: each prefix's requests and its busiest second, as figures
      else={<If when={p().prefixes.length > 0}><SimpleTable columns={[t("common.prefix"), t("heat.requests"), t("heat.peak"), t("heat.errors")]} rows={p().prefixes.map((x, i) => [whole(i), count(x.requests), count(x.peakPerSecond), count(x.errors)])} /></If>}
    >
      <View class="gap-1">
      <If when={rows().length > 0} else={<NoneInStretch />}>
      <Plot
        testID="heat"
        data={rows()}
        xScale={{ type: "band", domain: bins(), paddingInner: CELLS.heat }}
        yScale={{ type: "band", domain: names(), paddingInner: CELLS.heat }}
        // by the square root: one hot cell does not wash out the rest
        colorScale={{ type: "sequential", domain: [0, Math.sqrt(max())], range: HEAT_RAMP() }}
        accessibilityLabel={label()}
        accessibilityValue={tipValue(tip())}
        appearGeneration={1}
        motion={MOTION}
        tooltipPlacement="pointer"
        tooltipOffset={10}
        tooltipContent={<ChartTip tip={tip()} />}
        onHoverChange={({ index }) => hovered.set(index)}
        class={`${TICK_ROOM} ${GUTTER}`}
        style={{ height: rowsHeight(names().length) }}
      >
        <Cell x="x" y="y" value={(_, i) => Math.sqrt(rows()[i]?.n ?? 0)} cornerRadii={TIP.cell} inactiveOpacity={INACTIVE} stagger={0.2} hoverCellClass={HOVER} />
        <PlotAxis placement="left" labelClass={AXIS_LABEL} />
        <TimeAxis domain={[slotMs(p(), from()), slotMs(p(), to() + 1)]} slices={bins().length} />
      </Plot>
      </If>
      <PrefixNote prefixes={p().prefixes} common={named().common} gutter />
      </View>
    </If>
  );
}

/** Which prefixes were slow or failed, and when: the heat map's grid (a prefix a row, a slice a column), each cell's
 * tone its requests' p95 on a log ramp (of the whole run, so a stretch keeps its tones), and a cell where a request
 * failed ringed in the failure's tone, in the throttle's where the store asked to slow down. Where a prefix went hot
 * and slow, or the store pushed back on one part of the key space, it shows in one row. */
export function PrefixLatency(props: { profile: Profile; range?: [number, number] | null }) {
  const p = () => props.profile;
  const from = () => props.range?.[0] ?? 0;
  const to = () => props.range?.[1] ?? p().rate.length - 1;
  const bins = () => p().rate.map((_, i) => `${i}`).slice(from(), to() + 1);
  // (once a change, not once a cell: the cells' value functions read them)
  const named = computed(() => prefixNames(p().prefixes, GUTTER_CHARS));
  const names = computed(() => p().prefixes.map((x) => (x.prefix === "other" ? t("flows.otherPrefixes") : named().name(x.prefix))));
  const whole = (i: number) => {
    const x = p().prefixes[i];
    return !x ? "" : x.prefix === "other" ? t("flows.otherPrefixes") : prefixTitle(x);
  };
  const rows = computed(() =>
    p()
      .heat.filter((c) => c.p95Ms != null && c.bin >= from() && c.bin <= to())
      .map((c) => ({ x: `${c.bin}`, y: names()[c.prefix] ?? "", n: c.n, p95: c.p95Ms!, failed: c.failed ?? 0, throttled: c.throttled ?? 0, bin: c.bin, prefix: c.prefix })),
  );
  const hovered = signal<number | null>(null);
  // of the profile drawn (a stretch's own once reckoned: its tones and legend are its own), on a log scale: a
  // tenfold slower cell is a step, not the whole ramp
  const scale = () => prefixLatencyScale(p());
  const tip = () => {
    const r = hovered() === null ? null : rows()[hovered()!];
    return r
      ? {
          title: whole(r.prefix),
          lines: [`+${duration(slotMs(p(), r.bin))} – +${duration(slotMs(p(), r.bin + 1))} · ${t("runs.requestsN", { n: r.n })}`, [`p95 ${duration(r.p95)}`, r.failed > 0 ? t("prefixLatency.failedN", { n: r.failed }) : "", r.throttled > 0 ? t("saturation.throttledN", { n: r.throttled }) : ""].filter(Boolean).join(" · ")],
        }
      : null;
  };
  return (
    <View class="gap-1">
      <If when={rows().length > 0} else={<NoneInStretch />}>
        <Plot
          testID="prefix-latency"
          data={rows()}
          xScale={{ type: "band", domain: bins(), paddingInner: CELLS.heat }}
          yScale={{ type: "band", domain: names(), paddingInner: CELLS.heat }}
          colorScale={{ type: "sequential", domain: scale(), range: HEAT_RAMP() }}
          accessibilityLabel={prefixLatencySaid(p(), props.range)}
          accessibilityValue={tipValue(tip())}
          appearGeneration={1}
          motion={MOTION}
          tooltipPlacement="pointer"
          tooltipOffset={10}
          tooltipContent={<ChartTip tip={tip()} />}
          onHoverChange={({ index }) => hovered.set(index)}
          class={`${TICK_ROOM} ${GUTTER}`}
          style={{ height: rowsHeight(names().length) }}
        >
          <Cell x="x" y="y" value={(_, i) => log10(Math.max(rows()[i]?.p95 ?? 0, LEAST_MS))} cornerRadii={TIP.cell} inactiveOpacity={INACTIVE} stagger={0.2} hoverCellClass={HOVER} />
          {/* a cell where a request failed: ringed, in the throttle's tone where the store asked to slow down */}
          <Cell x="x" y="y" value={(_, i) => ((rows()[i]?.failed ?? 0) > 0 && !rows()[i]?.throttled ? 1 : (undefined as unknown as number))} cornerRadii={TIP.cell} class={`fill-transparent stroke-status-server ${STROKE.link}`} />
          <Cell x="x" y="y" value={(_, i) => ((rows()[i]?.throttled ?? 0) > 0 ? 1 : (undefined as unknown as number))} cornerRadii={TIP.cell} class={`fill-transparent stroke-status-throttled ${STROKE.link}`} />
          <PlotAxis placement="left" labelClass={AXIS_LABEL} />
          <TimeAxis domain={[slotMs(p(), from()), slotMs(p(), to() + 1)]} slices={bins().length} />
        </Plot>
      </If>
      <PrefixNote prefixes={p().prefixes} common={named().common} gutter />
    </View>
  );
}

/** The fastest p95 a cell's tone tells apart: under it, one tone. */
const LEAST_MS = 0.1;
/** The ramp of the prefixes' p95s, as logs: from the fastest cell's to the slowest's, a decade at least. */
export function prefixLatencyScale(p: Pick<Profile, "heat">): [number, number] {
  const ms = p.heat.flatMap((c) => (c.p95Ms != null ? [log10(Math.max(c.p95Ms, LEAST_MS))] : []));
  if (!ms.length) return [0, 1];
  const lo = Math.min(...ms);
  return [lo, Math.max(lo + 1, Math.max(...ms))];
}

/** The prefixes' p95s' legend: the ramp's two ends as times, and the rings where a request failed or was throttled. */
export function prefixLatencyLegend(p: Pick<Profile, "heat">, range?: [number, number] | null): LegendItem[] {
  const cells = p.heat.filter((c) => c.p95Ms != null && (!range || (c.bin >= range[0] && c.bin <= range[1])));
  if (!cells.length) return [];
  const [lo, hi] = prefixLatencyScale(p);
  return [
    { label: t("prefixLatency.fast", { t: duration(10 ** lo) }), swatch: "bg-heat-low" },
    { label: t("prefixLatency.slow", { t: duration(10 ** hi) }), swatch: "bg-heat-high" },
    ...(cells.some((c) => (c.failed ?? 0) > 0 && !c.throttled) ? [{ label: t("prefixLatency.failed"), swatch: "border-status-server", line: "solid" as const }] : []),
    ...(cells.some((c) => (c.throttled ?? 0) > 0) ? [{ label: t("saturation.throttled"), swatch: "border-status-throttled", line: "solid" as const }] : []),
  ];
}

/** S3's documented rates per prefix: reads and writes a second. */
const READS_PER_S = 11000;
const WRITES_PER_S = 3500;

/** Where a run's requests went by prefix, and how near each came to S3's per-prefix limit (11,000 reads,
 * 3,500 writes a second): a bar each, most requests first, its length the requests, and beside it the busiest
 * second and its share of the limit; a prefix past half its limit in the warning tone. (What they cost is "What
 * did the requests cost?".) */
export function PrefixUse(props: { profile: Profile; /** each prefix's busiest second against S3's limit, as the signals count it */ rates?: Signals["prefixes"]; max?: number; /** the prefix chosen, and a press on a bar: the operations with a request under it (pressed again, let go) */ selected?: string | null; onSelect?: (prefix: string | null) => void }) {
  const items = computed(() => props.profile.prefixes.filter((x) => x.prefix !== "other" && x.requests > 0).sort((a, b) => b.requests - a.requests));
  const rows = computed(() => items().slice(0, props.max ?? 8));
  // of S3's limit for a prefix: the signals' count, or the profile's peaks
  const limit = (x: Profile["prefixes"][number]) => nearestLimit(props.rates?.find((r) => r.prefix === x.prefix) ?? { readShare: x.peakReads / READS_PER_S, writeShare: x.peakWrites / WRITES_PER_S });
  const share = (x: Profile["prefixes"][number]) => limit(x).share;
  const hot = (x: Profile["prefixes"][number]) => share(x) >= 0.5;
  const nearest = () => [...items()].sort((a, b) => share(b) - share(a))[0];
  // prefixes by what tells them apart; what they share is said once under the chart
  const named = computed(() => prefixNames(items(), GUTTER_CHARS));
  const hovered = signal<number | null>(null);
  const tip = () => {
    const x = hovered() === null ? null : rows()[hovered()!];
    if (!x) return null;
    return {
      title: prefixTitle(x),
      lines: [
        t("prefixUse.requests", { n: x.requests }) + (x.errors ? ` · ${t("timeline.errors", { n: x.errors })}` : ""),
        t("limits.line", { reads: x.peakReads, rpct: Math.round((x.peakReads / READS_PER_S) * 100), writes: x.peakWrites, wpct: Math.round((x.peakWrites / WRITES_PER_S) * 100) }),
        ...(x.cost ? [cost(x.cost, props.profile.cost.currency)] : []),
        ...(props.onSelect ? [t(x.prefix === props.selected ? "plots.pressAgain" : "prefixUse.press")] : []),
      ],
    };
  };
  /** The bar chosen; what it leaves out turns the track's. */
  const chosen = computed(() => (props.selected == null ? -1 : rows().findIndex((x) => x.prefix === props.selected)));
  /** A bar pressed (under the pointer; with Return, the busiest): its operations, or, pressed again, all of them. */
  const press = () => {
    const i = pressedRow(hovered(), rows(), (x) => x.requests);
    const x = i === null ? null : rows()[i];
    if (x) props.onSelect?.(i === chosen() ? null : x.prefix);
  };
  // at a bar's end: its requests, then its busiest second (how near S3's limit the nearest came is said once, under
  // the chart; each prefix's in its tooltip); a run under a second has no second to be busiest in: its count alone
  const figure = (x: Profile["prefixes"][number]) => (props.profile.wallMs < 1000 ? count(x.requests) : [count(x.requests), t("prefixUse.peak", { n: count(x.peakPerSecond) })].join(" · "));
  const label = () => prefixSaid(props.profile);
  return (
    <If when={rows().length > 0}>
      <If
        when={!textual()}
        else={<SimpleTable columns={[t("common.prefix"), t("figure.requests"), t("limits.reads"), t("limits.writes"), t("profile.cost")]} rows={items().map((x) => [x.prefix, count(x.requests), t("prefixUse.perSecond", { n: count(x.peakReads) }), t("prefixUse.perSecond", { n: count(x.peakWrites) }), cost(x.cost ?? 0, props.profile.cost.currency)])} selected={items().some((x) => x.prefix === props.selected) ? items().findIndex((x) => x.prefix === props.selected) : null} onSelect={props.onSelect ? (i) => props.onSelect!(i === null || items()[i]?.prefix === props.selected ? null : (items()[i]?.prefix ?? null)) : undefined} />}
      >
        <View class="gap-1">
          <BaseButton testID="prefix-use-press" accessibilityLabel={label()} disabled={!props.onSelect} onPress={press} class="rounded-(--radius)">
          <Plot
            testID="prefix-use"
            data={rows()}
            yScale={{ type: "band", ...BARS.rows }}
            xScale={{ type: "linear", domain: [0, Math.max(...rows().map((r) => r.requests), 1) * 1.9] }}
            // calm in the bar's colour; past half of S3's limit, the warning's; what a bar chosen leaves out, the track's
            colorScale={{ type: "ordinal", domain: ["calm", "hot", "out"], range: [token("bar" as never) as unknown as string, token("warn" as never) as unknown as string, token("bar-track" as never) as unknown as string] }}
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
            <Bar value="requests" color={(_, i) => (chosen() >= 0 && i !== chosen() ? "out" : rows()[i] && hot(rows()[i]) ? "hot" : "calm")} cornerRadii={TIP.across} inactiveOpacity={INACTIVE} stagger={0.3} label={(_, i) => (rows()[i] ? figure(rows()[i]) : "")} labelClass={LABEL.bar} />
            <PlotAxis placement="left" format={(i) => axisName(rows()[i] ? named().name(rows()[i].prefix) : "")} labelClass={AXIS_LABEL} />
          </Plot>
          </BaseButton>
          <If when={rows().some(hot)}>
            <Legend gutter items={[{ label: t("prefixUse.hot"), swatch: TONE.warn.fill }]} />
          </If>
          {/* how near the busiest second came to what S3 serves one prefix */}
          <If when={nearest() && share(nearest()!) > 0}>
            <ChartNote gutter testID="prefix-limit">{t(`prefixUse.limit.${limit(nearest()!).kind}`, { prefix: named().name(nearest()!.prefix), pct: percent(share(nearest()!)) })}</ChartNote>
          </If>
          <PrefixNote prefixes={items()} common={named().common} gutter />
        </View>
      </If>
    </If>
  );
}

/** What the run's requests cost, by kind: a bar each, dearest
 * first, with its share of the whole. */
export function CostBy(props: { signals: Signals; max?: number }) {
  const c = () => props.signals.cost;
  const rows = computed(() => c().kinds.filter((x) => x.cost > 0).slice(0, props.max ?? 8));
  const hovered = signal<number | null>(null);
  const label = () => (rows()[0] ? t("costBy.text", { op: rows()[0].kind, pct: percent(rows()[0].share), total: cost(c().amount, c().currency) }) : "");
  // every row's cost in one unit (all of them thousandths of a cent, or none): the figure at the bar, the unit once under the chart
  const parts = computed(() => rows().map((r) => costParts(r.cost, c().currency)));
  const unit = () => (parts().length && parts().every((x) => x.per1000 === parts()[0].per1000) ? parts()[0].unit : null);
  const money = (v: number) => (unit() ? costParts(v, c().currency).figure : cost(v, c().currency));
  const tip = () => {
    const r = hovered() === null ? null : rows()[hovered()!];
    return r ? { title: r.kind, lines: [`${cost(r.cost, c().currency)} · ${percent(r.share)}`, t("costBy.line", { n: count(r.billed), class: t(`costBy.${r.class}`) })] } : null;
  };
  return (
    <If when={!textual()} else={<SimpleTable columns={[t("column.kind"), t("figure.requests"), t("profile.cost"), t("profile.share")]} rows={rows().map((r) => [r.kind, count(r.requests), cost(r.cost, c().currency), percent(r.share)])} />}>
      <View class="gap-1">
      <Plot
        testID="profile-cost"
        data={rows()}
        yScale={{ type: "band", ...BARS.rows }}
        xScale={{ type: "linear", domain: [0, Math.max(...rows().map((r) => r.cost), 1e-12) * 1.6] }}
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
        {/* what each cost, in money, then its share: the bar is of the money (the unit is said once, under the chart) */}
        <Bar value="cost" class="fill-chart-1" cornerRadii={TIP.across} inactiveOpacity={INACTIVE} stagger={0.3} label={(_, i) => `${money(rows()[i].cost)} · ${percent(rows()[i].share)}`} labelClass={LABEL.bar} />
        <PlotAxis placement="left" format={(i) => axisName(rows()[i]?.kind ?? "")} labelClass={AXIS_LABEL} />
      </Plot>
      <If when={unit()}>{(u) => <ChartNote gutter testID="cost-unit">{t("costBy.unit", { unit: u() })}</ChartNote>}</If>
      </View>
    </If>
  );
}

// --- what the run cost, over time ------------------------------------------------------

/** What the run cost over time, slice by slice: what it spent, its requests and its bytes out as egress, stacked —
 * egress drawn quiet where it is what it would be (where they were read from is not known). What it wrote and left
 * stored is money a month, not money spent: said in the sentence and the tooltip, never stacked on the rest (D-623). */
export function CostOverTime(props: { profile: Profile; range?: [number, number] | null; focus?: Focus }) {
  const p = () => props.profile;
  const currency = () => p().cost.currency;
  const rows = () => stretch(costTimeRows(p()), props.range);
  const total = (r: { requests: number; transfer: number }) => r.requests + r.transfer;
  const top = computed(() => Math.max(1e-9, ...rows().map(total)) * HEADROOM.plot);
  const hovered = signal<number | null>(null);
  const label = () => costTimeSaid(p(), props.range);
  const money = (v: number) => cost(v, currency());
  const tip = () => {
    const r = hovered() === null ? null : rows()[hovered()!];
    return r ? { title: `+${duration(r.tMs)}`, lines: [`${t("costTime.requests")} ${money(r.requests)} · ${t(transferKey(p()))} ${money(r.transfer)}`, `${t("costTime.storage")} ${money(r.storage)}`] } : null;
  };
  const focused = () => (hovered() === null ? nearest(rows(), props.focus?.() ?? null) : null);
  return (
    // (a stretch that only left bytes stored spent nothing in it: said so in the chart's room)
    <If when={rows().some((r) => total(r) > 0)} else={<NoneInStretch />}>
      <Plot
        testID="cost-over-time"
        data={rows()}
        xScale={{ type: "band", ...BARS.slices }}
        yScale={{ type: "linear", domain: [0, top()] }}
        accessibilityLabel={label()}
        accessibilityValue={tipValue(tip())}
        appearGeneration={1}
        motion={MOTION}
        crossLineClass={CROSS_BAND}
        tooltipPlacement="pointer"
        tooltipOffset={10}
        tooltipContent={<ChartTip tip={tip()} />}
        onHoverChange={({ index }) => {
          hovered.set(index);
          props.focus?.set(index === null ? null : rows()[index].tMs + p().binMs / 2);
        }}
        class={`${TICK_ROOM} ${PLOT} w-full`}
      >
        <Grid y={[0]} class={GRID} />
        {/* one stem per slice: its requests, then its bytes out (quiet where it is what egress would be) */}
        <Bar value="requests" stack="cost" class="fill-chart-1" inactiveOpacity={INACTIVE} />
        <Bar value="transfer" stack="cost" class={egressIf(p()) ? "fill-chart-4/40" : "fill-chart-4"} cornerRadii={TIP.up} inactiveOpacity={INACTIVE} />
        <Rule value={(_, i) => (i === focused() ? top() : (undefined as unknown as number))} base={0} class={FOCUS_RULE} />
        <TimeAxis domain={[rows()[0]?.tMs ?? 0, (rows()[rows().length - 1]?.tMs ?? 0) + p().binMs]} slices={rows().length} />
        <ValueAxis peak={top() / HEADROOM.plot} say={money} />
      </Plot>
    </If>
  );
}

/** Whether the run's egress is what it would be: where its bytes were read from is not known. */
const egressIf = (p: Profile) => p.cost.transfer?.egress === "unknown";
/** What the run's bytes out are named: egress when charged, egress if read from outside the region when not known. */
const transferKey = (p: Profile) => (egressIf(p) ? "costTime.transferIf" : "costTime.transfer");

/** What the cost chart draws: each part there is. */
export function costTimeLegend(p: Profile): LegendItem[] {
  const rows = costTimeRows(p);
  const any = (k: "requests" | "transfer" | "storage") => rows.some((r) => r[k] > 0);
  return [
    ...(any("requests") ? [{ label: t("costTime.requests"), swatch: "bg-chart-1" }] : []),
    ...(any("transfer") ? [{ label: t(transferKey(p)), swatch: egressIf(p) ? "bg-chart-4/40" : "bg-chart-4" }] : []),
  ];
}
