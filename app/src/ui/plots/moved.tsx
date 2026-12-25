// What became of the bytes a run moved and the way they went, and the order its requests needed.

import { computed, signal, View } from "nsh";
import { Button as BaseButton } from "nsh/base";
import { Bar, Plot, PlotAxis, PlotLabel, Sankey } from "nsh/base/plot";
import { bytes, count, duration, percent } from "../../format";
import { t } from "../../i18n";
import { say } from "../../phrases";
import type { DataUsed, Became, OrderNeeded, Why } from "../../types";
import { SimpleTable, textual } from "../kit";
import { type Picked, picksPlace } from "./picked";
import { PrefixNote, prefixNames } from "./where";
import { AXIS_LABEL, axisName, BARS, ChartNote, ChartTip, CROSS_BAND, FLOWS, GUTTER, GUTTER_BOTH, GUTTER_CHARS, INACTIVE, LABEL, layerTones, type LegendItem, MOTION, pressedRow, ROW_FIGURE, rowsHeight, TIP, tipValue } from "./system";

const upper = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);

// --- what became of the bytes ---

/** What a chart tells apart of it: bytes of use, bytes that changed nothing, written over later, failed. */
type Use = "used" | "idle" | "over" | "failed";
const USE: Record<Became, Use> = { first: "used", new: "used", again: "idle", copied: "idle", left: "idle", same: "idle", replaced: "over", failed: "failed" };
const USES = ["used", "idle", "over", "failed"] as const;
const SWATCH: Record<Use, string> = { used: "bg-bar", idle: "bg-chart-4", over: "bg-chart-2", failed: "bg-status-server" };
const FROM: Record<Use, string> = { used: "from-bar/35 to-bar/35", idle: "from-chart-4/45 to-chart-4/45", over: "from-chart-2/45 to-chart-2/45", failed: "from-status-server/45 to-status-server/45" };

export const hasData = (w: Why | null | undefined) => (w?.data?.ways.length ?? 0) > 0;
export const dataSaid = (d: DataUsed) => upper(say(d.phrases, d.text));
const partsOf = (d: DataUsed) => [...d.read.parts, ...d.written.parts];
export const dataLegend = (d: DataUsed): LegendItem[] => USES.filter((u) => partsOf(d).some((x) => USE[x.as] === u && x.bytes > 0)).map((u) => ({ label: t(`data.${u}`), swatch: SWATCH[u] }));

type Side = "read" | "write";
type Node = { name: string; what: string; stage: 0 | 1 | 2; place?: string; folder?: string; own?: boolean };
type Flow = { source: number; target: number; value: number; use: Use };

/** The way of the bytes as a graph of three columns: the folders read (and the program, where a line writes and reads
 * nothing), the lines, the folders written (and the program, where a line reads and writes nothing). */
export function dataGraph(d: DataUsed): { nodes: Node[]; links: Flow[] } {
  const nodes: Node[] = [];
  const index = new Map<string, number>();
  const node = (id: string, n: Node) => {
    if (!index.has(id)) index.set(id, nodes.push(n) - 1);
    return index.get(id)!;
  };
  const links: Flow[] = [];
  const add = (source: number, target: number, value: number, use: Use) => {
    const same = links.find((l) => l.source === source && l.target === target && l.use === use);
    if (same) same.value += value;
    else links.push({ source, target, value, use });
  };
  const line = (place?: string) => node(`line ${place ?? ""}`, { name: place ?? t("data.otherLines"), what: t("data.line"), stage: 1, place });
  const moves = d.ways.filter((w) => w.bytes > 0);
  for (const w of moves) {
    const reads = w.op === "read";
    const folder = node(`${w.op} ${w.folder ?? ""}`, { name: w.folder ?? t("data.otherFolders"), what: t(reads ? "data.from" : "data.to"), stage: reads ? 0 : 2, folder: w.folder });
    if (reads) add(folder, line(w.place), w.bytes, USE[w.as]);
    else add(line(w.place), folder, w.bytes, USE[w.as]);
  }
  // a line that only reads, or only writes: the other end of it is the program
  for (const place of new Set(moves.map((w) => w.place))) {
    const of = (side: Side) => moves.filter((w) => w.place === place && w.op === side).reduce((n, w) => n + w.bytes, 0);
    const [read, written] = [of("read"), of("write")];
    if (!written) add(line(place), node("kept", { name: t("data.program"), what: t("data.kept"), stage: 2, own: true }), read, "used");
    if (!read) add(node("made", { name: t("data.program"), what: t("data.made"), stage: 0, own: true }), line(place), written, "used");
  }
  return { nodes, links };
}

/** The bytes read and the bytes written, each a bar by what became of them; under them their way, from the folder read
 * through the line of the program to the folder written, each ribbon in the tone of what became of it. */
export function DataFlow(props: { why: Why; picked: Picked | null; onPick: (p: Picked | null) => void }) {
  const d = () => props.why.data!;
  const sides = computed(() =>
    (["read", "write"] as const)
      .map((side) => ({ name: t(side === "read" ? "data.read" : "data.written"), of: side === "read" ? d().read : d().written }))
      .filter((s) => s.of.bytes > 0)
      .map((s) => ({ ...s, ...(Object.fromEntries(USES.map((u) => [u, s.of.parts.filter((x) => USE[x.as] === u).reduce((n, x) => n + x.bytes, 0)])) as Record<Use, number>) })),
  );
  const most = () => Math.max(1, ...sides().map((s) => s.of.bytes));
  const hoveredBar = signal<number | null>(null);
  const barTip = () => {
    const s = hoveredBar() === null ? null : sides()[hoveredBar()!];
    return s ? { title: `${s.name} · ${bytes(s.of.bytes)}`, lines: s.of.parts.filter((x) => x.bytes > 0).map((x) => `${t(`data.as.${x.as}`)} ${bytes(x.bytes)} · ${percent(x.bytes / s.of.bytes)}`) } : null;
  };
  const graph = computed(() => dataGraph(d()));
  const through = (i: number) => {
    const sum = (end: "source" | "target") => graph().links.reduce((n, l) => (l[end] === i ? n + l.value : n), 0);
    return Math.max(sum("source"), sum("target"));
  };
  // the lines by number, as the flows' middle column: a name there would stand over the ribbons
  const ranked = computed(() => graph().nodes.map((n, i) => ({ n, i })).filter((x) => x.n.stage === 1).sort((a, b) => through(b.i) - through(a.i)));
  const rank = (i: number) => ranked().findIndex((x) => x.i === i) + 1;
  // folders by what tells them apart; what they share is said once under the chart
  const folders = computed(() => [...new Set(d().ways.flatMap((w) => (w.folder ? [w.folder] : [])))].map((prefix) => ({ prefix })));
  const named = computed(() => prefixNames(folders(), GUTTER_CHARS - 9));
  const lit = (n: Node) => !props.picked || n.stage !== 1 || (n.place !== undefined && picksPlace(props.picked, n.place, props.why));
  const hovered = signal<number | null>(null);
  const tip = () => {
    const i = hovered();
    const n = i === null ? null : graph().nodes[i];
    if (i === null || !n) return null;
    const by = USES.map((u) => ({ u, n: Math.max(...(["source", "target"] as const).map((end) => graph().links.reduce((s, l) => (l[end] === i && l.use === u ? s + l.value : s), 0))) })).filter((x) => x.n > 0);
    return { title: n.name, lines: [`${n.what} · ${bytes(through(i))}`, ...(n.own ? [] : by.filter((x) => x.u !== "used").map((x) => `${t(`data.${x.u}`)} ${bytes(x.n)}`))] };
  };
  const label = () => dataSaid(d());
  return (
    <If
      when={!textual()}
      else={<SimpleTable columns={[t("data.folder"), t("data.line"), t("data.became"), t("data.bytes"), t("column.requests")]} end={[3, 4]} rows={d().ways.map((w) => [w.folder ?? t("data.otherFolders"), w.place ?? t("data.otherLines"), t(`data.as.${w.as}`), bytes(w.bytes), count(w.requests)])} />}
    >
      <View class="gap-3">
        <Plot
          testID="data"
          data={sides()}
          xScale={{ type: "linear", domain: [0, most() * 1.35] }}
          yScale={{ type: "band", ...BARS.rows }}
          accessibilityLabel={label()}
          accessibilityValue={tipValue(barTip())}
          appearGeneration={1}
          motion={MOTION}
          tooltipPlacement="pointer"
          tooltipOffset={10}
          tooltipContent={<ChartTip tip={barTip()} />}
          onHoverChange={({ index }) => hoveredBar.set(index)}
          class={GUTTER}
          style={{ height: rowsHeight(sides().length) }}
        >
          <Bar value="used" stack="b" class="fill-bar" inactiveOpacity={INACTIVE} />
          <Bar value="idle" stack="b" class="fill-chart-4" inactiveOpacity={INACTIVE} />
          <Bar value="over" stack="b" class="fill-chart-2" inactiveOpacity={INACTIVE} />
          <Bar value="failed" stack="b" class="fill-status-server" inactiveOpacity={INACTIVE} />
          <PlotLabel class={LABEL.figure} texts={sides().map((s, i) => ({ text: bytes(s.of.bytes), x: s.of.bytes, y: i, align: "left" as const, class: ROW_FIGURE }))} />
          <PlotAxis placement="left" format={(i) => axisName(sides()[i]?.name ?? "")} labelClass={AXIS_LABEL} />
        </Plot>
        <BaseButton
          testID="data-press"
          accessibilityLabel={label()}
          onPress={() => {
            const n = hovered() === null ? null : graph().nodes[hovered()!];
            if (n?.place) props.onPick(props.picked && "place" in props.picked && props.picked.place === n.place ? null : { place: n.place });
          }}
          class="rounded-(--radius)"
        >
          <Plot
            testID="data-flow"
            data={graph().nodes}
            accessibilityLabel={label()}
            accessibilityValue={tipValue(tip())}
            tooltipPlacement="pointer"
            tooltipOffset={10}
            tooltipContent={<ChartTip tip={tip()} />}
            onHoverChange={({ index }) => hovered.set(index)}
            appearGeneration={1}
            motion={MOTION}
            class={`${GUTTER_BOTH} mt-4 ${FLOWS}`}
          >
            <Sankey
              links={graph().links}
              nodeWidth={7}
              nodePadding={30}
              nodeCornerRadius={TIP.cell}
              valueScale="linear"
              minLinkWidth={1.5}
              nodeClass={(n: Node) => (n.own ? "fill-muted-foreground/45" : lit(n) ? "fill-bar" : "fill-bar/40")}
              linkBackgroundClass={(l) => `bg-linear-to-r ${FROM[(l as Flow).use]}`}
              hoverDim={1 - INACTIVE}
              nodeLabel={(n: Node, i) => (n.stage === 1 ? `${rank(i)}` : `${axisName(n.folder ? named().name(n.folder) : n.name)} · ${bytes(through(i))}`)}
              nodeLabelClass={LABEL.node}
            />
          </Plot>
        </BaseButton>
        <ChartNote gutter testID="data-lines">{t("data.lines", { list: ranked().map((x, k) => `${k + 1}: ${x.n.name} ${bytes(through(x.i))}`).join(" · ") })}</ChartNote>
        <PrefixNote prefixes={folders()} common={named().common} gutter />
      </View>
    </If>
  );
}

// --- the order its requests needed ---

export const hasOrder = (w: Why | null | undefined) => (w?.order?.loops.length ?? 0) > 0;
export const orderSaid = (o: OrderNeeded) => upper(say(o.phrases, o.text));
export const orderLegend = (o: OrderNeeded): LegendItem[] => [
  { label: t("order.now"), swatch: "bg-state-around" },
  { label: t("order.round"), swatch: "bg-chart-1" },
  ...(o.loops.some((l) => l.rounds.length > 1) ? [{ label: t("order.next"), swatch: "bg-chart-2" }] : []),
];
const waitsSaid = (l: OrderNeeded["loops"][number]) => (l.waits.length ? l.waits.map((w) => t("order.wait", { n: w.requests, why: t(`order.for.${w.for}`) })).join(" · ") : t("order.free"));
const rounds = (l: OrderNeeded["loops"][number]) => l.rounds.length + (l.moreRounds ?? 0);

/** Each loop of requests sent one after another, twice over one scale of time: as it was, and each sent as soon as what
 * it waits for is answered, a block a round (every other one in the other tone). A loop pressed is chosen. */
export function OrderRounds(props: { why: Why; picked: Picked | null; onPick: (p: Picked | null) => void }) {
  const o = () => props.why.order!;
  const lit = (l: OrderNeeded["loops"][number]) => !props.picked || (l.place !== undefined && picksPlace(props.picked, l.place, props.why));
  const name = (l: OrderNeeded["loops"][number]) => l.place ?? `${l.kind} ${l.on}`;
  type Row = { loop: number; name: string; figure: string; to: number; blocks: number[] };
  const rows = computed(() =>
    o().loops.flatMap((l, loop): Row[] => {
      const blocks = l.rounds.map((r) => r.ms);
      return [
        { loop, name: name(l), figure: duration(l.nowMs), to: l.nowMs, blocks: [] },
        { loop, name: "", figure: t("order.figure", { n: rounds(l), t: duration(l.atOnceMs) }), to: l.atOnceMs, blocks },
      ];
    }),
  );
  const most = () => Math.max(1e-9, ...rows().map((r) => r.to));
  const deepest = () => Math.max(0, ...rows().map((r) => r.blocks.length));
  const none = undefined as unknown as number;
  const tone = (x: string) => (r: Row) => (lit(o().loops[r.loop]) ? x : "track");
  const hovered = signal<number | null>(null);
  const tip = () => {
    const r = hovered() === null ? null : rows()[hovered()!];
    if (!r) return null;
    const l = o().loops[r.loop];
    const said = l.rounds.slice(0, 4).map((x) => count(x.requests)).join(" → ");
    return { title: `${l.kind} ${l.on}`, lines: [`${t("runs.requestsN", { n: l.requests })} · ${duration(l.nowMs)} → ${duration(l.atOnceMs)}`, ...(rounds(l) > 1 ? [t("order.nth", { list: rounds(l) > 4 ? `${said} → …` : said })] : []), waitsSaid(l), ...(l.place ? [l.place] : [])] };
  };
  const label = () => orderSaid(o());
  return (
    <If when={!textual()} else={<SimpleTable columns={[t("order.loop"), t("column.requests"), t("order.now"), t("order.atOnce"), t("order.rounds"), t("order.waits")]} end={[1, 2, 3, 4]} rows={o().loops.map((l) => [`${l.kind} ${l.on}`, count(l.requests), duration(l.nowMs), duration(l.atOnceMs), count(rounds(l)), waitsSaid(l)])} />}>
      <BaseButton
        testID="order-press"
        accessibilityLabel={label()}
        onPress={() => {
          const i = pressedRow(hovered(), rows(), (r) => r.to);
          const place = i === null ? undefined : o().loops[rows()[i].loop].place;
          if (place) props.onPick(props.picked && "place" in props.picked && props.picked.place === place ? null : { place });
        }}
        class="rounded-(--radius)"
      >
        <Plot
          testID="order"
          data={rows()}
          xScale={{ type: "linear", domain: [0, most() * 1.45] }}
          yScale={{ type: "band", ...BARS.rows }}
          colorScale={layerTones()}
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
          <Bar value={(r: Row) => (r.blocks.length ? none : r.to)} stack="t" color={tone("around")} cornerRadii={TIP.across} />
          <Each of={Array.from({ length: deepest() }, (_, k) => k)}>{(k) => <Bar value={(r: Row) => r.blocks[k()] ?? none} stack="t" color={tone(k() % 2 ? "computing" : "store")} />}</Each>
          {/* the rounds past those named, together */}
          <Bar value={(r: Row) => (r.blocks.length ? Math.max(0, r.to - r.blocks.reduce((n, x) => n + x, 0)) || none : none)} stack="t" color={tone("around")} />
          <PlotLabel class={LABEL.figure} texts={rows().map((r, i) => ({ text: r.figure, x: r.to, y: i, align: "left" as const, class: ROW_FIGURE }))} />
          <PlotAxis placement="left" format={(i) => axisName(rows()[i]?.name ?? "")} labelClass={AXIS_LABEL} />
        </Plot>
      </BaseButton>
    </If>
  );
}
