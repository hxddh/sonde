// What came of a run's failures, and which of its writes took the place of others: each from what was, on the left, to
// what became of it.

import { computed, signal, Text, View } from "nsh";
import { Button as BaseButton } from "nsh/base";
import { Plot, Sankey } from "nsh/base/plot";
import { count } from "../../format";
import { t } from "../../i18n";
import { say } from "../../phrases";
import type { Aftermath, Overwritten, Why } from "../../types";
import { SimpleTable, TEXT, textual } from "../kit";
import { type Picked, picksPlace } from "./picked";
import { axisName, ChartTip, GUTTER_BOTH, INACTIVE, LABEL, type LegendItem, MOTION, TIP, tipValue } from "./system";

const upper = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);

/** A node of either side: its name, its count, what the pointer says of it, and what a press on it leads to. */
type Node = { name: string; n: number; lines: string[]; tone: string; place?: string; request?: number };
type Flow = { source: number; target: number; value: number; tone: string };
type Graph = { nodes: Node[]; links: Flow[] };

/** Two columns of nodes under their titles (`heads`) and the ribbons between them, as tall as its longer column needs. */
function TwoSides(props: { testID: string; heads: [string, string]; graph: Graph; label: string; lit: (n: Node) => boolean; onPress: (n: Node) => void }) {
  const hovered = signal<number | null>(null);
  const tip = () => {
    const n = hovered() === null ? null : props.graph.nodes[hovered()!];
    return n ? { title: n.name, lines: n.lines } : null;
  };
  const longest = () => {
    const from = new Set(props.graph.links.map((l) => l.source)).size;
    return Math.max(from, props.graph.nodes.length - from);
  };
  return (
    <BaseButton
      testID={`${props.testID}-press`}
      accessibilityLabel={props.label}
      onPress={() => {
        // the node under the pointer; with Return (no pointer), the first
        const n = props.graph.nodes[hovered() ?? 0];
        if (n) props.onPress(n);
      }}
      class="rounded-(--radius)"
    >
      <View class="flex-row justify-between gap-4 pt-1">
        <Text class={TEXT.meta}>{props.heads[0]}</Text>
        <Text class={TEXT.meta}>{props.heads[1]}</Text>
      </View>
      <Plot
        testID={props.testID}
        data={props.graph.nodes}
        accessibilityLabel={props.label}
        accessibilityValue={tipValue(tip())}
        tooltipPlacement="pointer"
        tooltipOffset={10}
        tooltipContent={<ChartTip tip={tip()} />}
        onHoverChange={({ index }) => hovered.set(index)}
        appearGeneration={1}
        motion={MOTION}
        class={`${GUTTER_BOTH} my-3`}
        style={{ height: 56 + longest() * 30 }}
      >
        <Sankey
          links={props.graph.links}
          nodeWidth={7}
          nodePadding={18}
          nodeCornerRadius={TIP.cell}
          valueScale="linear"
          minLinkWidth={1.5}
          nodeClass={(n: Node) => (props.lit(n) ? n.tone : "fill-bar/40")}
          linkBackgroundClass={(l) => `bg-linear-to-r ${(l as Flow).tone}`}
          hoverDim={1 - INACTIVE}
          nodeLabel={(n: Node) => axisName(n.name, ` · ${count(n.n)}`)}
          nodeLabelClass={LABEL.node}
        />
      </Plot>
    </BaseButton>
  );
}

/** Nodes by what they are, made once each, and the ribbons between them added up. */
function graphOf() {
  const nodes: Node[] = [];
  const at = new Map<string, number>();
  const links: Flow[] = [];
  return {
    graph: { nodes, links },
    node(id: string, n: number, make: () => Omit<Node, "n">) {
      if (!at.has(id)) at.set(id, nodes.push({ ...make(), n: 0 }) - 1);
      const i = at.get(id)!;
      nodes[i].n += n;
      return i;
    },
    link(source: number, target: number, value: number, tone: string) {
      const same = links.find((l) => l.source === source && l.target === target && l.tone === tone);
      if (same) same.value += value;
      else links.push({ source, target, value, tone });
    },
  };
}

// --- what became of each failure ---

type Fate = Aftermath["groups"][number]["became"];
const FATES = ["wentOn", "stopped", "unknown", "again", "told"] as const;
const FATE: Record<Fate, { swatch: string; fill: string; flow: string }> = {
  wentOn: { swatch: "bg-status-server", fill: "fill-status-server", flow: "from-status-server/45 to-status-server/45" },
  stopped: { swatch: "bg-chart-2", fill: "fill-chart-2", flow: "from-chart-2/45 to-chart-2/45" },
  unknown: { swatch: "bg-chart-4", fill: "fill-chart-4", flow: "from-chart-4/45 to-chart-4/45" },
  again: { swatch: "bg-bar", fill: "fill-bar", flow: "from-bar/35 to-bar/35" },
  told: { swatch: "bg-muted-foreground/45", fill: "fill-muted-foreground/45", flow: "from-muted-foreground/25 to-muted-foreground/25" },
};

export const hasAftermath = (w: Why | null | undefined) => (w?.aftermath?.groups.length ?? 0) > 0;
export const aftermathSaid = (a: Aftermath) => upper(say(a.phrases, a.text));
export const aftermathLegend = (a: Aftermath): LegendItem[] => FATES.filter((f) => a.groups.some((g) => g.became === f)).map((f) => ({ label: t(`aftermath.${f}`), swatch: FATE[f].swatch }));

/** "Get 503 SlowDown": what was asked, and how it failed (its status alone where an S3 code is in no gutter). */
const failure = (g: Aftermath["groups"][number]) => `${g.kind.replace(/Object$/, "")} ${g.failed === "no answer" ? t("statuses.noAnswer") : g.failed}`;

/** The calls that failed, by kind, answer and line, and what became of them. A press opens the first of them. */
export function AfterFailures(props: { why: Why; onRequest?: (id: number) => void }) {
  const a = () => props.why.aftermath!;
  const graph = computed(() => {
    const g = graphOf();
    for (const x of a().groups) {
      const from = g.node(`${x.kind} ${x.failed} ${x.place ?? ""}`, x.calls, () => ({
        name: failure(x),
        tone: "fill-bar",
        request: x.first,
        lines: [...(x.place ? [x.place] : []), t("aftermath.attempts", { n: x.attempts }), ...(x.injected ? [t("aftermath.injected", { n: x.injected })] : []), ...(props.onRequest ? [t("aftermath.press", { id: x.first })] : [])],
      }));
      const to = g.node(x.became, x.calls, () => ({ name: t(`aftermath.${x.became}`), tone: FATE[x.became].fill, request: x.first, lines: [t(`aftermath.about.${x.became}`), ...(props.onRequest ? [t("aftermath.press", { id: x.first })] : [])] }));
      g.link(from, to, x.calls, FATE[x.became].flow);
    }
    return g.graph;
  });
  return (
    <If
      when={!textual()}
      else={<SimpleTable columns={[t("aftermath.what"), t("aftermath.became"), t("aftermath.calls"), t("aftermath.first"), t("aftermath.line")]} end={[2, 3]} rows={a().groups.map((g) => [failure(g), t(`aftermath.${g.became}`), count(g.calls), `#${g.first}`, g.place ?? ""])} />}
    >
      <TwoSides testID="aftermath" heads={[t("aftermath.what"), t("aftermath.became")]} graph={graph()} label={aftermathSaid(a())} lit={() => true} onPress={(n) => n.request !== undefined && props.onRequest?.(n.request)} />
    </If>
  );
}

// --- who wrote over whom ---

type Was = Overwritten["groups"][number]["was"];
const WERE = ["unread", "read", "same"] as const;
const WAS: Record<Was, { swatch: string; flow: string }> = {
  unread: { swatch: "bg-status-server", flow: "from-status-server/45 to-status-server/45" },
  read: { swatch: "bg-bar", flow: "from-bar/35 to-bar/35" },
  same: { swatch: "bg-chart-4", flow: "from-chart-4/45 to-chart-4/45" },
};

export const hasOver = (w: Why | null | undefined) => (w?.over?.groups.length ?? 0) > 0;
export const overSaid = (o: Overwritten) => upper(say(o.phrases, o.text));
export const overLegend = (o: Overwritten): LegendItem[] => WERE.filter((w) => o.groups.some((g) => g.was === w)).map((w) => ({ label: t(`over.${w}`), swatch: WAS[w].swatch }));

/** The lines whose writes were replaced, and the lines whose writes took their place, each ribbon in the tone of what
 * was of the write that is gone. A line pressed is chosen. */
export function WroteOver(props: { why: Why; picked: Picked | null; onPick: (p: Picked | null) => void }) {
  const o = () => props.why.over!;
  const graph = computed(() => {
    const g = graphOf();
    for (const x of o().groups) {
      const end = (side: "of" | "by", place?: string) =>
        g.node(`${side} ${place ?? ""} ${x.on}`, x.writes, () => ({ name: place ?? x.on, tone: "fill-bar", place, lines: [t(`over.${side}`), x.on, t("over.such", { key: x.key })] }));
      g.link(end("of", x.first), end("by", x.then), x.writes, WAS[x.was].flow);
    }
    return g.graph;
  });
  const lit = (n: Node) => !props.picked || (n.place !== undefined && picksPlace(props.picked, n.place, props.why));
  return (
    <If
      when={!textual()}
      else={<SimpleTable columns={[t("over.of"), t("over.by"), t("over.on"), t("over.it"), t("over.writes")]} end={[4]} rows={o().groups.map((g) => [g.first ?? "", g.then ?? "", g.on, t(`over.${g.was}`), count(g.writes)])} />}
    >
      <TwoSides
        testID="over"
        heads={[t("over.was"), t("over.now")]}
        graph={graph()}
        label={overSaid(o())}
        lit={lit}
        onPress={(n) => {
          if (n.place) props.onPick(props.picked && "place" in props.picked && props.picked.place === n.place ? null : { place: n.place });
        }}
      />
    </If>
  );
}
