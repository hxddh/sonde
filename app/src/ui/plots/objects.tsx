// What a run did to its objects over time: the order it published in, and what a few of them went through.

import { computed, signal, Text, View } from "nsh";
import { Button as BaseButton } from "nsh/base";
import { Bar, Plot, PlotAxis } from "nsh/base/plot";
import { bytes, count, duration } from "../../format";
import { t } from "../../i18n";
import { say } from "../../phrases";
import type { ObjectHistory, Origins, Publishing, Why } from "../../types";
import { Heading, SimpleTable, TEXT, textual } from "../kit";
import { type Picked, picksPlace } from "./picked";
import { AXIS_LABEL, axisName, BARS, ChartTip, CROSS_BAND, GUTTER, layerTones, type LegendItem, MOTION, pressedRow, rowsHeight, TICK_ROOM, TimeAxis, tipValue } from "./system";

export const upper = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);
export const none = undefined as unknown as number;
export type Mark = { from: number; to: number };
/** A row's marks as pieces laid end to end, `lane` between them: bars of a band would stand under one another. */
type Piece<T> = { length: number; tone: T };
export function pieces<T>(marks: (Mark & { tone: T })[], lane: T, from: number, to: number): Piece<T>[] {
  const out: Piece<T>[] = [];
  let at = from;
  const add = (end: number, tone: T) => {
    if (end <= at) return;
    const last = out[out.length - 1];
    if (last && last.tone === tone) last.length += end - at;
    else out.push({ length: end - at, tone });
    at = end;
  };
  for (const m of [...marks].sort((a, b) => a.from - b.from)) {
    add(m.from, lane);
    add(m.to, m.tone);
  }
  add(to, lane);
  return out;
}
/** The least of the plot a mark takes: a request of a millisecond is seen in a run of an hour. */
const SEEN = 0.004;
export const seen = (m: Mark, most: number): Mark => ({ from: Math.min(m.from, most * (1 - SEEN)), to: Math.max(m.to, Math.min(m.from, most * (1 - SEEN)) + most * SEEN) });
const layers = (n: number) => Array.from({ length: n }, (_, k) => k);

// --- the order it published in ---

type Does = Publishing["steps"][number]["does"] | "risk" | "table";
type TableOf = NonNullable<Publishing["tables"]>[number];
const DOES: Record<Does, { tone: string; swatch: string }> = {
  write: { tone: "store", swatch: "bg-chart-1" },
  mark: { tone: "computing", swatch: "bg-chart-2" },
  delete: { tone: "waiting", swatch: "bg-chart-4" },
  risk: { tone: "failed", swatch: "bg-status-server" },
  table: { tone: "store", swatch: "bg-chart-1" },
};
/** A table's versions: its files written, their wait, the commit, and one sent with nothing to hold it. */
const VERSION = { files: DOES.write, wait: { tone: "around", swatch: "bg-state-around" }, commit: DOES.mark, free: DOES.risk } as const;
const tablesOf = (p: Publishing) => p.tables ?? [];
const tableSaid = (x: TableOf) => upper(say(x.phrases, x.text));
const versionsOf = (p: Publishing) => tablesOf(p).flatMap((x) => x.versions);
type Toned = Mark & { tone: string };
/** What is left of marks where others lie over them. */
const under = (marks: Toned[], over: Mark[]): Toned[] =>
  over.reduce((left, o) => left.flatMap((m) => (o.to <= m.from || o.from >= m.to ? [m] : [{ ...m, to: o.from }, { ...m, from: o.to }].filter((x) => x.to > x.from))), marks);
/** A table's versions as pieces of its row: each commit wide enough to be seen, its files before it, and their wait in what is left. */
export const versionMarks = (versions: TableOf["versions"], most: number): Toned[] => {
  const all = versions.map((v) => ({ v, sent: seen({ from: v.sentMs, to: v.toMs }, most) }));
  const commits = all.map(({ v, sent }) => ({ ...sent, tone: v.held ? VERSION.commit.tone : VERSION.free.tone }));
  const wrote = all.filter(({ v }) => v.files > 0);
  const files = under(wrote.map(({ v, sent }) => {
    const from = Math.max(0, Math.min(v.fromMs, sent.from - most * SEEN));
    return { from, to: Math.max(v.wroteMs, from + most * SEEN), tone: VERSION.files.tone };
  }), commits);
  const waits = under(wrote.filter(({ v }) => v.sentMs > v.wroteMs).map(({ v }) => ({ from: v.wroteMs, to: v.sentMs, tone: VERSION.wait.tone })), [...commits, ...files]);
  return [...commits, ...files, ...waits];
};

export const hasPublishing = (w: Why | null | undefined) => (w?.publishing?.steps.length ?? 0) + (w?.publishing?.tables?.length ?? 0) > 0;
export const publishingSaid = (p: Publishing) => upper(say(p.phrases, p.text));
export const publishingLegend = (p: Publishing): LegendItem[] => {
  const v = versionsOf(p);
  return [
    ...(["write", "mark", "delete", "risk"] as const).filter((d) => (d === "risk" ? p.gaps.length > 0 : p.steps.some((s) => s.does === d) || (d === "write" && v.some((x) => x.files > 0)))).map((d) => ({ label: t(`publish.${d}`), swatch: DOES[d].swatch })),
    ...(["wait", "commit", "free"] as const).filter((k) => v.some((x) => (k === "wait" ? x.files > 0 : x.held === (k === "commit")))).map((k) => ({ label: t(`publish.${k}`), swatch: VERSION[k].swatch })),
  ];
};
/** What a table's row says: whether several writers are safe, its versions, and the longest its files waited. */
const tableLines = (x: TableOf): string[] => [
  tableSaid(x),
  [t("publish.commits", { n: x.commits }), ...(x.waitedMs === undefined ? [] : [t("publish.waited", { time: duration(x.waitedMs) })])].join(" · "),
  ...(x.free > 0 && x.free < x.commits ? [t("publish.freeOf", { n: x.free })] : []),
];
const riskSaid = (g: Publishing["gaps"][number]) => t(`publish.risk.${g.as}`, { n: g.objects, time: duration(g.toMs - g.fromMs) });

/** What the run wrote, marked and deleted, a row each over the run's time, and each table's versions in one; under them
 * the stretches in which a crash leaves what it should not. A row pressed chooses the line that sent it. */
export function PublishOrder(props: { why: Why; picked: Picked | null; onPick: (p: Picked | null) => void }) {
  const p = () => props.why.publishing!;
  type Row = { does: Does; name: string; place?: string; requests: number; marks: (Mark & { tone?: string })[]; lines: string[] };
  const most = computed(() => Math.max(1e-9, ...p().steps.flatMap((s) => s.spans.map((x) => x.toMs)), ...versionsOf(p()).map((v) => v.toMs), ...p().gaps.map((g) => g.toMs)));
  const rows = computed((): Row[] => [
    ...tablesOf(p()).map((x) => ({ does: "table" as const, name: x.name, requests: 0, marks: versionMarks(x.versions, most()), lines: tableLines(x) })),
    ...p().steps.map((s) => ({ does: s.does, name: s.on, place: s.place, requests: s.requests, marks: s.spans.map((x) => seen({ from: x.fromMs, to: x.toMs }, most())), lines: [`${t(`publish.${s.does}`)} · ${t("runs.requestsN", { n: s.requests })}`, `+${duration(s.spans[0].fromMs)} – +${duration(s.spans[s.spans.length - 1].toMs)}`, ...(s.place ? [s.place] : [])] })),
    ...(p().gaps.length ? [{ does: "risk" as const, name: t("publish.atRisk"), requests: 0, marks: p().gaps.map((g) => seen({ from: g.fromMs, to: g.toMs }, most())), lines: [...p().gaps.slice(0, 3).map(riskSaid), ...(p().gaps.length > 3 ? ["…"] : [])] }] : []),
  ]);
  const lit = (r: Row) => !props.picked || r.does === "risk" || r.does === "table" || (r.place !== undefined && picksPlace(props.picked, r.place, props.why));
  const tone = (r: Row) => (lit(r) ? DOES[r.does].tone : "around");
  const laid = computed(() => rows().map((r) => pieces(r.marks.map((m) => ({ ...m, tone: m.tone ?? tone(r) })), "track", 0, most())));
  const deepest = () => Math.max(0, ...laid().map((x) => x.length));
  const hovered = signal<number | null>(null);
  const tip = () => {
    const r = hovered() === null ? null : rows()[hovered()!];
    return r ? { title: r.name, lines: r.lines } : null;
  };
  const label = () => publishingSaid(p());
  return (
    <If
      when={!textual()}
      else={
        <SimpleTable
          columns={[t("publish.what"), t("publish.on"), t("column.requests"), t("publish.from"), t("publish.to")]}
          end={[2, 3, 4]}
          rows={[
            ...tablesOf(p()).map((x) => [t("publish.commits", { n: x.commits }), tableSaid(x), count(x.commits), duration(x.versions[0].fromMs), duration(x.versions[x.versions.length - 1].toMs)]),
            ...p().steps.map((s) => [t(`publish.${s.does}`), s.on, count(s.requests), duration(s.spans[0].fromMs), duration(s.spans[s.spans.length - 1].toMs)]),
            ...p().gaps.map((g) => [t("publish.risk"), riskSaid(g), "", duration(g.fromMs), duration(g.toMs)]),
          ]}
        />
      }
    >
      <BaseButton
        testID="publishing-press"
        accessibilityLabel={label()}
        onPress={() => {
          const i = pressedRow(hovered(), rows(), (r) => r.requests);
          const place = i === null ? undefined : rows()[i].place;
          if (place) props.onPick(props.picked && "place" in props.picked && props.picked.place === place ? null : { place });
        }}
        class="rounded-(--radius)"
      >
        <Plot
          testID="publishing"
          data={rows()}
          xScale={{ type: "linear", domain: [0, most()] }}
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
          class={`${GUTTER} ${TICK_ROOM}`}
          style={{ height: rowsHeight(rows().length) }}
        >
          <Each of={layers(deepest())}>{(k) => <Bar stack="lane" value={(_: Row, i: number) => laid()[i]?.[k()]?.length ?? none} color={(_: Row, i: number) => laid()[i]?.[k()]?.tone ?? "track"} />}</Each>
          <PlotAxis placement="left" format={(i) => axisName(rows()[i]?.name ?? "")} labelClass={AXIS_LABEL} />
          <TimeAxis domain={[0, most()]} />
        </Plot>
      </BaseButton>
    </If>
  );
}

// --- where its keys came from ---

type How = Origins["steps"][number]["how"];
const HOW: Record<How, { tone: string; swatch: string }> = {
  given: { tone: "around", swatch: "bg-state-around" },
  listed: { tone: "store", swatch: "bg-chart-1" },
  named: { tone: "computing", swatch: "bg-chart-2" },
  // (a page is a listing's)
  page: { tone: "store", swatch: "bg-chart-1" },
  written: { tone: "waiting", swatch: "bg-chart-4" },
};
export const hasOrigins = (w: Why | null | undefined) => (w?.origins?.steps.length ?? 0) > 0;
export const originsSaid = (o: Origins) => upper(say(o.phrases, o.text));
export const originsLegend = (o: Origins): LegendItem[] => (["given", "listed", "named", "written"] as const).filter((h) => o.steps.some((s) => s.how === h || (h === "listed" && s.how === "page"))).map((h) => ({ label: t(`origins.${h}`), swatch: HOW[h].swatch }));

/** A step's row by name: "Get data/day-{n}/", the folder's last parts as they fit. */
const NAMED = 17;
function stepName(s: Origins["steps"][number]): string {
  const parts = s.on.split("/").filter(Boolean);
  let tail = "";
  while (parts.length && (!tail || tail.length + parts[parts.length - 1].length < NAMED)) tail = `${parts.pop()}/${tail}`;
  return `${s.kind.replace(/Object(s|Versions)?(V2)?$/, "")} ${tail.length > NAMED + 1 ? `${tail.slice(0, NAMED)}…` : tail || "/"}`;
}

/** Where the keys the run asked for came from: a row for each kind of request and folder over the run's time, what the
 * program began with first, then what each answer let it ask for. A row pressed chooses the line that sent it. */
export function KeyOrigins(props: { why: Why; picked: Picked | null; onPick: (p: Picked | null) => void }) {
  const o = () => props.why.origins!;
  type Step = Origins["steps"][number];
  type Row = Step & { name: string; marks: Mark[] };
  const most = computed(() => Math.max(1e-9, ...o().steps.flatMap((s) => s.spans.map((x) => x.toMs))));
  const rows = computed((): Row[] => o().steps.map((s) => ({ ...s, name: stepName(s), marks: s.spans.map((x) => seen({ from: x.fromMs, to: x.toMs }, most())) })));
  const lit = (r: Row) => !props.picked || (r.place !== undefined && picksPlace(props.picked, r.place, props.why));
  const laid = computed(() => rows().map((r) => pieces(r.marks.map((m) => ({ ...m, tone: lit(r) ? HOW[r.how].tone : "around" })), "track", 0, most())));
  const deepest = () => Math.max(0, ...laid().map((x) => x.length));
  const hovered = signal<number | null>(null);
  const source = (s: Step) => (s.from === undefined ? null : `${o().steps[s.from].kind} ${o().steps[s.from].on}`);
  const at = (s: Step) => (s.could === undefined ? "" : t("origins.atOnce", { now: count(s.atOnce), could: count(s.could) }));
  const tip = () => {
    const r = hovered() === null ? null : rows()[hovered()!];
    return r ? { title: `${r.kind} ${r.on}`, lines: [`${t(`origins.${r.how}`)}${r.from === undefined ? "" : ` · ${t("origins.from", { on: source(r)! })}`}`, [t("runs.requestsN", { n: r.requests }), at(r)].filter(Boolean).join(" · "), `+${duration(r.spans[0].fromMs)} – +${duration(r.spans[r.spans.length - 1].toMs)}`, ...(r.place ? [r.place] : [])] } : null;
  };
  const label = () => originsSaid(o());
  return (
    <If when={!textual()} else={<SimpleTable columns={[t("origins.kind"), t("origins.on"), t("origins.how"), t("column.requests"), t("origins.now"), t("origins.could")]} end={[3, 4, 5]} rows={o().steps.map((s) => [s.kind, s.on, t(`origins.${s.how}`) + (s.from === undefined ? "" : ` · ${source(s)}`), count(s.requests), count(s.atOnce), s.could === undefined ? "" : count(s.could)])} />}>
      <BaseButton
        testID="origins-press"
        accessibilityLabel={label()}
        onPress={() => {
          const i = pressedRow(hovered(), rows(), (r) => r.requests);
          const place = i === null ? undefined : rows()[i].place;
          if (place) props.onPick(props.picked && "place" in props.picked && props.picked.place === place ? null : { place });
        }}
        class="rounded-(--radius)"
      >
        <Plot
          testID="origins"
          data={rows()}
          xScale={{ type: "linear", domain: [0, most()] }}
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
          class={`${GUTTER} ${TICK_ROOM}`}
          style={{ height: rowsHeight(rows().length) }}
        >
          <Each of={layers(deepest())}>{(k) => <Bar stack="lane" value={(_: Row, i: number) => laid()[i]?.[k()]?.length ?? none} color={(_: Row, i: number) => laid()[i]?.[k()]?.tone ?? "track"} />}</Each>
          <PlotAxis placement="left" format={(i) => rows()[i]?.name ?? ""} labelClass={AXIS_LABEL} />
          <TimeAxis domain={[0, most()]} />
        </Plot>
      </BaseButton>
    </If>
  );
}

// --- what a few objects went through ---

export const hasHistory = (w: Why | null | undefined) => (w?.history?.objects.length ?? 0) > 0;
/** (it begins with the object's key: as it is) */
export const historySaid = (h: ObjectHistory) => say(h.phrases, h.text);
export const historyLegend = (h: ObjectHistory): LegendItem[] => {
  const reads = h.objects.flatMap((o) => o.lives.flatMap((l) => l.reads));
  return [{ label: t("lives.there"), swatch: "bg-bar-track" }, ...(reads.some((r) => !r.outlived) ? [{ label: t("lives.read"), swatch: "bg-chart-1" }] : []), ...(reads.some((r) => r.outlived) ? [{ label: t("lives.outlived"), swatch: "bg-chart-4" }] : [])];
};
const fileOf = (key: string) => key.slice(key.lastIndexOf("/", key.length - 2) + 1);

/** A few objects, a row for each version: from its write until the next replaced it, and on it the reads that saw it.
 * A read past its row's end was of a version replaced as it was read. */
export function ObjectLives(props: { why: Why; picked: Picked | null; onPick: (p: Picked | null) => void }) {
  const h = () => props.why.history!;
  type Life = ObjectHistory["objects"][number]["lives"][number];
  type Row = { key: string; life: Life; name: string; there: Mark; reads: (Mark & { outlived: boolean })[] };
  const most = () => Math.max(1e-9, ...h().objects.flatMap((o) => o.lives.flatMap((l) => [l.fromMs ?? 0, l.toMs ?? 0, ...l.reads.map((r) => r.toMs)]))) * 1.01;
  const rows = computed((): Row[] =>
    h().objects.flatMap((o) =>
      o.lives.map((life) => ({
        key: o.key,
        life,
        name: `${axisName(fileOf(o.key)).slice(0, 18)} · ${t("lives.version", { n: life.n })}`,
        there: seen({ from: life.fromMs ?? 0, to: life.toMs ?? most() }, most()),
        reads: life.reads.map((r) => ({ ...seen({ from: r.fromMs, to: r.toMs }, most()), outlived: r.outlived ?? false })),
      })),
    ),
  );
  const lit = (r: Row) => !props.picked || (r.life.place !== undefined && picksPlace(props.picked, r.life.place, props.why));
  // (a read past the version's end is laid after its lane; one sent before the write was answered starts it)
  const laid = computed(() => rows().map((r) => pieces(r.reads.map((x) => ({ from: Math.max(x.from, r.there.from), to: x.to, tone: !lit(r) ? "around" : x.outlived ? "waiting" : "store" })), "track", r.there.from, r.there.to)));
  const deepest = () => Math.max(0, ...laid().map((x) => x.length));
  const hovered = signal<number | null>(null);
  const readsOf = (l: Life) => l.reads.length + (l.moreReads ?? 0);
  const span = (l: Life) => t(l.toMs === undefined ? "lives.since" : l.deleted ? "lives.deleted" : "lives.until", { a: l.fromMs === undefined ? t("lives.before") : `+${duration(l.fromMs)}`, b: duration(l.toMs ?? 0) });
  const tip = () => {
    const r = hovered() === null ? null : rows()[hovered()!];
    if (!r) return null;
    const late = r.life.reads.filter((x) => x.outlived).length;
    return { title: r.key, lines: [`${t("lives.version", { n: r.life.n })}${r.life.bytes === undefined ? "" : ` · ${bytes(r.life.bytes)}`}`, span(r.life), t("lives.reads", { n: readsOf(r.life) }) + (late ? ` · ${t("lives.late", { n: late })}` : ""), ...(r.life.place ? [r.life.place] : [])] };
  };
  const label = () => historySaid(h());
  return (
    <If when={!textual()} else={<SimpleTable columns={[t("lives.object"), t("lives.versionColumn"), t("lives.when"), t("lives.readsColumn"), t("data.bytes")]} end={[1, 3, 4]} rows={rows().map((r) => [r.key, count(r.life.n), span(r.life), count(readsOf(r.life)), r.life.bytes === undefined ? "" : bytes(r.life.bytes)])} />}>
      <BaseButton
        testID="history-press"
        accessibilityLabel={label()}
        onPress={() => {
          const i = pressedRow(hovered(), rows(), (r) => readsOf(r.life));
          const place = i === null ? undefined : rows()[i].life.place;
          if (place) props.onPick(props.picked && "place" in props.picked && props.picked.place === place ? null : { place });
        }}
        class="rounded-(--radius)"
      >
        <Plot
          testID="history"
          data={rows()}
          xScale={{ type: "linear", domain: [0, most()] }}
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
          class={`${GUTTER} ${TICK_ROOM}`}
          style={{ height: rowsHeight(rows().length) }}
        >
          <Each of={layers(deepest())}>{(k) => <Bar stack="lane" base={(r: Row) => r.there.from} value={(_: Row, i: number) => laid()[i]?.[k()]?.length ?? none} color={(_: Row, i: number) => laid()[i]?.[k()]?.tone ?? "track"} />}</Each>
          <PlotAxis placement="left" format={(i) => axisName(rows()[i]?.name ?? "")} labelClass={AXIS_LABEL} />
          <TimeAxis domain={[0, most()]} />
        </Plot>
      </BaseButton>
    </If>
  );
}

/** Under who wrote over whom: a few of those objects, version by version. */
export function LivesPart(props: { why: Why; picked: Picked | null; onPick: (p: Picked | null) => void }) {
  return (
    <If when={hasHistory(props.why)}>
      <View testID="history-part" class="gap-2">
        <Heading>{t("lives.title")}</Heading>
        <Text class={TEXT.note}>{historySaid(props.why.history!)}</Text>
        <ObjectLives why={props.why} picked={props.picked} onPick={props.onPick} />
      </View>
    </If>
  );
}
