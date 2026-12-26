// The whole of a run: what its time went to from start to exit, what called what down to the lines that sent its
// requests, two runs step by step, and the run as it would be with its changes made.

import { computed, signal, Text, View } from "nsh";
import { Button as BaseButton } from "nsh/base";
import { Bar, Cell, Line, Plot, PlotAxis, PlotLabel, Rule } from "nsh/base/plot";
import { bytes, cost, count, duration, percent } from "../../format";
import { t } from "../../i18n";
import { say } from "../../phrases";
import type { CallPaths as Paths, RunState, RunStep, WholeTime, Why } from "../../types";
import { Button, FOCUS, ICON, Segmented, SimpleTable, TEXT, textual, WIDTH } from "../kit";
import { Icon } from "../icon";
import { type Picked, picksPlace, picksState } from "./picked";
import { AXIS_LABEL, axisName, BARS, CELLS, ChartTip, CROSS_BAND, FAMILY_SWATCH, familyOf, type Focus, GUTTER, HOVER, INACTIVE, LABEL, layerTones, Legend, type LegendItem, MOTION, PITCH, pressedRow, ROW_FIGURE, rowsHeight, SHAPE, SHAPE_STRIP, STROKE, TICK_ROOM, TimeAxis, TIP, tipValue } from "./system";

export const stateName = (s: RunState) => t(`state.${s}`);
const upper = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);

// --- what the whole run went to ---

/** The run in a sentence: what most of it went to, and the longest stretch with nothing done. */
export function wholeSaid(w: WholeTime): string {
  const quiet = w.quiet ? say(w.quiet.phrases, w.quiet.text) : "";
  return [upper(say(w.phrases, w.text)), quiet].filter(Boolean).join(" · ");
}

/** The run from its start to its exit as one bar, each slice in the colour of what most of it went to; under it each
 * state with its time and share, the largest first. A state pressed (in the bar or its name) is chosen: the charts
 * under it show it alone, and its lines are listed. */
export function WholeRun(props: { why: Why; picked: Picked | null; onPick: (p: Picked | null) => void; focus?: Focus }) {
  const w = () => props.why.whole!;
  const slices = () => w().strip.length;
  const sliceMs = () => w().ms / Math.max(1, slices());
  const lit = (s: RunState) => picksState(props.picked, s);
  const cells = computed(() => w().strip.map((s, i) => ({ x: `${i}`, y: "0", state: w().states[s], slice: i, tone: lit(w().states[s]) ? familyOf(w().states[s]) : "track" })));
  const parts = computed(() => [...w().parts].sort((a, b) => b.ms - a.ms));
  const hovered = signal<number | null>(null);
  const tip = () => {
    const c = hovered() === null ? null : cells()[hovered()!];
    if (!c) return null;
    const p = w().parts.find((x) => x.state === c.state);
    return { title: upper(stateName(c.state)), lines: [t("whole.after", { t: duration(c.slice * sliceMs()) }), ...(p ? [t("whole.inAll", { t: duration(p.ms), pct: percent(p.share) })] : [])] };
  };
  const pick = (s: RunState) => props.onPick(props.picked && "state" in props.picked && props.picked.state === s ? null : { state: s });
  const chosen = () => (props.picked && "state" in props.picked ? w().parts.find((p) => p.state === (props.picked as { state: RunState }).state) : undefined);
  const label = () => wholeSaid(w());
  return (
    <If when={!textual()} else={<SimpleTable columns={[t("whole.state"), t("whole.time"), t("whole.share"), t("whole.where")]} end={[1, 2]} rows={parts().map((p) => [upper(stateName(p.state)), duration(p.ms), percent(p.share), (p.lines ?? []).map((l) => `${l.place} ${duration(l.ms)}`).join(", ")])} />}>
      <View class="gap-3">
        <BaseButton
          testID="whole-press"
          accessibilityLabel={label()}
          onPress={() => {
            const i = pressedRow(hovered(), cells(), (c) => (c.state === parts()[0]?.state ? 1 : 0));
            if (i !== null) pick(cells()[i].state);
          }}
          class="rounded-(--radius)"
        >
          <Plot
            testID="whole"
            data={cells()}
            xScale={{ type: "band", domain: cells().map((c) => c.x), paddingInner: CELLS.run }}
            yScale={{ type: "band", domain: ["0"], paddingInner: CELLS.run }}
            colorScale={layerTones()}
            accessibilityLabel={label()}
            accessibilityValue={tipValue(tip())}
            motion={MOTION}
            tooltipPlacement="pointer"
            tooltipOffset={10}
            tooltipContent={<ChartTip tip={tip()} />}
            onHoverChange={({ index }) => {
              hovered.set(index);
              props.focus?.set(index === null ? null : w().fromMs + cells()[index].slice * sliceMs());
            }}
            class={`${SHAPE_STRIP} ${TICK_ROOM} w-full`}
          >
            <Cell x="x" y="y" color="tone" hoverCellClass={HOVER} />
            <TimeAxis domain={[0, w().ms]} slices={slices()} lengths />
          </Plot>
        </BaseButton>
        <View class="flex-row flex-wrap gap-2" testID="whole-states">
          <Each of={parts().filter((p) => p.share >= 0.001)} key={(p) => p.state}>
            {(p) => (
              <BaseButton
                testID={`whole-${p().state}`}
                accessibilityLabel={`${upper(stateName(p().state))}, ${duration(p().ms)}, ${percent(p().share)}`}
                accessibilityState={{ selected: !!props.picked && lit(p().state) }}
                onPress={() => pick(p().state)}
                class={`flex-row items-center gap-2 rounded-(--radius) border px-2 py-1 hover:bg-muted ${FOCUS} ${props.picked && lit(p().state) ? "border-foreground" : "border-border"}`}
              >
                <View class={`size-2 rounded-(--radius-sm) ${FAMILY_SWATCH[familyOf(p().state)]}`} />
                <Text class={TEXT.small}>{upper(stateName(p().state))}</Text>
                <Text class={`tabular-nums ${TEXT.note}`}>{`${duration(p().ms)} · ${percent(p().share)}`}</Text>
              </BaseButton>
            )}
          </Each>
        </View>
        <If when={chosen()?.lines?.length ? chosen() : null}>
          {(p) => (
            <View testID="whole-lines" class="gap-1">
              <Each of={p().lines!} key={(l) => l.place}>
                {(l) => (
                  <BaseButton testID="whole-line" accessibilityLabel={`${l().place}, ${duration(l().ms)}`} onPress={() => props.onPick({ place: l().place })} class={`flex-row items-center gap-3 rounded-(--radius-sm) px-2 py-1 hover:bg-muted ${FOCUS}`}>
                    <Text class={`min-w-0 flex-1 line-clamp-1 ${TEXT.small}`}>{l().place}</Text>
                    <Text class={`tabular-nums ${TEXT.note}`}>{duration(l().ms)}</Text>
                  </BaseButton>
                )}
              </Each>
            </View>
          )}
        </If>
      </View>
    </If>
  );
}

// --- what called what ---

export type PathMeasure = "time" | "requests" | "bytes" | "cost";
type PathNode = Paths["nodes"][number];
const weightOf = (n: PathNode, m: PathMeasure) => (m === "time" ? n.storeMs + n.ownMs : m === "requests" ? n.requests : m === "bytes" ? n.bytes : n.cost);
const figureOf = (n: PathNode, m: PathMeasure, currency: string) => (m === "time" ? duration(n.storeMs + n.ownMs) : m === "requests" ? t("runs.requestsN", { n: n.requests }) : m === "bytes" ? bytes(n.bytes) : cost(n.cost, currency));
/** A frame narrower than this part of the whole is not drawn (its caller's width says it). */
const THIN = 0.012;
/** The rows of frames drawn before the rest are left to the table. */
const DEEP = 12;

/** Whether there is a way to draw: a frame that led to another, or more than one line that sent requests. */
export const hasPaths = (w: Why | null | undefined) => (w?.paths?.nodes.length ?? 0) > 1;
// (as it is said: its first word is a file's name)
export const pathsSaid = (p: Paths) => say(p.phrases, p.text);

/** What called what, from the program's entry down to the lines that sent the requests: a frame as wide as what it
 * and all it called took (its time, its requests, its bytes or their cost), its callees under it. A frame pressed is
 * chosen. */
export function CallPaths(props: { why: Why; currency: string; picked: Picked | null; onPick: (p: Picked | null) => void }) {
  const measure = signal<PathMeasure>("time");
  const nodes = () => props.why.paths!.nodes;
  const under = computed(() => {
    const by = new Map<number, number[]>();
    nodes().forEach((n, i) => by.set(n.parent, [...(by.get(n.parent) ?? []), i]));
    return by;
  });
  const total = () => Math.max(1e-12, (under().get(-1) ?? []).reduce((n, i) => n + weightOf(nodes()[i], measure()), 0));
  // each row's frames, left to right, each inside its caller's width
  const rows = computed(() => {
    const out: { i: number; x: number; w: number }[][] = [];
    const lay = (of: number[], x: number, depth: number) => {
      if (depth >= DEEP) return;
      for (const i of [...of].sort((a, b) => weightOf(nodes()[b], measure()) - weightOf(nodes()[a], measure()))) {
        const w = weightOf(nodes()[i], measure()) / total();
        if (w < THIN) continue;
        (out[depth] ??= []).push({ i, x, w });
        lay(under().get(i) ?? [], x, depth + 1);
        x += w;
      }
    };
    lay(under().get(-1) ?? [], 0, 0);
    return out;
  });
  const depthOf = (i: number): number => (nodes()[i].parent < 0 ? 0 : 1 + depthOf(nodes()[i].parent));
  const priced = () => nodes().some((n) => n.cost > 0);
  const all: PathMeasure[] = ["time", "requests", "bytes", "cost"];
  const said = (n: PathNode) => [t("runs.requestsN", { n: n.requests }), t("paths.store", { t: duration(n.storeMs) }), t("paths.own", { t: duration(n.ownMs) }), bytes(n.bytes), ...(n.cost > 0 ? [cost(n.cost, props.currency)] : [])];
  return (
    <If
      when={!textual()}
      else={<SimpleTable columns={[t("paths.frame"), t("column.requests"), t("paths.storeTime"), t("paths.ownTime"), t("paths.bytes")]} end={[1, 2, 3, 4]} rows={nodes().map((n, i) => [`${"  ".repeat(depthOf(i))}${n.place}`, count(n.requests), duration(n.storeMs), duration(n.ownMs), bytes(n.bytes)])} />}
    >
      <View class="gap-3">
        <View class="flex-row">
          <Segmented testID="paths-measure" value={measure()} items={all.filter((m) => m !== "cost" || priced()).map((m) => ({ value: m, title: t(`paths.by.${m}`) }))} onChange={(m) => measure.set(m as PathMeasure)} />
        </View>
        <View testID="paths" class="gap-1">
          <Each of={rows()}>
            {(row) => (
              <View class="relative w-full" style={{ height: PITCH }}>
                <Each of={row()} key={(f) => f.i}>
                  {(f) => {
                    const n = () => nodes()[f().i];
                    const lit = () => picksPlace(props.picked, n().place, props.why);
                    return (
                      <View class="absolute top-0 pr-1" style={{ height: PITCH, left: `${f().x * 100}%`, width: `${f().w * 100}%` }}>
                        <BaseButton
                          testID="path"
                          accessibilityLabel={`${n().place}, ${said(n()).join(", ")}`}
                          tooltip={<ChartTip tip={{ title: n().place, lines: said(n()) }} />}
                          onPress={() => props.onPick(props.picked && "place" in props.picked && props.picked.place === n().place ? null : { place: n().place })}
                          class={`h-full w-full flex-row items-center gap-2 overflow-hidden rounded-(--radius-sm) ${f().w > 0.06 ? "px-2" : ""} ${FOCUS} ${n().requests > 0 ? "bg-chart-1/20 hover:bg-chart-1/30" : "bg-chart-2/20 hover:bg-chart-2/30"} ${props.picked && lit() ? "border border-foreground" : ""} ${props.picked && !lit() ? "opacity-40" : ""}`}
                        >
                          <If when={f().w > 0.06}>
                            <Text class={`min-w-0 flex-1 line-clamp-1 ${TEXT.small}`}>{n().place}</Text>
                          </If>
                          <If when={f().w > 0.22}>
                            <Text class={`tabular-nums ${TEXT.note}`}>{figureOf(n(), measure(), props.currency)}</Text>
                          </If>
                        </BaseButton>
                      </View>
                    );
                  }}
                </Each>
              </View>
            )}
          </Each>
        </View>
        <Legend items={pathsLegend(nodes())} />
      </View>
    </If>
  );
}
const pathsLegend = (nodes: PathNode[]): LegendItem[] => [
  ...(nodes.some((n) => n.requests > 0) ? [{ label: t("paths.sends"), swatch: "bg-chart-1/20" }] : []),
  ...(nodes.some((n) => n.requests === 0) ? [{ label: t("paths.sendsNone"), swatch: "bg-chart-2/20" }] : []),
];

// --- two runs step by step ---

/** The steps drawn of two runs; the rest are one. */
const STEPS = 7;
/** (an operation's name may open on a bucket's, which is as it is) */
export const stepName = (s: RunStep) => (s.on !== undefined ? say(s.phrases, s.text) : upper(say(s.phrases, s.text)));
const movedBy = (ms: number) => `${ms < 0 ? "−" : "+"}${duration(Math.abs(ms))}`;
export const movedSteps = (steps: RunStep[] | undefined) => (steps ?? []).filter((s) => s.moved !== "same");

/** What moved most each way, in a sentence. */
export function stepsSaid(steps: RunStep[]): string {
  const moved = movedSteps(steps);
  const down = moved.find((s) => s.ms < 0);
  const up = moved.find((s) => s.ms > 0);
  const said = [down ? t("steps.saved", { what: stepName(down), t: duration(-down.ms) }) : "", up ? t("steps.cost", { what: stepName(up), t: duration(up.ms) }) : ""].filter(Boolean);
  return said.length ? said.join(" · ") : t("steps.same");
}

/** Two runs one over the other on one scale: what each one's time went to, a piece a step, the same step of both
 * joined; and under them each step that moved, by how much, the most first. */
export function StepByStep(props: { steps: RunStep[] }) {
  const drawn = computed(() => {
    const most = [...props.steps].sort((a, b) => Math.max(b.before?.ms ?? 0, b.after?.ms ?? 0) - Math.max(a.before?.ms ?? 0, a.after?.ms ?? 0));
    const rest = most.slice(STEPS);
    const of = most.slice(0, STEPS).map((s) => ({ name: stepName(s), tone: toneOfStep(s), a: s.before?.ms ?? 0, b: s.after?.ms ?? 0 }));
    if (rest.length) of.push({ name: t("steps.rest", { n: rest.length }), tone: "around", a: rest.reduce((n, s) => n + (s.before?.ms ?? 0), 0), b: rest.reduce((n, s) => n + (s.after?.ms ?? 0), 0) });
    let [x, y] = [0, 0];
    return of.map((s) => {
      const at = { ...s, a0: x, a1: x + s.a, b0: y, b1: y + s.b };
      x += s.a;
      y += s.b;
      return at;
    });
  });
  const top = () => Math.max(1e-9, ...drawn().map((s) => Math.max(s.a1, s.b1)));
  const gap = () => top() * 0.003;
  const moved = () => movedSteps(props.steps);
  const label = () => stepsSaid(props.steps);
  const hovered = signal<number | null>(null);
  const tip = () => {
    const s = hovered() === null ? null : drawn()[hovered()!];
    return s ? { title: s.name, lines: [`${duration(s.a)} → ${duration(s.b)}`, movedBy(s.b - s.a)] } : null;
  };
  // (each piece a thick line on its run's height, the lines between them thin: one plot, its rows the two runs)
  const piece = (from: number, to: number, y: number) => (to - from > gap() * 2 ? [{ x: from + gap(), y }, { x: to - gap(), y }] : []);
  return (
    <If when={!textual()} else={<SimpleTable columns={[t("steps.step"), t("profile.before"), t("profile.after"), t("steps.moved")]} end={[1, 2, 3]} rows={props.steps.map((s) => [stepName(s), s.before ? duration(s.before.ms) : "—", s.after ? duration(s.after.ms) : "—", s.moved === "same" ? t("steps.unmoved") : movedBy(s.ms)])} />}>
      <View class="gap-3">
        <Plot
          testID="steps"
          data={drawn()}
          x={(s: { a0: number; a1: number; b0: number; b1: number }) => (s.b1 > s.b0 ? (s.b0 + s.b1) / 2 : (s.a0 + s.a1) / 2)}
          xScale={{ type: "linear", domain: [0, top()] }}
          yScale={{ type: "linear", domain: [-0.25, 1.25] }}
          colorScale={layerTones()}
          accessibilityLabel={label()}
          accessibilityValue={tipValue(tip())}
          motion={MOTION}
          tooltipPlacement="pointer"
          tooltipOffset={10}
          tooltipContent={<ChartTip tip={tip()} />}
          onHoverChange={({ index }) => hovered.set(index)}
          class={`${SHAPE} ${TICK_ROOM} ${GUTTER}`}
        >
          <Each of={drawn()}>
            {(s) => (
              <>
                <If when={s().a > 0 && s().b > 0}>
                  <Line data={[{ x: (s().a0 + s().a1) / 2, y: 0.86 }, { x: (s().b0 + s().b1) / 2, y: 0.14 }]} x="x" y="y" curve="linear" class={`stroke-muted-foreground/60 ${STROKE.line}`} hoverDotClass="hidden" />
                </If>
                <Line data={piece(s().a0, s().a1, 1)} x="x" y="y" curve="linear" color={() => s().tone} class={STROKE.piece} hoverDotClass="hidden" />
                <Line data={piece(s().b0, s().b1, 0)} x="x" y="y" curve="linear" color={() => s().tone} class={STROKE.piece} hoverDotClass="hidden" />
              </>
            )}
          </Each>
          <PlotAxis placement="left" tickValues={[1, 0]} format={(v) => t(v > 0.5 ? "profile.before" : "profile.after")} labelClass={AXIS_LABEL} />
          <TimeAxis domain={[0, top()]} lengths />
        </Plot>
        <Legend gutter items={stateLegend(drawn().map((s) => s.tone))} />
        <View testID="steps-moved">
          <Each of={moved().slice(0, STEPS)}>
            {(s, i) => (
              <View class={`flex-row items-center gap-3 py-1 ${i() ? "border-t border-border" : ""}`}>
                <View class={`size-2 shrink-0 rounded-(--radius-sm) ${FAMILY_SWATCH[toneOfStep(s())]}`} />
                <Text class={`min-w-0 flex-1 line-clamp-1 ${TEXT.small}`}>{stepName(s())}</Text>
                <Text class={`tabular-nums text-right ${TEXT.note}`}>{`${s().before ? duration(s().before!.ms) : "—"} → ${s().after ? duration(s().after!.ms) : "—"}`}</Text>
                <View class={`${WIDTH.figure} flex-row items-center justify-end gap-1`}>
                  <Icon name={s().ms < 0 ? "arrow-down" : "arrow-up"} size={ICON.small} tint={s().ms < 0 ? "status-ok" : "status-client"} />
                  <Text class={`tabular-nums ${TEXT.small}`}>{movedBy(s().ms)}</Text>
                </View>
              </View>
            )}
          </Each>
        </View>
      </View>
    </If>
  );
}
const STATES: RunState[] = ["starting", "loading", "client", "computing", "store", "threads", "sleeping", "children", "network", "waiting", "ending", "unknown"];
const toneOfStep = (s: RunStep) => (s.on !== undefined ? "store" : familyOf(STATES.find((x) => x === s.kind)));

/** The families of state drawn, named. */
export const stateLegend = (tones: string[]): LegendItem[] => (["around", "computing", "store", "waiting"] as const).filter((f) => tones.includes(f)).map((f) => ({ label: t(`family.${f}`), swatch: FAMILY_SWATCH[f] }));

// --- the run with its changes made ---

/** A bar of the run's way from as it is to as it would be. */
export interface ExpectedRow {
  name: string;
  /** where it stands: from `low` to `high`, in ms */
  from: number;
  to: number;
  kind: "run" | "saves" | "expected" | "measured";
  range?: [number, number];
  figure: string;
  index?: number;
}

/** The run now, less what each change saves, to the run expected (and, run again, as measured). `all`: what they save
 * together, replayed at once, which holds the steps where one change's time is another's too. */
export function expectedRows(ms: number, saves: { name: string; ms: number; low?: number; high?: number; index?: number }[], measured?: number | null, all?: { value: number; low?: number; high?: number } | null): ExpectedRow[] {
  const sum = saves.reduce((n, s) => n + Math.max(0, s.ms), 0);
  const most = all ? Math.max(all.value, all.high ?? 0) : sum;
  const part = sum > most && sum > 0 ? most / sum : 1;
  const real = saves.filter((s) => s.ms > 0).map((s) => ({ ...s, ms: s.ms * part }));
  if (!(ms > 0) || !real.length) return [];
  const out: ExpectedRow[] = [{ name: t(measured != null ? "expected.before" : "expected.now"), from: 0, to: ms, kind: "run", figure: duration(ms) }];
  let [at, low, high] = [ms, 0, 0];
  for (const s of real) {
    const next = Math.max(0, at - s.ms);
    out.push({ name: s.name, from: next, to: at, kind: "saves", figure: movedBy(next - at), index: s.index });
    at = next;
    low += s.low ?? s.ms;
    high += s.high ?? s.ms;
  }
  if (all) [low, high] = [all.low ?? all.value, all.high ?? all.value];
  const range: [number, number] = [Math.max(0, Math.min(at, ms - high)), Math.min(ms, Math.max(at, ms - low))];
  out.push({ name: t("expected.then"), from: 0, to: at, kind: "expected", range, figure: range[1] - range[0] >= 1 ? t("expected.range", { a: duration(range[0]), b: duration(range[1]) }) : duration(at) });
  if (measured != null && measured > 0) out.push({ name: t("expected.measured"), from: 0, to: measured, kind: "measured", figure: duration(measured) });
  return out;
}

export function expectedSaid(rows: ExpectedRow[]): string {
  const now = rows.find((r) => r.kind === "run");
  const then = rows.find((r) => r.kind === "expected");
  const got = rows.find((r) => r.kind === "measured");
  if (!now || !then) return "";
  return [t(got ? "expected.saidBefore" : "expected.said", { a: now.figure, b: then.figure }), got ? t("expected.got", { t: got.figure }) : ""].filter(Boolean).join(" · ");
}

/** The run as it is, what each change would take off it, and the run expected with them all, its modelled range a
 * whisker; once it is run again, what it really took under it. A change pressed opens its finding. */
export function Expected(props: { rows: ExpectedRow[]; onOpen?: (index: number) => void }) {
  // (a run that was, in one grey; what the changes take off it, and the run with them, in one blue)
  const tone = (r: ExpectedRow) => ({ run: "around", saves: "store", expected: "own", measured: "around" })[r.kind];
  const top = computed(() => Math.max(1e-9, ...props.rows.map((r) => r.to)) * 1.45);
  const hovered = signal<number | null>(null);
  const tip = () => {
    const r = hovered() === null ? null : props.rows[hovered()!];
    return r ? { title: r.name, lines: [r.figure, ...(props.onOpen && r.index !== undefined ? [t("saves.press")] : [])] } : null;
  };
  const press = () => {
    const i = pressedRow(hovered(), props.rows, (r) => (r.index === undefined ? -1 : r.to - r.from));
    const r = i === null ? null : props.rows[i];
    if (r?.index !== undefined) props.onOpen?.(r.index);
  };
  const plot = () => (
    <Plot
      testID="expected"
      data={props.rows}
      yScale={{ type: "band", ...BARS.rows }}
      xScale={{ type: "linear", domain: [0, top()] }}
      colorScale={layerTones()}
      accessibilityLabel={expectedSaid(props.rows)}
      accessibilityValue={tipValue(tip())}
      appearGeneration={1}
      motion={MOTION}
      crossLineClass={CROSS_BAND}
      tooltipPlacement="pointer"
      tooltipOffset={10}
      tooltipContent={<ChartTip tip={tip()} />}
      onHoverChange={({ index }) => hovered.set(index)}
      class={GUTTER}
      style={{ height: rowsHeight(props.rows.length) }}
    >
      <Bar base="from" value="to" color={tone} cornerRadii={TIP.span} inactiveOpacity={INACTIVE} />
      <Rule base={(r: ExpectedRow) => r.range?.[0] ?? (undefined as unknown as number)} value={(r: ExpectedRow) => r.range?.[1] ?? (undefined as unknown as number)} class={`stroke-foreground/60 ${STROKE.link}`} />
      <PlotLabel class={LABEL.figure} texts={props.rows.map((r, i) => ({ text: r.figure, x: Math.max(r.to, r.range?.[1] ?? 0), y: i, align: "left" as const, class: ROW_FIGURE }))} />
      <PlotAxis placement="left" format={(i) => axisName(props.rows[i]?.name ?? "")} labelClass={AXIS_LABEL} />
    </Plot>
  );
  return (
    <If when={!textual()} else={<SimpleTable columns={[t("expected.step"), t("expected.time")]} end={[1]} rows={props.rows.map((r) => [r.name, r.figure])} />}>
      <If when={!!props.onOpen} else={plot()}>
        <BaseButton testID="expected-press" accessibilityLabel={expectedSaid(props.rows)} onPress={press} class="rounded-(--radius)">
          {plot()}
        </BaseButton>
      </If>
    </If>
  );
}
