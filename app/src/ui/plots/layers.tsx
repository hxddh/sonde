// A run through its layers over one time: the line of the program, the operation, the requests, the processor; and
// how many requests each operation of a kind took, one after another.

import { computed, signal, Text, View } from "nsh";
import { Button as BaseButton } from "nsh/base";
import { Bar, Cell, Dot, Grid, Line, Plot, PlotAxis } from "nsh/base/plot";
import { bytes, count, decimal, duration, percent } from "../../format";
import { t } from "../../i18n";
import { say } from "../../phrases";
import type { OperationKind, RunTimeline, Why } from "../../types";
import { type Picked, placeOf, placesOf, slicesOf } from "./picked";
import { stateLegend, stateName } from "./whole";
import { BREAK, Button, SimpleTable, TEXT, textual, WIDTH } from "../kit";
import { AXIS_LABEL, axisName, BARS, CELLS, ChartTip, CROSS_BAND, CROSS_LINE, DASH, familyOf, type Focus, GRID, GUTTER, HEADROOM, HOVER, INACTIVE, LABEL, layerTones, Legend, type LegendItem, MOTION, PLOT, pressedRow, rowsHeight, STRIP, STROKE, TICK_ROOM, TimeAxis, TIP, tipValue, ValueAxis } from "./system";

export type { Picked } from "./picked";
const operationOf = (p: Picked | null) => (p && "operation" in p ? p.operation : null);

/** Operations as said ("30 commits to demo/orders"). */
export const kindName = (k: Pick<OperationKind, "phrases" | "text">) => say(k.phrases, k.text);

/** What is chosen, in words. */
export const pickedName = (w: Why, p: Picked): string => {
  if ("operation" in p) return w.operations[p.operation] ? kindName(w.operations[p.operation]) : "";
  if ("state" in p) return stateName(p.state);
  if ("process" in p) return t("layers.process", { pid: `${p.process}` });
  return "problem" in p ? t("layers.problem") : (placeOf(p, w) ?? "");
};

/** Whether a cell of the timeline (`[slice, line, operation, …]`) is of what is chosen. */
export function cellsOf(w: Why, p: Picked | null): (c: RunTimeline["cells"][number]) => boolean {
  if (!p) return () => true;
  if ("operation" in p) return (c) => c[2] === p.operation;
  const slices = slicesOf(p, w);
  if (slices) return (c) => slices.has(c[0]);
  const place = placeOf(p, w);
  const places = place === null ? null : placesOf(place, w);
  return (c) => !!places?.has(w.timeline?.lines[c[1]] ?? "");
}

type Row = { name: string; line?: number; operation?: number; process?: number; problem?: string; whole?: boolean };
/** The rows of the layers: the first problems, what the whole run went to, each process, each line of the program, then each kind of operation that sent something in it. */
function rowsOf(w: Why, problemName?: (diagnosis: string) => string): Row[] {
  const tl = w.timeline!;
  const sent = new Set(tl.cells.map((c) => c[2]));
  return [
    ...(tl.problems ?? []).map((p) => ({ name: problemName?.(p.diagnosis) ?? t("layers.problem"), problem: p.diagnosis })),
    ...(w.whole ? [{ name: t("layers.whole"), whole: true }] : []),
    ...(w.whole?.processes ?? []).map((p) => ({ name: t("layers.process", { pid: `${p.pid}` }), process: p.pid })),
    ...tl.lines.map((name, line) => ({ name, line })),
    ...w.operations.flatMap((k, operation) => (sent.has(operation) ? [{ name: kindName(k), operation }] : [])),
  ];
}

/** The slices shown of a timeline: all, or those a stretch (ms from the first request) holds. */
function shownOf(tl: RunTimeline, domainMs?: [number, number] | null): [number, number] {
  if (!domainMs) return [0, tl.slices - 1];
  const at = (ms: number) => Math.max(0, Math.min(tl.slices - 1, Math.floor((ms - tl.fromMs) / tl.sliceMs)));
  return [at(domainMs[0]), Math.max(at(domainMs[0]), at(domainMs[1] - 1e-9))];
}

/** Whether the layers have anything to lay beside the requests: a line, or operations of more than one request. */
export const hasLayers = (w: Why | null | undefined) => !!w?.timeline && (w.timeline.lines.length > 0 || w.operations.some((k) => k.requests > k.count));

/** The layers in a sentence: the line the most time in flight was sent from and its operations, or (one chosen) what
 * the other layers hold of it. */
export function layersSaid(w: Why, picked: Picked | null): string {
  const tl = w.timeline!;
  const own = say(w.own?.phrases, w.own?.text);
  const mine = tl.cells.filter(cellsOf(w, picked));
  // nothing chosen: where it stood still the longest, else its own work
  const quiet = w.whole?.quiet ? say(w.whole.quiet.phrases, w.whole.quiet.text) : "";
  const first = quiet || own;
  if (!picked) return first ? first.charAt(0).toUpperCase() + first.slice(1) : "";
  const sent = mine.reduce((n, c) => n + c[3], 0);
  // what the other layer holds of it, the most requests first
  const other = "operation" in picked ? 1 : 2;
  const by = new Map<number, number>();
  for (const c of mine) if (c[other] >= 0) by.set(c[other], (by.get(c[other]) ?? 0) + c[3]);
  const names = [...by.entries()]
    .filter(([, n]) => n > 0)
    .sort((a, b) => b[1] - a[1])
    .slice(0, 3)
    .map(([i, n]) => t("layers.part", { what: "operation" in picked ? tl.lines[i] : kindName(w.operations[i]), n: count(n) }));
  return [t("layers.picked", { what: pickedName(w, picked), n: count(sent) }), ...names].join(" · ");
}

/** What the layers' colours are, those drawn alone. */
export function layersLegend(w: Why): LegendItem[] {
  const tl = w.timeline!;
  return [
    { label: t("layers.inFlight"), swatch: "bg-chart-1" },
    ...(tl.at?.length ? [{ label: t("layers.own"), swatch: "bg-heat-low" }] : []),
    ...stateLegend((w.whole?.states ?? []).map(familyOf)).filter((s) => s.swatch !== "bg-chart-1"),
    ...(tl.problems?.length ? [{ label: t("layers.problems"), swatch: "bg-foreground" }] : []),
    ...(tl.cells.some((c) => c[5] > 0) ? [{ label: t("lanes.failed"), swatch: "bg-status-server" }] : []),
    ...(tl.cpu?.length ? [{ label: t("layers.cpu"), swatch: "border-foreground", line: "solid" as const }] : []),
  ];
}

/** The run in even slices, a layer over another: a row for the first problems (where their requests were sent), for
 * what the whole run went to and for each process; then a row for each line of the program and each kind of operation, lit
 * where its requests were in flight (a line quietly where the program was at it with none), and under them how many
 * requests were in flight and how many processors were busy. A row pressed is chosen: the rest show what is its. */
export function Layers(props: { why: Why; picked: Picked | null; onPick: (p: Picked | null) => void; domainMs?: [number, number] | null; focus?: Focus; /** a diagnosis, named */ problemName?: (diagnosis: string) => string }) {
  const tl = () => props.why.timeline!;
  const names = computed(() => rowsOf(props.why, props.problemName));
  const range = () => shownOf(tl(), props.domainMs);
  const from = () => tl().fromMs + range()[0] * tl().sliceMs;
  const slices = () => range()[1] - range()[0] + 1;
  const domain = (): [number, number] => [from(), from() + slices() * tl().sliceMs];
  const bins = () => Array.from({ length: slices() }, (_, i) => `${i}`);
  /** a cell of what is chosen (all, with nothing chosen) */
  const has = computed(() => cellsOf(props.why, props.picked));
  const chosen = (c: RunTimeline["cells"][number]) => has()(c);
  /** the places in the code chosen (none: all of them), and the slices */
  const places = computed(() => {
    const p = placeOf(props.picked, props.why);
    return p === null ? null : placesOf(p, props.why);
  });
  const only = computed(() => slicesOf(props.picked, props.why));
  /** a row that is a strip of its own (a problem's, the whole run's, a process's): each slice's tone */
  const strips = computed(() => {
    const w = props.why.whole;
    const processes = new Map((w?.processes ?? []).map((p) => [p.pid, p.strip]));
    const problems = new Map((tl().problems ?? []).map((p) => [p.diagnosis, new Set(p.slices)]));
    return (r: Row, slice: number): { tone: string; said: string } | null => {
      if (r.problem !== undefined) return problems.get(r.problem)?.has(slice) ? { tone: "problem", said: t("layers.problemHere") } : { tone: "track", said: t("layers.none") };
      const strip = r.whole ? w?.strip : r.process !== undefined ? processes.get(r.process) : undefined;
      if (!strip || !w) return null;
      const s = w.states[strip[slice]];
      return { tone: only() && !only()!.has(slice) ? "track" : familyOf(s), said: stateName(s) };
    };
  });
  // every row's track, lit where something of it was in flight
  const cells = computed(() => {
    const [a, b] = range();
    const at = new Map<string, { n: number; ms: number; failed: number }>();
    for (const c of tl().cells) {
      if (c[0] < a || c[0] > b || !chosen(c)) continue;
      for (const key of [c[1] >= 0 ? `l${c[1]}:${c[0]}` : "", c[2] >= 0 ? `o${c[2]}:${c[0]}` : ""]) {
        if (!key) continue;
        const x = at.get(key) ?? { n: 0, ms: 0, failed: 0 };
        x.n += c[3];
        x.ms += c[4];
        x.failed += c[5];
        at.set(key, x);
      }
    }
    return names().flatMap((r, y) => {
      const key = r.line !== undefined ? `l${r.line}` : `o${r.operation}`;
      return Array.from({ length: b - a + 1 }, (_, i) => {
        const strip = strips()(r, a + i);
        if (strip) return { x: `${i}`, y: `${y}`, row: y, slice: a + i, tone: strip.tone, n: 0, ms: 0, said: strip.said };
        const x = at.get(`${key}:${a + i}`);
        // where the program was at the line with nothing in flight: its own time
        const here = r.line !== undefined && tl().at?.[a + i] === r.line && operationOf(props.picked) === null && (!places() || places()!.has(r.name)) && (!only() || only()!.has(a + i));
        return { x: `${i}`, y: `${y}`, row: y, slice: a + i, tone: x?.failed ? "failed" : x ? "busy" : here ? "own" : "track", n: x?.n ?? 0, ms: x?.ms ?? 0, said: "" };
      });
    });
  });
  const flight = computed(() => {
    const [a, b] = range();
    const ms = new Array<number>(b - a + 1).fill(0);
    for (const c of tl().cells) if (c[0] >= a && c[0] <= b && chosen(c)) ms[c[0] - a] += c[4];
    return ms.map((v, i) => ({ x: `${i}`, slice: a + i, tMs: tl().fromMs + (a + i) * tl().sliceMs, n: v / tl().sliceMs, cpu: tl().cpu?.[a + i] ?? 0 }));
  });
  const hovered = signal<number | null>(null);
  const under = signal<number | null>(null);
  const when = (slice: number) => t("layers.at", { t: duration(Math.abs(tl().fromMs + slice * tl().sliceMs)), sign: tl().fromMs + slice * tl().sliceMs < 0 ? "−" : "+" });
  const tip = () => {
    const c = hovered() === null ? null : cells()[hovered()!];
    if (!c) return null;
    if (c.said) return { title: names()[c.row].name, lines: [when(c.slice), c.said] };
    const lines = c.ms > 0 || c.n > 0 ? [t("runs.requestsN", { n: c.n }), t("layers.atOnce", { n: decimal(c.ms / tl().sliceMs, 1) })] : [c.tone === "own" ? t("layers.own") : t("layers.none")];
    return { title: names()[c.row].name, lines: [when(c.slice), ...lines] };
  };
  const tipUnder = () => {
    const f = under() === null ? null : flight()[under()!];
    return f ? { title: when(f.slice), lines: [t("layers.atOnce", { n: decimal(f.n, 1) }), ...(tl().cpu?.length ? [t("layers.busy", { n: decimal(f.cpu, 2) })] : []), ...(tl().memory?.length ? [t("layers.memory", { v: bytes(tl().memory![f.slice]) })] : [])] } : null;
  };
  const most = () => Math.max(1, Math.ceil(Math.max(...flight().map((f) => f.n))));
  const mostCpu = () => Math.max(1, Math.ceil(Math.max(0, ...(tl().cpu ?? []))));
  const label = () => layersSaid(props.why, props.picked) || t("layers.title");
  const press = () => {
    const i = pressedRow(hovered(), cells(), (c) => c.ms);
    const r = i === null ? null : names()[cells()[i].row];
    if (!r) return;
    const slice = cells()[i!].slice;
    const w = props.why.whole;
    const next: Picked = r.line !== undefined ? { line: r.line } : r.problem !== undefined ? { problem: r.problem } : r.process !== undefined ? { process: r.process } : r.whole ? { state: w!.states[w!.strip[slice]] } : { operation: r.operation! };
    props.onPick(JSON.stringify(props.picked) === JSON.stringify(next) ? null : next);
  };
  return (
    <If
      when={!textual()}
      else={
        <SimpleTable
          columns={[t("layers.row"), t("column.requests"), t("layers.inFlightTime")]}
          end={[1, 2]}
          rows={names().filter((r) => r.line !== undefined || r.operation !== undefined).map((r) => {
            const mine = tl().cells.filter((c) => (r.line !== undefined ? c[1] === r.line : c[2] === r.operation));
            return [r.name, count(mine.reduce((n, c) => n + c[3], 0)), duration(mine.reduce((n, c) => n + c[4], 0))];
          })}
        />
      }
    >
      <View class="gap-1">
        <BaseButton testID="layers-press" accessibilityLabel={label()} onPress={press} class="rounded-(--radius)">
          <Plot
            testID="layers"
            data={cells()}
            xScale={{ type: "band", domain: bins(), paddingInner: CELLS.run }}
            yScale={{ type: "band", domain: names().map((_, i) => `${i}`), paddingInner: CELLS.lane }}
            colorScale={layerTones()}
            accessibilityLabel={label()}
            accessibilityValue={tipValue(tip())}
            motion={MOTION}
            tooltipPlacement="pointer"
            tooltipOffset={10}
            tooltipContent={<ChartTip tip={tip()} />}
            onHoverChange={({ index }) => {
              hovered.set(index);
              props.focus?.set(index === null ? null : tl().fromMs + cells()[index].slice * tl().sliceMs);
            }}
            class={GUTTER}
            style={{ height: rowsHeight(names().length) }}
          >
            <Cell x="x" y="y" color="tone" inactiveOpacity={INACTIVE} hoverCellClass={HOVER} />
            <PlotAxis placement="left" format={(i) => axisName(names()[i]?.name ?? "")} labelClass={AXIS_LABEL} />
          </Plot>
        </BaseButton>
        <View class="relative mt-3">
          <Text class={`absolute left-0 top-0 ${AXIS_LABEL}`}>{t("layers.requests")}</Text>
          <Plot
            testID="layers-in-flight"
            data={flight()}
            xScale={{ type: "band", domain: bins(), ...BARS.slices }}
            yScale={{ type: "linear", domain: [0, most() * HEADROOM.strip] }}
            y2Scale={{ type: "linear", domain: [0, mostCpu() * HEADROOM.strip] }}
            accessibilityLabel={label()}
            accessibilityValue={tipValue(tipUnder())}
            motion={MOTION}
            crossLineClass={CROSS_BAND}
            tooltipPlacement="pointer"
            tooltipOffset={10}
            tooltipContent={<ChartTip tip={tipUnder()} />}
            onHoverChange={({ index }) => {
              under.set(index);
              props.focus?.set(index === null ? null : flight()[index].tMs);
            }}
            class={`${GUTTER} ${TICK_ROOM} ${STRIP}`}
          >
            <Bar value="n" class="fill-chart-1" cornerRadii={TIP.up} inactiveOpacity={INACTIVE} />
            <If when={tl().cpu?.length}>
              <Line y="cpu" scale="y2" curve="stepAfter" class={`stroke-foreground ${STROKE.line}`} hoverDotClass="hidden" />
              <PlotAxis placement="right" scale="y2" labelPlacement="inside" tickValues={[mostCpu()]} format={(v) => t("layers.processors", { n: Math.round(v) })} labelClass={LABEL.peakEnd} />
            </If>
            <ValueAxis peak={most()} say={(v) => t("layers.atOnce", { n: count(Math.round(v)) })} />
            <TimeAxis domain={domain()} slices={slices()} />
          </Plot>
        </View>
        <Legend gutter items={layersLegend(props.why)}>
          <If when={props.picked}>
            <Button small variant="outline" icon="x" label={t("layers.all")} onPress={() => props.onPick(null)} testID="layers-all" />
          </If>
        </Legend>
      </View>
    </If>
  );
}

// --- what one operation of a kind takes ---

/** What one of a kind takes: its median, how it grew, or its most beside it. */
const eachOf = (k: OperationKind) => (k.growth ? t("kindsTable.grows", { a: count(k.growth.first), b: count(k.growth.last) }) : k.mostRequests > k.medianRequests ? t("kindsTable.most", { n: count(k.medianRequests), most: count(k.mostRequests) }) : count(k.medianRequests));

/** The kind that sent most, in a sentence. */
export function operationsSaid(w: Why): string {
  const k = w.operations[0];
  return k ? t("kindsTable.said", { what: kindName(k), n: count(k.requests), each: eachOf(k) }) : "";
}

/** The kinds of operation as a table: how many, what one takes, how much of it is the table's log, how much was read
 * before. */
export function OperationKinds(props: { why: Why }) {
  const columns = () => [t("kindsTable.operations"), t("column.requests"), t("kindsTable.each"), t("kindsTable.metadata"), t("kindsTable.again"), t("kindsTable.median")];
  const rows = () =>
    props.why.operations.map((k) => [
      kindName(k),
      count(k.requests),
      eachOf(k),
      k.metadata ? percent(k.metadata.requests / Math.max(1, k.requests)) : "—",
      k.againRequests ? percent(k.againRequests / Math.max(1, k.requests)) : "—",
      duration(k.medianMs),
    ]);
  const width = signal(0);
  // the last ones go where there is no room for them
  const shown = () => (width() > 0 && width() < BREAK.inspector ? 4 : 6);
  // (rows of its own: a data table takes the wheel, and the board stops under the pointer, docs/dev/nsh-issues.md)
  const line = (cells: () => string[], title: boolean) => (
    <View class={`flex-row items-center gap-3 py-1 ${title ? "" : "border-t border-border"}`}>
      <Each of={cells().slice(0, shown())}>
        {(x, i) => <Text class={`${i() ? `tabular-nums text-right ${WIDTH.figure}` : "min-w-0 flex-1"} line-clamp-1 ${title ? TEXT.note : TEXT.small}`}>{x()}</Text>}
      </Each>
    </View>
  );
  return (
    <If when={!textual()} else={<SimpleTable columns={columns()} end={[1, 2, 3, 4, 5]} rows={rows()} />}>
      <View onLayout={({ bounds }) => width.set(Math.round(bounds.size.width))}>
        {line(columns, true)}
        <Each of={rows()}>{(r) => line(r, false)}</Each>
      </View>
    </If>
  );
}

/** The kinds that say something past their count: of more than one request each, or read again. */
export const tellingKinds = (w: Why | null | undefined) => (w?.operations ?? []).filter((k) => k.requests > k.count || k.againRequests > 0);
/** The kinds each of which takes more than the one before, the most requests first. */
export const growing = (w: Why | null | undefined) => (w?.operations ?? []).filter((k) => k.growth && (k.series?.length ?? 0) > 2);

export function growthSaid(k: OperationKind): string {
  return k.growth ? t("layers.grows", { of: kindName(k), said: say(k.growth.phrases, k.growth.text) }) : kindName(k);
}

/** Each operation of a kind, one after another: its requests as a dot, the line they are near, and (dashed, modelled)
 * where it goes should it go on so. */
export function Growing(props: { kind: OperationKind }) {
  const points = () => props.kind.series ?? [];
  const g = () => props.kind.growth!;
  const top = () => Math.max(g().then, ...points().map((p) => p.requests)) * HEADROOM.plot;
  const last = () => points()[points().length - 1];
  const ahead = () => [last(), { n: g().at, requests: g().then, bytes: 0, ms: 0 }];
  const hovered = signal<number | null>(null);
  const tip = () => {
    const p = hovered() === null ? null : points()[hovered()!];
    return p ? { title: t("growth.nth", { n: count(p.n) }), lines: [t("runs.requestsN", { n: p.requests }), `${bytes(p.bytes)} · ${duration(p.ms)}`] } : null;
  };
  return (
    <Plot
      testID="growing"
      data={points()}
      x="n"
      xScale={{ type: "linear", domain: [1, Math.max(g().at, last().n)] }}
      yScale={{ type: "linear", domain: [0, top()] }}
      accessibilityLabel={growthSaid(props.kind)}
      accessibilityValue={tipValue(tip())}
      motion={MOTION}
      crossLineClass={CROSS_LINE}
      tooltipPlacement="pointer"
      tooltipOffset={10}
      tooltipContent={<ChartTip tip={tip()} />}
      onHoverChange={({ index }) => hovered.set(index)}
      class={`${TICK_ROOM} ${PLOT} w-full`}
    >
      <Grid y={[g().then]} class={GRID} />
      <Line data={ahead()} x="n" y="requests" curve="linear" class={`stroke-muted-foreground ${STROKE.line}`} style={{ strokeDasharray: DASH.reference }} hoverDotClass="hidden" />
      <Dot value="requests" r={2.5} class="fill-chart-1" inactiveOpacity={INACTIVE} hoverDotClass="size-2 rounded-full border border-card bg-foreground" />
      <ValueAxis peak={g().then} say={(v) => t("runs.requestsN", { n: Math.round(v) })} />
      <PlotAxis tickValues={[1, last().n, g().at]} format={(v) => t("growth.nth", { n: count(Math.round(v)) })} labelClass={LABEL.bucket} />
    </Plot>
  );
}
export const growthLegend = (): LegendItem[] => [
  { label: t("growth.each"), swatch: "bg-chart-1" },
  { label: t("growth.goesOn"), swatch: "border-muted-foreground", line: "dashed" },
];
