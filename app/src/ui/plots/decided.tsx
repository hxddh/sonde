// What decided how long a run took, what sending requests again cost it, and what it used of the machine and the
// network meanwhile.

import { computed, signal, Text, View } from "nsh";
import { Button as BaseButton } from "nsh/base";
import { Bar, Cell, Dot, Line, Plot, PlotAxis, Rule } from "nsh/base/plot";
import { bytes, cost, count, decimal, duration, moment, percent } from "../../format";
import { t } from "../../i18n";
import { say } from "../../phrases";
import type { Critical, Retried, RunTimeline, Why } from "../../types";
import { FOCUS, SimpleTable, TEXT, textual, WIDTH } from "../kit";
import { type Picked, picksPlace, slicesOf } from "./picked";
import { AXIS_LABEL, axisName, BARS, CELLS, ChartNote, ChartTip, CROSS_BAND, type Focus, FOCUS_RULE, GUTTER, GUTTER_FIGURES, HEADROOM, HOVER, INACTIVE, LABEL, layerTones, Legend, type LegendItem, MOTION, pressedRow, rowsHeight, STRIP, STROKE, TICK_ROOM, TimeAxis, TIP, tipValue, tones, toneOf, ValueAxis } from "./system";

const upper = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);

// --- what decided how long it took ---

/** The rows of the path that are no request's: the program itself, requests past those named, a wait to send again. */
const PROGRAM = -1;
const OTHER = -2;
const AGAIN = -3;

type PathRow = { of: number; name: string; ms: number; share: number; requests: number; place?: string };

const groupTitle = (g: { kind: string; on: string; place?: string }) => [g.place ?? "", `${g.kind} ${g.on}`.trim()].filter(Boolean).join(" · ");

function pathRows(c: Critical): PathRow[] {
  const all = Math.max(1e-9, c.strip.length * c.sliceMs);
  const named = c.groups.reduce((n, g) => n + g.ms, 0);
  const rest = { ms: Math.max(0, c.requestMs - named), requests: c.requests - c.groups.reduce((n, g) => n + g.requests, 0) };
  return [
    ...c.groups.map((g, of) => ({ of, name: g.place ?? `${g.kind} ${g.on}`.trim(), ms: g.ms, share: g.share, requests: g.requests, place: g.place })),
    ...(rest.requests > 0 ? [{ of: OTHER, name: t("critical.other"), ms: rest.ms, share: rest.ms / all, requests: rest.requests }] : []),
    ...(c.retryMs > 0 ? [{ of: AGAIN, name: t("critical.again"), ms: c.retryMs, share: c.retryMs / all, requests: 0 }] : []),
    ...(c.ownMs > 0 ? [{ of: PROGRAM, name: t("critical.program"), ms: c.ownMs, share: c.ownMs / all, requests: 0 }] : []),
  ].sort((a, b) => b.ms - a.ms);
}

/** Whether it says more than "one request after another": some requests decided it and some did not, or it waited. */
export const hasCritical = (w: Why | null | undefined) => !!w?.critical && w.critical.strip.length > 0 && w.critical.of > 1;
export const criticalSaid = (c: Critical) => upper(say(c.phrases, c.text));
export const criticalLegend = (c: Critical): LegendItem[] => [
  { label: t("critical.request"), swatch: "bg-chart-1" },
  ...(c.ownMs > 0 ? [{ label: t("critical.program"), swatch: "bg-heat-low" }] : []),
  ...(c.retryMs > 0 ? [{ label: t("critical.again"), swatch: "bg-chart-4" }] : []),
];

/** The chain of requests that decided how long the run took, over its time: a row for each line (or kind) that sent
 * them, one for the program between them, one for the waits to send one again; at any moment one row is lit. A row
 * pressed is chosen, as in the charts beside it. */
export function CriticalPath(props: { why: Why; picked: Picked | null; onPick: (p: Picked | null) => void; focus?: Focus }) {
  const c = () => props.why.critical!;
  const rows = computed(() => pathRows(c()));
  const slices = () => c().strip.length;
  const domain = (): [number, number] => [c().fromMs, c().fromMs + slices() * c().sliceMs];
  const only = computed(() => slicesOf(props.picked, props.why));
  const lit = (r: PathRow, slice: number) => {
    if (only()) return only()!.has(slice);
    if (props.picked && "operation" in props.picked) {
      const k = props.why.operations[props.picked.operation];
      const g = c().groups[r.of];
      return !!k && !!g && g.kind === k.kind && g.on === k.on;
    }
    return !props.picked || (r.place !== undefined && picksPlace(props.picked, r.place, props.why));
  };
  const toneAt = (r: PathRow) => (r.of === PROGRAM ? "own" : r.of === AGAIN ? "waiting" : "busy");
  const cells = computed(() => rows().flatMap((r, y) => c().strip.map((at, i) => ({ x: `${i}`, y: `${y}`, row: y, slice: i, here: at === r.of, tone: at === r.of && lit(r, i) ? toneAt(r) : "track" }))));
  const hovered = signal<number | null>(null);
  const figures = (r: PathRow) => `${duration(r.ms)} · ${percent(r.share)}`;
  const tip = () => {
    const x = hovered() === null ? null : cells()[hovered()!];
    if (!x) return null;
    const r = rows()[x.row];
    const g = c().groups[r.of];
    return { title: g ? groupTitle(g) : r.name, lines: [figures(r), ...(r.requests > 0 ? [t("runs.requestsN", { n: r.requests })] : []), ...(g && g.ownMs > 0 ? [t("critical.before", { t: duration(g.ownMs) })] : [])] };
  };
  const label = () => criticalSaid(c());
  const pickRow = (r: PathRow) => {
    const g = c().groups[r.of];
    if (!g) return;
    const operation = props.why.operations.findIndex((k) => k.kind === g.kind && k.on === g.on);
    const next: Picked | null = g.place ? { place: g.place } : operation >= 0 ? { operation } : null;
    if (next) props.onPick(JSON.stringify(props.picked) === JSON.stringify(next) ? null : next);
  };
  return (
    <If when={!textual()} else={<SimpleTable columns={[t("critical.what"), t("column.requests"), t("whole.time"), t("whole.share")]} end={[1, 2, 3]} rows={rows().map((r) => [r.name, r.requests ? count(r.requests) : "—", duration(r.ms), percent(r.share)])} />}>
      <BaseButton
        testID="critical-press"
        accessibilityLabel={label()}
        onPress={() => {
          const i = pressedRow(hovered(), cells(), (x) => (rows()[x.row].of >= 0 ? rows()[x.row].ms : 0));
          if (i !== null) pickRow(rows()[cells()[i].row]);
        }}
        class="rounded-(--radius)"
      >
        <Plot
          testID="critical"
          data={cells()}
          xScale={{ type: "band", domain: c().strip.map((_, i) => `${i}`), paddingInner: CELLS.run }}
          yScale={{ type: "band", domain: rows().map((_, i) => `${i}`), paddingInner: CELLS.lane }}
          colorScale={layerTones()}
          accessibilityLabel={label()}
          accessibilityValue={tipValue(tip())}
          motion={MOTION}
          tooltipPlacement="pointer"
          tooltipOffset={10}
          tooltipContent={<ChartTip tip={tip()} />}
          onHoverChange={({ index }) => {
            hovered.set(index);
            props.focus?.set(index === null ? null : c().fromMs + cells()[index].slice * c().sliceMs);
          }}
          class={`${GUTTER} ${GUTTER_FIGURES} ${TICK_ROOM}`}
          style={{ height: rowsHeight(rows().length) }}
        >
          <Cell x="x" y="y" color="tone" hoverCellClass={HOVER} />
          <PlotAxis placement="left" format={(i) => axisName(rows()[i]?.name ?? "")} labelClass={AXIS_LABEL} />
          {/* each row's time past its track's far end */}
          <PlotAxis placement="right" format={(i) => (rows()[i] ? figures(rows()[i]) : "")} labelClass={LABEL.scaleEnd} />
          <TimeAxis domain={domain()} slices={slices()} />
        </Plot>
      </BaseButton>
    </If>
  );
}

// --- what sending again cost ---

/** The calls drawn: those that took the longest. */
const CALLS = 12;

export const hasRetries = (w: Why | null | undefined) => (w?.retries?.chains.length ?? 0) > 0;
export const retriesSaid = (r: Retried) => upper(say(r.phrases, r.text));
export const retriesLegend = (r: Retried): LegendItem[] => [
  { label: t("retries.failed"), swatch: "bg-status-server" },
  ...(r.chains.some((c) => !c.gaveUp) ? [{ label: t("retries.answered"), swatch: "bg-bar" }] : []),
  { label: t("retries.waited"), swatch: "bg-muted-foreground/45" },
];
const took = (c: Retried["chains"][number]) => {
  const last = c.attempts[c.attempts.length - 1];
  return last ? last.atMs + last.ms - c.attempts[0].atMs : 0;
};

/** Each call that was sent again, from its first attempt to its last, the longest first: a dot an attempt, in the
 * colour of its answer, the waits between them the line; under them, what each operation and line lost to it. An
 * attempt pressed opens its request; a line of the program pressed is chosen. */
export function RetryChains(props: { why: Why; currency: string; picked: Picked | null; onPick: (p: Picked | null) => void; onRequest?: (id: number) => void; domainMs?: [number, number] | null }) {
  const r = () => props.why.retries!;
  const groupLit = (i: number) => {
    const g = r().groups[i];
    if (!props.picked || !g) return true;
    if ("operation" in props.picked) {
      const k = props.why.operations[props.picked.operation];
      return !!k && k.kind === g.kind && k.on === g.on;
    }
    return g.place === undefined || picksPlace(props.picked, g.place, props.why);
  };
  const inSpan = (c: Retried["chains"][number]) => !props.domainMs || (c.attempts[0].atMs < props.domainMs[1] && c.attempts[0].atMs + took(c) > props.domainMs[0]);
  const matching = computed(() => r().chains.filter((c) => c.attempts.length > 0 && inSpan(c) && (c.group < 0 || groupLit(c.group))).sort((a, b) => took(b) - took(a)));
  const calls = computed(() => matching().slice(0, CALLS));
  const at = (i: number) => calls().length - 1 - i;
  const dots = computed(() =>
    calls().flatMap((c, i) => c.attempts.map((a, k) => ({ x: a.atMs + a.ms - c.attempts[0].atMs, y: at(i), call: i, nth: k + 1, id: a.id, ms: a.ms, atMs: a.atMs, status: a.status, tone: k + 1 < c.attempts.length || c.gaveUp ? "fail" : toneOf({ id: a.id, status: a.status ?? null }) }))),
  );
  const most = () => Math.max(1e-9, ...calls().map(took));
  const hovered = signal<number | null>(null);
  const tip = () => {
    const d = hovered() === null ? null : dots()[hovered()!];
    if (!d) return null;
    const c = calls()[d.call];
    const g = r().groups[c.group];
    return { title: c.name, lines: [t("retries.nth", { n: d.nth, of: c.attempts.length, status: d.status ?? "—" }), t("retries.after", { t: duration(d.x), at: moment(d.atMs) }), ...(g?.place ? [g.place] : [])] };
  };
  const label = () => retriesSaid(r());
  const line = (g: Retried["groups"][number], i: number) => (
    <BaseButton
      testID="retry-group"
      accessibilityLabel={`${groupTitle(g)}, ${t("retries.lost", { t: duration(g.lostMs) })}`}
      disabled={!g.place}
      onPress={() => g.place && props.onPick(props.picked && "place" in props.picked && props.picked.place === g.place ? null : { place: g.place })}
      class={`flex-row items-center gap-3 rounded-(--radius-sm) px-2 py-1 ${g.place ? "hover:bg-muted" : ""} ${FOCUS} ${groupLit(i) ? "" : "opacity-40"}`}
    >
      <Text class={`min-w-0 flex-1 line-clamp-1 ${TEXT.small}`}>{groupTitle(g)}</Text>
      <Text class={`tabular-nums ${TEXT.note}`}>{t("retries.group", { n: g.calls, again: count(g.again), why: g.failed })}</Text>
      <Text class={`${WIDTH.figure} tabular-nums text-right ${TEXT.small}`}>{duration(g.lostMs)}</Text>
    </BaseButton>
  );
  return (
    <If
      when={!textual()}
      else={<SimpleTable columns={[t("critical.what"), t("retries.calls"), t("retries.more"), t("retries.gaveUp"), t("retries.lostTime"), t("profile.cost")]} end={[1, 2, 3, 4, 5]} rows={r().groups.map((g) => [groupTitle(g), count(g.calls), count(g.again), count(g.gaveUp), duration(g.lostMs), cost(g.cost, props.currency)])} />}
    >
      <View class="gap-3">
        <If when={calls().length > 0} else={<ChartNote>{t("retries.noneHere")}</ChartNote>}>
          <BaseButton
            testID="retries-press"
            accessibilityLabel={label()}
            disabled={!props.onRequest}
            onPress={() => {
              const i = pressedRow(hovered(), dots());
              const d = i === null ? null : dots()[i];
              if (d) props.onRequest?.(d.id);
            }}
            class="items-stretch"
          >
            <Plot
              testID="retries"
              data={dots()}
              x="x"
              xScale={{ type: "linear", domain: [0, most() * 1.02] }}
              yScale={{ type: "linear", domain: [-0.5, calls().length - 0.5] }}
              colorScale={tones()}
              accessibilityLabel={label()}
              accessibilityValue={tipValue(tip())}
              motion={MOTION}
              tooltipPlacement="pointer"
              tooltipOffset={10}
              tooltipContent={<ChartTip tip={tip()} />}
              onHoverChange={({ index }) => hovered.set(index)}
              class={`${GUTTER} ${TICK_ROOM}`}
              style={{ height: rowsHeight(calls().length) }}
            >
              <Each of={calls()}>{(c, i) => <Line data={[{ x: 0, y: at(i()) }, { x: took(c()), y: at(i()) }]} x="x" y="y" curve="linear" class={`stroke-muted-foreground/45 ${STROKE.link}`} hoverDotClass="hidden" />}</Each>
              <Dot value="y" r={4} hitRadius={8} color="tone" inactiveOpacity={INACTIVE} hoverDotClass="size-2.5 rounded-full border border-card bg-foreground" />
              <PlotAxis placement="left" tickValues={calls().map((_, i) => at(i))} format={(v) => axisName(calls()[calls().length - 1 - Math.round(v)]?.name ?? "")} labelClass={AXIS_LABEL} />
              <TimeAxis domain={[0, most() * 1.02]} lengths />
            </Plot>
          </BaseButton>
          <If when={r().calls > calls().length}>
            <ChartNote testID="retries-more">{t("retries.drawn", { n: calls().length, of: count(r().calls) })}</ChartNote>
          </If>
        </If>
        <View testID="retry-groups">
          <Each of={r().groups}>{(g, i) => line(g(), i())}</Each>
        </View>
      </View>
    </If>
  );
}

// --- what it used, and what it moved ---

type Used = { id: "flight" | "down" | "up" | "cpu" | "memory"; name: string; tone: string; values: number[]; say: (v: number) => string };

function usedOf(tl: RunTimeline): Used[] {
  const flight = new Array<number>(tl.slices).fill(0);
  for (const c of tl.cells) flight[c[0]] = (flight[c[0]] ?? 0) + c[4] / tl.sliceMs;
  const rate = (v: number[] | undefined) => (v ?? []).map((b) => (b * 1000) / Math.max(1e-9, tl.sliceMs));
  const speed = (v: number) => t("used.rate", { v: bytes(Math.round(v)) });
  const all: Used[] = [
    { id: "flight", name: t("layers.requests"), tone: "busy", values: flight, say: (v) => t("layers.atOnce", { n: decimal(v, v < 10 && v % 1 ? 1 : 0) }) },
    { id: "down", name: t("used.down"), tone: "waiting", values: rate(tl.down), say: speed },
    { id: "up", name: t("used.up"), tone: "busy", values: rate(tl.up), say: speed },
    { id: "cpu", name: t("layers.cpu"), tone: "computing", values: tl.cpu ?? [], say: (v) => t("layers.busy", { n: decimal(v, 2) }) },
    { id: "memory", name: t("used.memory"), tone: "around", values: tl.memory ?? [], say: (v) => bytes(Math.round(v)) },
  ];
  return all.filter((u) => u.values.some((v) => v > 0));
}

/** Whether there is more to lay under the requests than the requests: the processors, the memory. */
export const hasUsed = (w: Why | null | undefined) => !!w?.timeline && ((w.timeline.cpu?.length ?? 0) > 0 || (w.timeline.memory?.length ?? 0) > 0);

/** The most of each: what the run reached for. */
export function usedSaid(w: Why): string {
  const said = usedOf(w.timeline!).map((u) => {
    const v = Math.max(...u.values);
    if (u.id === "flight") return t("layers.atOnce", { n: count(Math.ceil(v)) });
    if (u.id === "cpu") return u.say(v);
    return t(u.id === "down" ? "used.received" : u.id === "up" ? "used.sent" : "layers.memory", { v: u.say(v) });
  });
  return t("used.most", { what: said.join(" · ") });
}

/** What the run used and moved, one strip over another on one time: requests at once, bytes received and sent a
 * second, processors busy, memory held. The moment under the pointer is marked in every strip, and its tooltip says
 * all of them; what is chosen in the other charts stays lit. */
export function Resources(props: { why: Why; picked: Picked | null; domainMs?: [number, number] | null; focus?: Focus }) {
  const tl = () => props.why.timeline!;
  const used = computed(() => usedOf(tl()));
  const range = (): [number, number] => {
    const d = props.domainMs;
    if (!d) return [0, tl().slices - 1];
    const at = (ms: number) => Math.max(0, Math.min(tl().slices - 1, Math.floor((ms - tl().fromMs) / tl().sliceMs)));
    return [at(d[0]), Math.max(at(d[0]), at(d[1] - 1e-9))];
  };
  const slices = () => range()[1] - range()[0] + 1;
  const from = () => tl().fromMs + range()[0] * tl().sliceMs;
  const only = computed(() => slicesOf(props.picked, props.why));
  const strip = (u: Used) => Array.from({ length: slices() }, (_, i) => ({ v: u.values[range()[0] + i] ?? 0, tone: only() && !only()!.has(range()[0] + i) ? "track" : u.tone }));
  const under = signal<{ strip: string; at: number } | null>(null);
  /** the slice the pointer rests on, here or in another chart of the pane */
  const focused = () => {
    if (under()) return under()!.at;
    const ms = props.focus?.() ?? null;
    if (ms === null) return null;
    const i = Math.floor((ms - from()) / tl().sliceMs);
    return i >= 0 && i < slices() ? i : null;
  };
  const tip = () => {
    const u = under();
    if (!u) return null;
    const ms = from() + u.at * tl().sliceMs;
    return { title: t("layers.at", { t: duration(Math.abs(ms)), sign: ms < 0 ? "−" : "+" }), lines: used().map((x) => `${x.name}: ${x.say(x.values[range()[0] + u.at] ?? 0)}`) };
  };
  const label = () => usedSaid(props.why);
  return (
    <If when={!textual()} else={<SimpleTable columns={[t("used.what"), t("used.mean"), t("used.peak")]} end={[1, 2]} rows={used().map((u) => [u.name, u.say(u.values.reduce((n, v) => n + v, 0) / Math.max(1, u.values.length)), u.say(Math.max(...u.values))])} />}>
      <View class="gap-2" testID="resources">
        <Each of={used()} key={(u) => u.id}>
          {(u, i) => {
            // (requests at once are counted whole, as the layers count them)
            const peak = () => (u().id === "flight" ? Math.max(1, Math.ceil(most())) : Math.max(1e-9, most()));
            const most = () => Math.max(...strip(u()).map((x) => x.v));
            const last = () => i() === used().length - 1;
            return (
              <View class="relative">
                <Text class={`absolute left-0 top-0 ${AXIS_LABEL}`}>{u().name}</Text>
                <Plot
                  testID={`resource-${u().id}`}
                  data={strip(u())}
                  xScale={{ type: "band", ...BARS.slices }}
                  yScale={{ type: "linear", domain: [0, peak() * HEADROOM.strip] }}
                  colorScale={layerTones()}
                  accessibilityLabel={`${u().name}. ${label()}`}
                  accessibilityValue={tipValue(under()?.strip === u().id ? tip() : null)}
                  motion={MOTION}
                  crossLineClass={CROSS_BAND}
                  tooltipPlacement="pointer"
                  tooltipOffset={10}
                  tooltipContent={<ChartTip tip={under()?.strip === u().id ? tip() : null} />}
                  onHoverChange={({ index }) => {
                    under.set(index === null ? null : { strip: u().id, at: index });
                    props.focus?.set(index === null ? null : from() + (index + 0.5) * tl().sliceMs);
                  }}
                  class={`${GUTTER} ${STRIP} ${last() ? TICK_ROOM : ""}`}
                >
                  <Bar value="v" color="tone" cornerRadii={TIP.up} />
                  <Rule value={(_, k) => (under()?.strip !== u().id && k === focused() ? peak() * HEADROOM.strip : (undefined as unknown as number))} base={0} class={FOCUS_RULE} />
                  <ValueAxis peak={peak()} say={u().say} />
                  <If when={last()}>
                    <TimeAxis domain={[from(), from() + slices() * tl().sliceMs]} slices={slices()} />
                  </If>
                </Plot>
              </View>
            );
          }}
        </Each>
      </View>
    </If>
  );
}
