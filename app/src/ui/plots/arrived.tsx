// What a run took for granted, and what came to where it looked: the things that must hold and how long each had to,
// what came to a folder it lists and when it was asked for, how much of what it took it used.

import { computed, type JSX, signal, Text, View } from "nsh";
import { Button as BaseButton } from "nsh/base";
import { Bar, Plot, PlotAxis } from "nsh/base/plot";
import { bytes, count, duration, moment, percent } from "../../format";
import { t } from "../../i18n";
import { say } from "../../phrases";
import type { Came, DataUsed, Premises, Taken, Why } from "../../types";
import { Button, FOCUS, SimpleTable, TEXT, textual, WIDTH } from "../kit";
import { type Mark, none, pieces, seen, upper } from "./objects";
import { type Picked, picksPlace } from "./picked";
import { AXIS_LABEL, axisName, BARS, ChartTip, CROSS_BAND, GUTTER, LABEL, layerTones, type LegendItem, MOTION, pressedRow, rowsHeight, thinRowsHeight, TICK_ROOM, TimeAxis, tipValue } from "./system";

const layers = (n: number) => Array.from({ length: n }, (_, k) => k);
export const fileOf = (key: string) => key.slice(key.lastIndexOf("/", key.length - 2) + 1);
/** Each key by its file's name; those of one name in folders of their own by the first folder they differ in too
 * (`east/part-0.parquet`, `west/part-0.parquet`), those of one key (a file written twice) by which it is. */
export function filesApart(keys: string[]): string[] {
  const alike = new Map<string, string[]>();
  for (const k of new Set(keys)) alike.set(fileOf(k), [...(alike.get(fileOf(k)) ?? []), k]);
  const nth = new Map<string, number>();
  return keys.map((k) => {
    const file = fileOf(k);
    const same = alike.get(file)!.map((x) => x.split("/"));
    const parts = k.split("/");
    const at = same.length < 2 ? -1 : parts.findIndex((p, i) => same.some((s) => s[i] !== p));
    const n = (nth.get(k) ?? 0) + 1;
    nth.set(k, n);
    const twice = keys.indexOf(k) !== keys.lastIndexOf(k);
    return `${at >= 0 && at < parts.length - 1 ? `${parts[at]}/` : ""}${axisName(file, twice ? ` (${n})` : "")}`;
  });
}

type RowsProps<R> = {
  testID: string;
  rows: R[];
  laid: { length: number; tone: string }[][];
  base?: (r: R) => number;
  most: number;
  height: number;
  /** a row's name (none: rows too thin for one) */
  name?: (r: R) => string;
  tip: (r: R) => { title: string; lines: string[] };
  label: string;
  axis: () => JSX.Element;
};
/** Rows of pieces laid end to end, and which of them the pointer is on. */
export function Rows<R>(props: RowsProps<R> & { onHover: (i: number | null) => void }) {
  const hovered = signal<number | null>(null);
  const deepest = () => Math.max(0, ...props.laid.map((x) => x.length));
  const tip = () => {
    const r = hovered() === null ? undefined : props.rows[hovered()!];
    return r ? props.tip(r) : null;
  };
  return (
    <Plot
      testID={props.testID}
      data={props.rows}
      xScale={{ type: "linear", domain: [0, props.most] }}
      yScale={{ type: "band", ...BARS.rows }}
      colorScale={layerTones()}
      accessibilityLabel={props.label}
      accessibilityValue={tipValue(tip())}
      appearGeneration={1}
      motion={MOTION}
      crossLineClass={CROSS_BAND}
      tooltipPlacement="pointer"
      tooltipOffset={10}
      tooltipContent={<ChartTip tip={tip()} />}
      onHoverChange={({ index }) => {
        hovered.set(index);
        props.onHover(index);
      }}
      class={`${GUTTER} ${TICK_ROOM}`}
      style={{ height: props.height }}
    >
      <Each of={layers(deepest())}>{(k) => <Bar stack="lane" base={props.base ? (r: R) => props.base!(r) : undefined} value={(_: R, i: number) => props.laid[i]?.[k()]?.length ?? none} color={(_: R, i: number) => props.laid[i]?.[k()]?.tone ?? "track"} />}</Each>
      <PlotAxis placement="left" format={(i) => (props.name && props.rows[i] !== undefined ? axisName(props.name(props.rows[i])) : "")} labelClass={AXIS_LABEL} />
      {props.axis()}
    </Plot>
  );
}

// --- what must hold ---

/** Under the findings: how many things the run takes for granted, and a press to them (no mistake: no finding). */
export function RestsOn(props: { why: Why | null | undefined; onPress: () => void }) {
  return (
    <If when={hasPremises(props.why)}>
      <View class="flex-row">
        <Button small variant="ghost" icon="info" label={t("premises.line", { n: props.why!.premises!.premises.length + (props.why!.premises!.more ?? 0) })} onPress={props.onPress} testID="premises-line" />
      </View>
    </If>
  );
}

export const hasPremises = (w: Why | null | undefined) => (w?.premises?.premises.length ?? 0) > 0;
export const premisesSaid = (x: Premises) => upper(say(x.phrases, x.text));

/** What must hold for the run to have been right: each, what breaks it, how to make sure of it, and the lines it is
 * about. One pressed chooses its line in every chart. */
export function PremisesList(props: { why: Why; picked: Picked | null; onPick: (p: Picked | null) => void }) {
  const said = (x: Premises["premises"][number], i: 0 | 1 | 2) => say(x.phrases?.[i] ? [x.phrases[i]] : undefined, [x.text, x.breaks, x.ensure][i]);
  const where = (x: Premises["premises"][number]) => [...new Set([x.looked, x.acted].filter(Boolean))].join(" → ") || `#${x.at}`;
  const lit = (x: Premises["premises"][number]) => !props.picked || [x.looked, x.acted].some((p) => p !== undefined && picksPlace(props.picked!, p, props.why));
  return (
    <View class="gap-1">
      <Each of={props.why.premises!.premises}>
        {(x, i) => (
          <BaseButton
            testID={`premise-${i()}`}
            accessibilityLabel={`${upper(said(x(), 0))}. ${t("premises.breaks")}: ${said(x(), 1)}. ${t("premises.ensure")}: ${said(x(), 2)}`}
            disabled={!(x().acted ?? x().looked)}
            onPress={() => {
              const place = x().acted ?? x().looked;
              if (place) props.onPick(props.picked && "place" in props.picked && props.picked.place === place ? null : { place });
            }}
            class={`-mx-2 items-stretch gap-1 rounded-(--radius-sm) px-2 py-2 ${(x().acted ?? x().looked) ? "hover:bg-muted" : ""} ${FOCUS} ${lit(x()) ? "" : "opacity-40"}`}
          >
            <Text class={TEXT.body}>{upper(said(x(), 0))}</Text>
            <Each of={[1, 2] as const}>
              {(k) => (
                <View class="flex-row gap-2">
                  <Text class={`${WIDTH.badge} shrink-0 ${TEXT.note}`}>{t(k() === 1 ? "premises.breaks" : "premises.ensure")}</Text>
                  <Text class={`min-w-0 flex-1 ${TEXT.small}`}>{upper(said(x(), k()))}</Text>
                </View>
              )}
            </Each>
            <Text class={`line-clamp-1 ${TEXT.note}`}>{[where(x()), x().trial ? t("premises.trial", { name: x().trial! }) : ""].filter(Boolean).join(" · ")}</Text>
          </BaseButton>
        )}
      </Each>
    </View>
  );
}

// --- how long each had to ---

type Window = NonNullable<Premises["windows"]>[number];
type Held = "open" | "broken" | "held";
const HELD: Record<Held, { tone: string; swatch: string }> = {
  broken: { tone: "failed", swatch: "bg-status-server" },
  open: { tone: "waiting", swatch: "bg-chart-4" },
  held: { tone: "around", swatch: "bg-state-around" },
};
const heldOf = (w: Window): Held => (w.broken ? "broken" : w.held ? "held" : "open");
/** The most rows drawn: those another write came in, then the longest. */
const WINDOWS = 24;
export const hasWindows = (w: Why | null | undefined) => (w?.premises?.windows?.length ?? 0) > 0;
export const windowsLegend = (x: Premises): LegendItem[] => (["broken", "open", "held"] as const).filter((h) => x.windows?.some((w) => heldOf(w) === h)).map((h) => ({ label: t(`windows.${h}`), swatch: HELD[h].swatch }));
export const windowsSaid = (x: Premises) => {
  const all = x.windows ?? [];
  const broken = all.filter((w) => w.broken).length;
  const longest = Math.max(0, ...all.map((w) => w.toMs - w.fromMs));
  const more = Math.max(0, all.length - WINDOWS) + (x.moreWindows ?? 0);
  return [t("windows.text", { n: all.length + (x.moreWindows ?? 0), most: duration(longest) }), broken ? t("windows.textBroken", { n: broken }) : "", more ? t("windows.more", { n: count(more) }) : ""].filter(Boolean).join(" · ");
};

/** From each look at a key to what went by it, a row each over the run's time. A press opens what went by it. */
export function Windows(props: { why: Why; onRequest?: (id: number) => void }) {
  const all = () => props.why.premises!.windows!;
  const rows = computed(() => all().slice(0, WINDOWS).sort((a, b) => a.fromMs - b.fromMs));
  const most = computed(() => Math.max(1e-9, ...all().map((w) => w.toMs)));
  const laid = computed(() =>
    rows().map((w) => pieces([{ ...seen({ from: w.fromMs, to: w.toMs }, most()), tone: HELD[heldOf(w)].tone }], "track", 0, most())),
  );
  const at = signal<number | null>(null);
  const label = () => windowsSaid(props.why.premises!);
  const line = (w: Window) => t("windows.from", { a: count(w.look), b: count(w.act), time: duration(w.toMs - w.fromMs) });
  return (
    <If when={!textual()} else={<SimpleTable columns={[t("lives.object"), t("windows.openFor"), t("publish.from"), t("publish.to"), t("windows.state")]} end={[1, 2, 3]} rows={all().map((w) => [w.key, duration(w.toMs - w.fromMs), duration(w.fromMs), duration(w.toMs), t(`windows.${heldOf(w)}`)])} />}>
      <BaseButton
        testID="windows-press"
        accessibilityLabel={label()}
        disabled={!props.onRequest}
        onPress={() => {
          const i = pressedRow(at(), rows(), (w) => w.toMs - w.fromMs);
          if (i !== null) props.onRequest?.(rows()[i].act);
        }}
        class="items-stretch rounded-(--radius)"
      >
        <Rows testID="windows" rows={rows()} laid={laid()} most={most()} height={rowsHeight(rows().length)} name={(w) => fileOf(w.key)} tip={(w) => ({ title: w.key, lines: [line(w), t(`windows.${heldOf(w)}`)] })} label={label()} axis={() => <TimeAxis domain={[0, most()]} />} onHover={(i) => at.set(i)} />
      </BaseButton>
    </If>
  );
}

// --- what came, and when it was asked for ---

type Fate = Came["objects"][number]["fate"];
const FATES = ["missed", "unlooked", "asked", "left"] as const;
const FATE: Record<Fate, { tone: string; swatch: string }> = {
  missed: { tone: "failed", swatch: "bg-status-server" },
  unlooked: { tone: "waiting", swatch: "bg-chart-4" },
  asked: { tone: "store", swatch: "bg-chart-1" },
  left: { tone: "around", swatch: "bg-state-around" },
};
export const hasCame = (w: Why | null | undefined) => (w?.came?.objects.length ?? 0) > 0;
export const cameSaid = (c: Came) => upper(say(c.phrases, c.text));
export const cameLegend = (c: Came): LegendItem[] => [{ label: t("came.look"), swatch: "bg-chart-2" }, ...FATES.filter((f) => c.objects.some((o) => o.fate === f)).map((f) => ({ label: t(`came.${f}`), swatch: FATE[f].swatch }))];

/** When the folder was listed, and under it what came to it, a thin row each in the order it came: from its coming to
 * the first request for it, or on to the run's end where none was made. A press opens that request. */
export function Arrivals(props: { why: Why; onRequest?: (id: number) => void }) {
  const c = () => props.why.came!;
  type Row = Came["objects"][number];
  const rows = () => c().objects;
  // (the store's clock says whole seconds: an object may have come a little before the first request)
  const from = (o: Row) => Math.max(0, o.cameMs);
  const most = computed(() => Math.max(1e-9, ...c().looks, ...rows().flatMap((o) => [o.cameMs, o.askedMs ?? 0])) * 1.02);
  const laid = computed(() => rows().map((o): { length: number; tone: string }[] => {
    const m: Mark = seen({ from: from(o), to: o.askedMs ?? most() }, most());
    return [{ length: m.to - m.from, tone: FATE[o.fate].tone }];
  }));
  const looks = computed(() => [pieces(c().looks.map((x) => ({ ...seen({ from: x, to: x }, most()), tone: "computing" })), "track", 0, most())]);
  const at = signal<number | null>(null);
  const label = () => cameSaid(c());
  const lines = (o: Row) => [t("came.at", { t: moment(from(o)) }), o.askedMs === undefined ? t(`came.${o.fate}`) : t("came.askedAfter", { t: duration(Math.max(0, o.askedMs - o.cameMs)) })];
  return (
    <If when={!textual()} else={<SimpleTable columns={[t("lives.object"), t("came.cameAt"), t("came.wait"), t("came.became")]} end={[1, 2]} rows={[...rows()].sort((a, b) => FATES.indexOf(a.fate) - FATES.indexOf(b.fate)).map((o) => [o.key, duration(from(o)), o.askedMs === undefined ? "" : duration(Math.max(0, o.askedMs - o.cameMs)), t(`came.${o.fate}`)])} />}>
      <BaseButton
        testID="came-press"
        accessibilityLabel={label()}
        disabled={!props.onRequest}
        onPress={() => {
          const i = pressedRow(at(), rows(), (o) => (o.fate === "missed" ? Infinity : 1));
          const o = i === null ? null : rows()[i];
          if (o) props.onRequest?.(o.by ?? o.from);
        }}
        class="items-stretch rounded-(--radius)"
      >
        <Rows testID="came-looks" rows={[c()]} laid={looks()} most={most()} height={rowsHeight(1)} name={() => t("came.look")} tip={() => ({ title: c().folder, lines: [t("came.looks", { n: c().looks.length })] })} label={t("came.looks", { n: c().looks.length })} axis={() => <View />} onHover={() => {}} />
        <Rows testID="came" rows={rows()} laid={laid()} base={from} most={most()} height={thinRowsHeight(rows().length)} tip={(o) => ({ title: o.key, lines: lines(o) })} label={label()} axis={() => <TimeAxis domain={[0, most()]} />} onHover={(i) => at.set(i)} />
      </BaseButton>
    </If>
  );
}

// --- how much of what it took it used ---

type Part = "used" | "left" | "again";
const PART: Record<Part, { tone: string; swatch: string }> = {
  used: { tone: "store", swatch: "bg-chart-1" },
  left: { tone: "waiting", swatch: "bg-chart-4" },
  again: { tone: "computing", swatch: "bg-chart-2" },
};
type TookRow = { name: string; place?: string; all: number; said: (n: number) => string; parts: { as: Part; n: number }[] };
/** The bytes downloaded, then each folder listed: of each, the part of use. */
function took(w: Why): TookRow[] {
  const read = (w.data as DataUsed | undefined)?.read;
  const out: TookRow[] = [];
  if (read && read.bytes > 0) {
    const again = read.parts.filter((x) => x.as === "again").reduce((n, x) => n + x.bytes, 0);
    const left = read.parts.filter((x) => x.as === "left").reduce((n, x) => n + x.bytes, 0);
    out.push({ name: t("took.bytes"), all: read.bytes, said: bytes, parts: [{ as: "used", n: Math.max(0, read.bytes - again - left) }, { as: "left", n: left }, { as: "again", n: again }] });
  }
  for (const f of w.taken?.folders ?? []) {
    const objects = Math.max(f.asked, Math.min(f.objects ?? f.names, f.names));
    out.push({ name: f.folder, place: f.place, all: Math.max(f.names, objects), said: count, parts: [{ as: "used", n: f.asked }, { as: "left", n: objects - f.asked }, { as: "again", n: Math.max(0, f.names - objects) }] });
  }
  return out.filter((r) => r.all > 0);
}
export const hasTaken = (w: Why | null | undefined) => (w?.taken?.folders.length ?? 0) > 0;
export const takenSaid = (x: Taken) => upper(say(x.phrases, x.text));
export const takenLegend = (w: Why): LegendItem[] => (["used", "left", "again"] as const).filter((p) => took(w).some((r) => r.parts.some((x) => x.as === p && x.n > 0))).map((p) => ({ label: t(`took.${p}`), swatch: PART[p].swatch }));
export const takenRows = (w: Why) => ({ columns: ["what", "place", "all", "used", "left", "again"], rows: took(w).map((r) => [r.name, r.place ?? "", r.all, ...r.parts.map((x) => x.n)]) });

/** Of the bytes downloaded and of each folder's names, the part used, the part never asked for, the part taken again:
 * a row each, as shares of its own. A row pressed chooses the line that listed it. */
export function TakenUsed(props: { why: Why; picked: Picked | null; onPick: (p: Picked | null) => void }) {
  const rows = computed(() => took(props.why));
  const lit = (r: TookRow) => !props.picked || (r.place !== undefined && picksPlace(props.picked, r.place, props.why));
  const laid = computed(() => rows().map((r) => r.parts.filter((x) => x.n > 0).map((x) => ({ length: x.n / r.all, tone: lit(r) ? PART[x.as].tone : "around" }))));
  const at = signal<number | null>(null);
  const label = () => takenSaid(props.why.taken!);
  const part = (r: TookRow, x: TookRow["parts"][number]) => `${t(`took.${x.as}`)}: ${r.said(x.n)} (${percent(x.n / r.all)})`;
  return (
    <If when={!textual()} else={<SimpleTable columns={[t("took.what"), t("took.all"), t("took.used"), t("took.left"), t("took.again")]} end={[1, 2, 3, 4]} rows={rows().map((r) => [r.name, r.said(r.all), ...r.parts.map((x) => r.said(x.n))])} />}>
      <BaseButton
        testID="taken-press"
        accessibilityLabel={label()}
        onPress={() => {
          const i = pressedRow(at(), rows(), (r) => (r.place ? r.all : 0));
          const place = i === null ? undefined : rows()[i].place;
          if (place) props.onPick(props.picked && "place" in props.picked && props.picked.place === place ? null : { place });
        }}
        class="items-stretch rounded-(--radius)"
      >
        <Rows testID="taken" rows={rows()} laid={laid()} most={1} height={rowsHeight(rows().length)} name={(r) => (r.place === undefined ? r.name : fileOf(r.name))} tip={(r) => ({ title: r.name, lines: [`${t("took.all")}: ${r.said(r.all)}`, ...r.parts.filter((x) => x.n > 0).map((x) => part(r, x)), ...(r.place ? [r.place] : [])] })} label={label()} axis={() => <PlotAxis tickValues={[0, 0.25, 0.5, 0.75, 1]} format={(v) => percent(v)} labelClass={LABEL.bucket} />} onHover={(i) => at.set(i)} />
      </BaseButton>
    </If>
  );
}
