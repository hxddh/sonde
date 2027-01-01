// A run's time, read in one order — Traffic (when, how many at once, how
// much), Latency (which operations were slow, how long, where the time went),
// Errors (when, what share, what was answered), Where (which prefixes, at
// what cost, on which path) — each chart in the one frame, titled by the
// question it answers; a strip over the board jumps to each group (the one in
// view lit), and a group folds under its heading as the reader left it. A
// stretch picked on the timeline is the pane's
// selection: the charts over time zoom to it, and every other chart is
// reckoned again from the requests that started in it (the bridge's
// `stretch`), saying so. A signal pressed in the run's header brings its
// chart into view.

import { batch, cleanup, computed, effect, type JSX, List, type ListRef, resource, Scroll, type ScrollRef, signal, Text, untracked, View, type ViewRef } from "nsh";
import { t } from "../i18n";
import { bytes, costColumn, count, duration, moment, percent } from "../format";
import { FEW, handful, kindStats, type SignalId, signalsOf } from "../signals";
import { type Range, slicesOf } from "../range";
import type { ChartRows } from "../csv";
import type { Ledger, ProjectBudget, RunChange, RunView, Signals, Split, SplitBy, StatusPick, Stretch } from "../types";
import { Await, Button, DOT, Heading, ICON, Notice, Options, popupMenu, Pressable, Segmented, Title, EMPHASIS, SimpleTable, TEXT, TONE, TRANSITION } from "./kit";
import { isFolded, setFolded } from "./sizes";
import { Icon } from "./icon";
import { diagnosesOf, findingMarks, headOf, runMs, StatusMark } from "./runview";
import { observationText, say } from "../phrases";
import { SPLIT_TONE, hasLineage, lineageLegend, lineageSaid, LineageRows, CallPaths, Expected, expectedRows, expectedSaid, familyOf, hasPaths, movedSteps, pathsSaid, pickedName, StepByStep, stateLegend, stepsSaid, WholeRun, wholeSaid, placeOf, BytesOverTime, Chains, Chart, REASON, began, sizesSaid, throughputSaid, chainsSaid, prefixSaid, timelineSaid, lanesSaid, bytesSaid, groupsSaid, latencySaid, heatLatencySaid, scatterSaid, sizeSaid, spentSaid, distSaid, failuresSaid, errorRateSaid, statusesSaid, costSaid, costTimeSaid, costTimeLegend, CostOverTime, heatSaid, flowsSaid, CostBy, Distribution, ErrorsOverTime, failureLegend, FirstByte, overlaps, timed, Flows, focusOf, HALF, hasTail, Heat, Lanes, LatencyBand, type LegendItem, PrefixUse, requestsOf, RequestScatter, RunShape, shapeSentence, Sizes, Throughput, TimeSpent, ChartNote, LatencyHeat, PLOT, SHAPE, TICK_ROOM, faultMoments, latencyLegend, shapeLegend, ErrorRate, TrialOverClean, trialLegend, bytesLegend, sizesLegend, sliceAt, slotMs, heatLegend, trialSaid, KindsOverTime, kindRates, kindsLegend, kindsSaid, statusRows, hasTimeline, TimeSplit, splitRows, splitSaid, splitLegend, FixSavings, savingRows, savingSaid, Saturation, saturationOf, saturationSaid, saturationLegend, PrefixLatency, prefixLatencySaid, prefixLatencyLegend, failureBurst, type Picked, Layers, operationsSaid, layersSaid, hasLayers, CriticalPath, criticalLegend, criticalSaid, hasCritical, hasRetries, hasUsed, Resources, RetryChains, retriesLegend, retriesSaid, DataFlow, dataLegend, dataSaid, hasData, hasOrder, OrderRounds, orderLegend, orderSaid, PublishOrder, hasPublishing, publishingLegend, publishingSaid, KeyOrigins, hasOrigins, originsLegend, originsSaid, Arrivals, cameLegend, cameSaid, hasCame, hasPremises, hasTaken, hasWindows, PremisesList, premisesSaid, TakenUsed, takenLegend, takenRows, takenSaid, Windows, windowsLegend, windowsSaid, AfterFailures, aftermathLegend, aftermathSaid, hasAftermath, hasOver, overLegend, overSaid, WroteOver, LivesPart, hasHistory, historyLegend, historySaid, usedSaid, OperationKinds, tellingKinds, Growing, growing, growthSaid, growthLegend, atStoreSplit } from "./plots";

/** How far the board scrolls before it is away from its top, and how near the top it is back (points). */
const AWAY = 48;
const BACK = 8;

/** A cent of the run's currency: under it, a run's cost has no shape over time worth a chart. */
const CENT = 0.01;

/** The board's groups, in order: the whole run first, then the four a closer look is in. */
const GROUPS = ["whole", "data", "traffic", "latency", "errors", "where"] as const;
type Group = (typeof GROUPS)[number];

/** A chart of the pane: its group, when it has anything to show, its frame's
 * words and control, and its body. The pane is a list of these drawn by one
 * loop, so no chart has a frame of its own. `wide` takes the board's whole
 * width; the others go two abreast where there is room. */
interface ChartSpec {
  id: string;
  group: Group;
  when: () => boolean;
  wide?: boolean;
  title: () => string;
  /** what it shows, as an answer to its title: computed from what it draws */
  text?: () => string;
  /** how to read it: the frame's info mark */
  how?: () => string;
  action?: () => JSX.Element;
  /** a choice in its title row of what it is of (the by-kind table's dimension) */
  menu?: () => JSX.Element;
  legend?: () => LegendItem[];
  testID?: string;
  /** not drawn over time: reckoned again for the stretch chosen (and its sentence says which stretch) */
  stretched?: boolean;
  /** drawn over time: zoomed to a stretch of two slices or more (and its sentence, of the zoom, says which) */
  zooms?: boolean;
  body: () => JSX.Element;
  /** what it draws, as rows: a CSV of it (each figure in one unit, named in its column) */
  rows?: () => ChartRows;
}

/** A row of the board: a group's heading (its hairline and name), or a line of
 * its charts (a wide one, or two abreast). The board is a
 * list in the pane's scroll, so a chart is built as it comes into view. */
type BoardRow = { key: string; group: Group; index: number } & ({ head: true; /** folded: its charts are not drawn, their number said */ folded: boolean; n: number } | { head: false; charts: ChartSpec[]; under: boolean });

/** What a group's fold is kept as (`sizes.ts`): one fold a group, the same on every run. */
const foldOf = (g: Group) => `board-${g}`;

/** The chart a signal's tile opens. */
const SIGNAL_CHART: Record<SignalId | "premises", string> = { premises: "premises", rate: "timeline", errors: "errors", latency: "latency", bytes: "bytes", inFlight: "lanes" };


/** Every answer the run got, as a table: its status, what S3 (or HTTP)
 * calls it, how many, how many of them a fault scenario's (in the injected
 * tone), and when the first and the last came. Every row is there: past a
 * few the table scrolls, none is left out. */
function Statuses(props: { signals: Signals; /** the answer chosen, and a press on a row: the operations that got it (pressed again, let go) */ selected?: StatusPick | null; onSelect?: (s: StatusPick | null) => void }) {
  // one row a status: a 404 with S3's code and one without (a HEAD's) are one answer
  const all = () => statusRows(props.signals);
  const pickOf = (x: ReturnType<typeof statusRows>[number]): StatusPick => ({ status: x.status, code: x.code ?? null, ...(x.bare ? { bare: true } : {}) });
  const chosen = () => {
    const s = props.selected;
    const i = s ? all().findIndex((x) => x.status === s.status && (x.code ?? null) === (s.code ?? null)) : -1;
    return i < 0 ? null : i;
  };
  const at = (ms: number) => moment(ms);
  const span = (x: Signals["statuses"][number]) => (!props.signals.timed ? "—" : x.count > 1 ? `${at(x.firstMs)} – ${at(x.lastMs)}` : at(x.firstMs));
  const called = (x: Signals["statuses"][number]) => x.code ?? (x.status === null ? t("statuses.noAnswer") : (REASON[x.status] ?? t("statuses.unnamed")));
  const injected = () => all().some((x) => x.injected > 0);
  const columns = () => [t("statuses.status"), t("statuses.code"), t("column.requests"), ...(injected() ? [t("statuses.injectedColumn")] : []), t("statuses.when")];
  const rows = () => all().map((x) => [x.status === null ? "—" : `${x.status}`, called(x), count(x.count), ...(injected() ? [count(x.injected)] : []), span(x)]);
  return (
    <View testID="statuses">
      <SimpleTable
        bare
        columns={columns()}
        rows={rows()}
        max={8}
        end={[2, ...(injected() ? [3] : [])]}
        fill={1}
        selected={chosen()}
        onSelect={props.onSelect ? (i) => props.onSelect!(i === null || i === chosen() || !all()[i] ? null : pickOf(all()[i])) : undefined}
        drawn={[0, ...(injected() ? [3] : [])]}
        cell={(c) =>
          c.column === 0 ? (
            <StatusMark status={c.text === "—" ? null : Number(c.text)} code={c.cells[1] === (REASON[Number(c.text)] ?? t("statuses.unnamed")) ? null : c.cells[1]} />
          ) : injected() && c.column === 3 && c.text !== count(0) ? (
            // answers that were sonde's own, not the store's: marked by their tone's dot
            <View class="flex-1 flex-row items-center justify-end gap-1">
              <View class={`${DOT} ${TONE.injected.dot}`} />
              <Text class={`tabular-nums ${TEXT.small}`}>{c.text}</Text>
            </View>
          ) : undefined
        }
      />
    </View>
  );
}

/** A group of requests as the by-kind table reads it: a kind of request (or
 * a prefix, a size, a line of the program… where Group by splits by those). */
export interface GroupRow {
  name: string;
  requests: number;
  errorShare: number;
  p50Ms: number | null;
  p95Ms: number | null;
  p99Ms: number | null;
  /** Fewer than `FEW` requests: its percentiles are one of a handful, not a tail (`~`). */
  few: boolean;
  /** Its share of the program's waiting, and what its requests cost. */
  waitingShare: number | null;
  cost: number | null;
}

/** The one table of groups of requests: by kind of request on the Time pane
 * and under Group by alike — how many, what share failed, the median, p95 and
 * p99 (a percentile of fewer than `FEW` requests marked `~`), the share of the
 * waiting and the cost (its unit once, in its title). Sortable by a press on
 * a title; the last columns go first where it is narrow; with `onSelect` a
 * row is chosen (and pressed again, let go). */
export function GroupTable(props: { rows: GroupRow[]; title: string; currency: string; max?: number; selected?: string | null; onSelect?: (name: string | null) => void; testID?: string }) {
  const pc = (o: GroupRow, v: number | null) => (v == null ? "—" : `${o.few ? "~" : ""}${duration(v)}`);
  const costs = () => costColumn(props.rows.map((o) => o.cost ?? Number.NaN), props.currency);
  const hasWaiting = () => props.rows.some((o) => o.waitingShare != null);
  const hasCost = () => props.rows.some((o) => o.cost != null);
  // a column with nothing to say is left out: errors where none failed, a percentile no group has
  const hasErrors = () => props.rows.some((o) => o.requests > 0 && o.errorShare > 0);
  const pcs = () => (["p50Ms", "p95Ms", "p99Ms"] as const).filter((k) => props.rows.some((o) => o[k] != null));
  const PC_TITLE = { p50Ms: () => t("byOp.p50"), p95Ms: () => "p95", p99Ms: () => "p99" };
  const columns = () => [props.title, t("column.requests"), ...(hasErrors() ? [t("byOp.errors")] : []), ...pcs().map((k) => PC_TITLE[k]()), ...(hasWaiting() ? [t("column.waiting")] : []), ...(hasCost() ? [t("column.costIn", { unit: costs().unit })] : [])];
  const rows = () =>
    props.rows.map((o, i) => [
      o.name,
      count(o.requests),
      ...(hasErrors() ? [o.requests ? percent(o.errorShare) : "—"] : []),
      ...pcs().map((k) => pc(o, o[k])),
      ...(hasWaiting() ? [o.waitingShare == null ? "—" : percent(o.waitingShare)] : []),
      ...(hasCost() ? [costs().figures[i]] : []),
    ]);
  const at = () => (props.selected == null ? null : props.rows.findIndex((o) => o.name === props.selected));
  return (
    <View class="gap-2">
      <SimpleTable
        bare
        testID={props.testID}
        label={props.title}
        columns={columns()}
        rows={rows()}
        max={props.max ?? 8}
        end={columns().map((_, c) => c).slice(1)}
        fill={0}
        ranked={2}
        selected={at()}
        onSelect={props.onSelect ? (i) => props.onSelect!(i === null ? null : (props.rows[i]?.name ?? null)) : undefined}
        // a share that failed: its dot in the failure's tone, the figure read as every other
        drawn={hasErrors() ? [2] : []}
        cell={(c) =>
          hasErrors() && c.column === 2 && c.text !== "0%" && c.text !== "—" ? (
            <View class="flex-1 flex-row items-center justify-end gap-1">
              <View class={`${DOT} ${TONE.fail.dot}`} />
              <Text class={`tabular-nums ${TEXT.small}`}>{c.text}</Text>
            </View>
          ) : undefined
        }
      />
      <If when={props.rows.some((o) => o.few)}>
        <ChartNote testID={props.testID ? `${props.testID}-few` : undefined}>{t("byOp.few", { n: FEW })}</ChartNote>
      </If>
    </View>
  );
}

/** Who in the program sent what (crates/analysis/src/depth.rs's ledger): each line of the program (an imported
 * log's requester) with its requests, bytes each way, its time (attributed: a moment with eight in flight, an eighth
 * each's), errors, cost and the findings that name it. */
export function LedgerTable(props: { ledger: Ledger; currency: string; onSelect?: (place: string | null) => void }) {
  const costs = () => costColumn(props.ledger.callers.map((c) => c.cost), props.currency);
  const priced = () => props.ledger.callers.some((c) => c.cost > 0);
  const way = (up: number, down: number) => [up ? `↑ ${bytes(up)}` : "", down ? `↓ ${bytes(down)}` : ""].filter(Boolean).join(" ") || "—";
  // a column with nothing to say is left out: errors where none failed, findings where none names a line
  const erred = () => props.ledger.callers.some((c) => c.errors > 0);
  const found = () => props.ledger.callers.some((c) => c.findings > 0);
  const columns = () => [props.ledger.requesters ? t("requests.requester") : t("split.by.caller"), t("column.requests"), t("ledger.bytes"), t("ledger.time"), ...(erred() ? [t("byOp.errors")] : []), ...(priced() ? [t("column.costIn", { unit: costs().unit })] : []), ...(found() ? [t("ledger.findings")] : [])];
  const rows = () => props.ledger.callers.map((c, i) => [c.place, count(c.requests), way(c.bytesUp, c.bytesDown), duration(c.waitedMs), ...(erred() ? [c.errors ? count(c.errors) : "—"] : []), ...(priced() ? [costs().figures[i]] : []), ...(found() ? [c.findings ? count(c.findings) : "—"] : [])]);
  return (
    <SimpleTable
      bare
      testID="ledger"
      label={t("ledger.title")}
      columns={columns()}
      rows={rows()}
      max={8}
      end={columns().map((_, c) => c).slice(1)}
      fill={0}
      ranked={3}
      onSelect={props.onSelect ? (i) => props.onSelect!(i === null ? null : (props.ledger.callers[i]?.place ?? null)) : undefined}
    />
  );
}

/** A split's groups as the table's rows. */
export const groupRows = (s: Split): GroupRow[] =>
  s.rows.map((r) => ({
    name: r.other ? t("split.other") : r.key || "—",
    requests: r.requests,
    errorShare: r.errorShare,
    p50Ms: r.p50Ms,
    p95Ms: r.p95Ms,
    p99Ms: r.p99Ms,
    few: r.requests < FEW,
    waitingShare: r.share,
    cost: r.cost,
  }));

/** What Group by splits the requests by, in the one place it is: the by-kind table's title. */
const GROUP_BY = ["kind", "prefix", "caller", "size", "key"] as const satisfies readonly SplitBy[];
type GroupBy = (typeof GROUP_BY)[number];

/** The by-kind table's dimension, in its title row: the one shown, a press opens the others. */
function GroupMenu(props: { by: GroupBy; onBy: (by: GroupBy) => void }) {
  let head: ViewRef | undefined;
  const items = () => GROUP_BY.map((g) => ({ label: t(`split.by.${g}`), checked: props.by === g, onSelect: () => props.onBy(g) }));
  return (
    <Pressable ref={(r) => (head = r)} label={`${t("split.groupBy")}: ${t(`split.by.${props.by}`)}`} tip={t("split.groupBy")} hasPopup onPress={() => void popupMenu(items(), head)} testID="group-by">
      <View class="flex-row items-center gap-1">
        <Text class={`${TEXT.meta} line-clamp-1`}>{t(`split.by.${props.by}`)}</Text>
        <Icon name="chevron-down" size={ICON.small} tint="muted-foreground" />
      </View>
    </Pressable>
  );
}

/** The run by kind of request, as a reader of dashboards expects it first:
 * Rust's figures for each kind, and from where the time went, each kind's
 * share of the waiting and its cost. */
function ByKind(props: { view: Pick<RunView, "summary" | "profile">; selected?: string | null; onSelect?: (kind: string | null) => void }) {
  const rows = (): GroupRow[] => {
    const groups = props.view.profile.groups;
    const known = overlaps(props.view.profile);
    return kindStats(props.view).map((o) => {
      const mine = groups.filter((g) => g.kind === o.kind);
      return {
        name: o.kind,
        requests: o.count,
        errorShare: o.errorShare,
        p50Ms: o.p50Ms,
        p95Ms: o.p95Ms,
        p99Ms: o.p99Ms,
        few: o.few,
        waitingShare: known && mine.length ? mine.reduce((n, g) => n + g.share, 0) : null,
        cost: mine.length ? mine.reduce((n, g) => n + g.cost, 0) : null,
      };
    });
  };
  return <GroupTable testID="by-operation" rows={rows()} title={t("column.kind")} currency={props.view.profile.cost.currency} selected={props.selected} onSelect={props.onSelect} />;
}

/** A bucket of the latency's histogram chosen, in words: what narrows the operations to it ("took 20 ms – 50 ms"). */
export const latencyWords = (b: [number, number | null]) => (b[1] === null ? t("runs.tookOver", { a: duration(b[0]) }) : t("runs.tookBetween", { a: duration(b[0]), b: duration(b[1]) }));

/** A caller chosen, in words: the line of the program it names ("From etl/load.py:212 read"), or an imported log's
 * requester ("Sent by arn:aws:iam::…"). What the one chip says while it narrows the operations. */
export const callerWords = (place: string, requester: boolean) => t(requester ? "runs.requester" : "runs.caller", { place });

/** How a split by caller calls the requests that named no caller begins (`split.rs`): `(not named)`, or with the program that sent them. */
const NOT_NAMED = "(not named";
/** The caller a row of a split by caller names, when it names one: not the rest folded together, nor the requests
 * that named none (Rust's "(not named)"). */
export const callerOfRow = (s: Split, name: string | null): string | null => {
  if (s.by !== "caller" || name === null) return null;
  const row = s.rows.find((r) => !r.other && (r.key || "—") === name);
  return row && row.key && !row.key.startsWith(NOT_NAMED) ? row.key : null;
};

/** An answer chosen, in words: its status (or none) and S3's code. */
export const statusWords = (s: StatusPick) => [s.status === null ? t("statuses.noAnswer") : `${s.status}`, s.code].filter(Boolean).join(" ");

/** The Time pane of a run. */
export function TimePane(props: { /** an answer, a latency bucket, a prefix chosen (the operations narrowed to them), and a press on its row or bar: the operations it holds (pressed again, let go) */ status?: StatusPick | null; onStatus?: (s: StatusPick | null) => void; latency?: [number, number | null] | null; onLatency?: (b: [number, number | null] | null) => void; prefix?: string | null; onPrefix?: (p: string | null) => void; /** a split of the requests by a dimension (the app's bridge): with it, the by-kind table's title chooses what it is by */ splitOf?: (by: SplitBy) => Promise<Split>; /** the kind of request chosen (the operations narrowed to it), and a press on a kind's row: the operations of that kind */ kind?: string | null; onKind?: (kind: string | null) => void; view: RunView; onRequest?: (id: number) => void; /** a failure bar pressed: the operations that failed in its slice (from, to: ms from the run's start) */ onFailures?: (ms: [number, number]) => void; /** a stretch to open over (a link's), in ms from the run's start */ range?: Range | null; /** the stretch shown changed (null: the whole run): for a link to keep it */ onRange?: (r: Range | null) => void; /** the stretch chosen, as slices, when it is the run's one selection of time (the Operations strip's too); with `onStretch` the pane follows it and says its picks there */ stretch?: [number, number] | null; onStretch?: (s: [number, number] | null) => void; /** the program's budget in its project's sonde.toml: drawn as a line on the charts it is about */ budget?: ProjectBudget | null; /** a signal pressed in the header: its chart comes into view (`n` tells one press from the next) */ reveal?: { id: SignalId | "premises"; n: number } | null; /** a trial's run: the clean run it is judged against, when that run is still there */ clean?: RunView | null; /** the run against its program's run before it: the two step by step */ change?: RunChange | null; /** the program's run before this one, when it is read: its median over this one's (before → after) */ before?: RunView | null; /** the requests that started in a stretch, reckoned as a run (the app's bridge; a shared page has none, and says its charts not over time are of the whole run) */ stretchOf?: (fromMs: number, toMs: number) => Promise<Stretch>; /** the run is still recorded: a chart once shown keeps its place until it ends, so the board does not jump as the run grows */ live?: boolean; /** Group by caller: a row pressed, that caller's operations */ onCaller?: (place: string) => void; /** a saving's bar pressed: its finding (by its place in the plan), in the inspector */ onFinding?: (index: number) => void; /** the board scrolled away from its top (true) or back to it: what holds the pane may fold its header */ onAway?: (away: boolean) => void; /** the room a fold of that header gives the board, at most (its height open) */ foldRoom?: number }) {
  const p = () => props.view.profile;
  // the four signals, as Rust counted them (an older share: what its profile holds of them)
  const sig = () => signalsOf(props.view)!;
  // the stretch of the run chosen: the run's one selection of time (the Operations strip
  // picks one slice of it, the timeline here two presses), or this pane's own on a shared page
  const own = signal<[number, number] | null>(null);
  const stretch = () => (props.onStretch ? (props.stretch ?? null) : own());
  const setStretch = (z: [number, number] | null) => (props.onStretch ? props.onStretch(z) : own.set(z));
  // the charts over time zoom to a stretch of two slices or more (one slice is no shape over time:
  // they would have nothing to draw, and mark it instead); every other chart is reckoned over any
  const zoom = () => {
    const z = stretch();
    return z && z[1] > z[0] ? z : null;
  };
  const one = () => {
    const z = stretch();
    return z && z[1] === z[0] ? z[0] : null;
  };
  const zoomFrom = signal<number | null>(null);
  const pick = (i: number | null) => {
    // pressing the first slice again lets it go: a stretch picked here is two slices at least
    if (i === null) return zoomFrom.set(null);
    const from = zoomFrom();
    if (from === i) return zoomFrom.set(null);
    if (from === null) return zoomFrom.set(i);
    const [a, b] = [Math.min(from, i), Math.max(from, i)];
    batch(() => {
      // a stretch where no request began would dim every chart for nothing: it does not become the stretch
      if (began(p(), a, b)) setStretch([a, b]);
      zoomFrom.set(null);
    });
  };
  const msOf = (z: [number, number] | null): [number, number] | null => (z ? [z[0] * p().binMs, (z[1] + 1) * p().binMs] : null);
  const zoomMs = () => msOf(zoom());
  const stretchMs = () => msOf(stretch());
  // a link's stretch, as this run's slices; and the stretch shown, told as it changes
  untracked(() => {
    const r = props.range ? slicesOf(props.range, p().binMs, p().rate.length) : null;
    if (r) setStretch(r);
  });
  effect(() => {
    const r = stretchMs();
    untracked(() => props.onRange?.(r));
  });
  // the selection: the requests that started in the stretch chosen, reckoned again for the charts not over time
  // (each reckoning tagged with its stretch: while the next is under way, the last one's figures are not
  // shown under the new stretch's name)
  const held = resource(
    () => (props.stretchOf ? stretchMs() : null),
    async (r) => ({ at: r, of: await props.stretchOf!(r[0], r[1]) }),
  );
  const sel = (): Stretch | null => {
    const z = stretchMs();
    const h = held.error() ? null : held();
    return z && h && h.at[0] === z[0] && h.at[1] === z[1] ? h.of : null;
  };
  /** what the charts not over time read: the stretch's requests, or the run's */
  const pa = () => (sel() ? { ...sel()!.profile, wholeSeconds: p().wholeSeconds } : p());
  const sa = () => sel()?.signals ?? sig();
  const va = () => (sel() ? { summary: sel()!.summary, profile: sel()!.profile } : props.view);
  /** a chart reckoned for the stretch says which; a shared page, which reckons none, says it is of the whole run */
  const ofStretch = () => {
    const z = stretchMs();
    if (!z) return "";
    return props.stretchOf ? t("time.ofStretch", { a: moment(z[0]), b: moment(z[1]) }) : t("time.ofWhole");
  };
  const noneHeld = () => (sel() && sel()!.summary.requests === 0 ? t("plots.noneInStretch") : null);
  // the charts over time, zoomed: the stretch's own profile and signals, its slices its own (finer: real detail, not
  // the run's few wide slices), once reckoned; until then, and on a shared page (which reckons none), the
  // run's slices over the stretch
  const fine = () => (zoom() && sel() && sel()!.summary.requests > 0 ? sel() : null);
  // (a stretch's own is reckoned of its requests: what the log is, and which folder slowed, is the run's)
  const zp = () => (fine() ? { ...fine()!.profile, clockFrom: p().clockFrom, wholeSeconds: p().wholeSeconds, slowed: p().slowed } : p());
  const zs = () => fine()?.signals ?? sig();
  /** the zoom, as slices of what the charts over time draw: none once they draw the stretch's own */
  const zr = () => (fine() ? null : zoom());
  /** a slice of what the timeline draws, as the run's (a stretch is picked in the run's slices) */
  const toRun = (i: number) => (fine() ? Math.min(p().rate.length - 1, sliceAt(p(), zp().rate[i]?.tMs ?? 0)) : i);
  const fromRun = (i: number | null) => (i === null || !fine() ? i : sliceAt(zp(), slotMs(p(), i)));
  // Group by, in one place: the by-kind table's title chooses what it is by (kind of request, the default); by any
  // other, the run's whole split where the groups are reckoned (the app's bridge; a shared page has kind alone)
  const by = signal<GroupBy>("kind");
  const grouped = () => (by() !== "kind" && props.splitOf ? by() : null);
  const split = resource(
    () => grouped(),
    (b) => props.splitOf!(b),
  );
  // when sonde answered in the store's place (a trial's run), on the timeline itself
  const faults = () => faultMoments(p(), props.view.injected);
  // the program's run before, over time (a run with no times has no median over time to lay this one's on)
  const before = () => (props.before && props.before.path !== props.view.path && timed(props.before.profile) ? props.before.profile : null);
  // the failures' burst the Errors sentence names (of the stretch shown, as it does): marked on the timeline too
  const burst = () => {
    const b = failureBurst(zs(), zr());
    return b ? { fromMs: slotMs(zs(), b.from), toMs: slotMs(zs(), b.to + 1), n: b.n } : null;
  };
  // a run of a moment has no shape over time to show
  const shaped = () => hasTimeline(p());
  // a live run's slices change length as it grows: a stretch picked would cover another time
  let binMs: number | undefined;
  effect(() => {
    const b = p().binMs;
    if (binMs !== undefined && b !== binMs) untracked(() => batch(() => (setStretch(null), zoomFrom.set(null))));
    binMs = b;
  });
  // the moment the pointer rests on in one chart, marked in the others: this pane's own
  const focus = focusOf();
  // above what a run keeps of its requests, a chart of single requests is of a sample: said
  const sampled = () => (zp().samples.length < requestsOf(zp()) ? ` · ${t("plots.sampled", { n: count(zp().samples.length), of: count(requestsOf(zp())) })}` : "");
  const overTime = () => timed(p()) && shaped();
  // a handful of requests: totals, never a rate or a percentile over time (each chart returns as the run grows)
  const few = () => handful(sig());
  // whether two requests ever ran at once (the stretch shown's)
  const overlapped = () => zp().peakInFlight > 1;
  // what the run spent: its requests and its bytes out (what it left stored is money a month, not spent)
  const runCost = () => p().rate.reduce((n, b) => n + (b.requestsCost ?? 0) + (b.transferCost ?? 0), 0);
  // what the run's time was spent on, and its slowest requests' (of the whole run: not reckoned for a stretch)
  const spentRows = computed(() => splitRows(props.view.limit, props.view.tail));
  // the run as it was and on a store as far as S3 is, its time split in two
  const atStoreRows = computed(() => atStoreSplit(props.view));
  // the layer chosen: a line of the program, or a kind of operation
  const layer = signal<Picked | null>(null);
  // (a line that sent requests: its operations are there to be listed)
  const lineChosen = () => {
    const w = props.view.why;
    const place = placeOf(layer(), w);
    const at = place === null ? -1 : (w?.timeline?.lines.indexOf(place) ?? -1);
    return at >= 0 && w!.timeline!.cells.some((c) => c[1] === at) ? place : null;
  };
  // what fixing each diagnosis saves, numbered as the plan numbers them
  const saving = computed(() => {
    const v = props.view;
    const ds = diagnosesOf(v).map((d, i) => {
      const o = headOf(v, d);
      return { index: i, name: `${count(i + 1)}. ${o ? observationText(o) : d.id}`, savesMs: d.savesMs ?? o?.savesMs, savesCost: d.savesCost ?? o?.savesCost, savesRequests: d.savesRequests ?? o?.savesRequests, simulated: d.simulated };
    });
    const w = v.whatIf;
    const all = w ? { ms: w.waitingMs ? w.waitingMs[0] - w.waitingMs[1] + (w.workMs ?? 0) : undefined, cost: w.cost[0] - w.cost[1], requests: w.requests[0] - w.requests[1], simulated: w.simulated } : null;
    return savingRows(ds, runMs(v), timed(p()), p().cost.currency, all);
  });
  const problemName = (id: string) => {
    const at = diagnosesOf(props.view).findIndex((d) => d.id === id);
    const o = at < 0 ? null : headOf(props.view, diagnosesOf(props.view)[at]);
    return o ? `${count(at + 1)}. ${observationText(o)}` : t("layers.problem");
  };
  // the run less what each change saves, where its times are known
  const expected = computed(() => {
    if (saving().measure !== "ms") return [];
    const all = saving().rows.find((r) => r.all);
    return expectedRows(runMs(props.view), saving().rows.filter((r) => !r.all).map((r) => ({ name: r.name, ms: r.value, low: r.low, high: r.high, index: r.index })), null, all);
  });
  // what more at once bought, slice by slice (bytes where moving bodies limits the run)
  const saturation = computed(() => saturationOf(zp(), props.view.limit?.kind === "transfer"));
  // the busiest kinds over time, reckoned once a stretch (their card's rule, sentence, rows and body read it)
  const kindsRun = computed(() => kindRates(p()));
  const kindsShown = computed(() => kindRates(zp(), zoomMs()));
  const failed = () => sig().errors.count + sig().errors.retriesTotal > 0;
  // the budget's lines, and how far the run is from each (a share of the run's requests for its errors)
  const errorBudget = () => (props.budget?.maxErrors != null && sig().rate.requests > 0 ? props.budget.maxErrors / sig().rate.requests : null);
  const BUDGET_SAID = { errors: ["budget.errors", "budget.errors.over"] } as const;
  const budgetSaid = (what: keyof typeof BUDGET_SAID, over: boolean, vars: Record<string, string>) => ` ${t(BUDGET_SAID[what][over ? 1 : 0], vars)}`;
  const charts: ChartSpec[] = [
    // --- the whole run: what its time went to, everything it did at once, what called what, what moved, what is next
    {
      id: "whole",
      group: "whole",
      wide: true,
      testID: "whole-chart",
      when: () => !!props.view.why?.whole?.strip.length,
      title: () => t("whole.title"),
      text: () => wholeSaid(props.view.why!.whole!),
      how: () => t("whole.hint"),
      legend: () => stateLegend(props.view.why!.whole!.states.map(familyOf)),
      rows: () => ({ columns: ["state", "ms", "share"], rows: props.view.why!.whole!.parts.map((x) => [x.state, x.ms, x.share]) }),
      body: () => <WholeRun why={props.view.why!} picked={layer()} onPick={(x) => layer.set(x)} focus={focus} />,
    },
    {
      // the program's lines, its operations, its requests and its processor over one time: what it was doing when
      id: "layers",
      group: "whole",
      wide: true,
      zooms: true,
      testID: "layers-chart",
      when: () => overTime() && hasLayers(props.view.why),
      title: () => t("layers.title"),
      text: () => layersSaid(props.view.why!, layer()),
      how: () => t("layers.hint"),
      action: () => (
        <If when={lineChosen() && props.onCaller}>
          <Button small variant="outline" icon="list-filter" label={t("layers.operations")} onPress={() => props.onCaller!(lineChosen()!)} testID="layers-operations" />
        </If>
      ),
      body: () => <Layers why={props.view.why!} picked={layer()} onPick={(x) => layer.set(x)} domainMs={zoomMs()} focus={focus} problemName={problemName} />,
    },
    {
      // of all its requests, those that decided how long it took, over its time
      id: "critical",
      group: "whole",
      wide: true,
      testID: "critical-chart",
      when: () => hasCritical(props.view.why),
      title: () => t("critical.title"),
      text: () => criticalSaid(props.view.why!.critical!) + (stretch() ? ` · ${t("time.ofWhole")}` : ""),
      how: () => t("critical.hint"),
      legend: () => criticalLegend(props.view.why!.critical!),
      rows: () => ({ columns: ["kind", "on", "place", "requests", "ms", "share", "own_ms"], rows: props.view.why!.critical!.groups.map((g) => [g.kind, g.on, g.place ?? "", g.requests, g.ms, g.share, g.ownMs]) }),
      body: () => <CriticalPath why={props.view.why!} picked={layer()} onPick={(x) => layer.set(x)} focus={focus} />,
    },
    {
      // of the requests one after another, what could go at once and what had to wait
      id: "order",
      group: "whole",
      wide: true,
      testID: "order-chart",
      when: () => hasOrder(props.view.why),
      title: () => t("order.title"),
      text: () => orderSaid(props.view.why!.order!) + (stretch() ? ` · ${t("time.ofWhole")}` : ""),
      how: () => t("order.hint"),
      legend: () => orderLegend(props.view.why!.order!),
      rows: () => ({ columns: ["kind", "on", "place", "requests", "now_ms", "at_once_ms", "rounds", "waiting"], rows: props.view.why!.order!.loops.map((l) => [l.kind, l.on, l.place ?? "", l.requests, l.nowMs, l.atOnceMs, l.rounds.length + (l.moreRounds ?? 0), l.waits.reduce((n, w) => n + w.requests, 0)]) }),
      body: () => <OrderRounds why={props.view.why!} picked={layer()} onPick={(x) => layer.set(x)} />,
    },
    {
      // what gave it the keys it asked for: what had to wait, and what could go at once
      id: "origins",
      group: "whole",
      wide: true,
      testID: "origins-chart",
      when: () => hasOrigins(props.view.why),
      title: () => t("origins.title"),
      text: () => originsSaid(props.view.why!.origins!) + (stretch() ? ` · ${t("time.ofWhole")}` : ""),
      how: () => t("origins.hint"),
      legend: () => originsLegend(props.view.why!.origins!),
      rows: () => ({ columns: ["kind", "on", "place", "requests", "how", "from", "hop", "at_once", "could", "from_ms", "to_ms"], rows: props.view.why!.origins!.steps.map((s) => [s.kind, s.on, s.place ?? "", s.requests, s.how, s.from === undefined ? "" : `${props.view.why!.origins!.steps[s.from].kind} ${props.view.why!.origins!.steps[s.from].on}`, s.hop, s.atOnce, s.could ?? "", s.spans[0].fromMs, s.spans[s.spans.length - 1].toMs]) }),
      body: () => <KeyOrigins why={props.view.why!} picked={layer()} onPick={(x) => layer.set(x)} />,
    },
    {
      // what called what, down to the lines that sent the requests
      id: "paths",
      group: "whole",
      wide: true,
      testID: "paths-chart",
      when: () => hasPaths(props.view.why),
      title: () => t("paths.title"),
      text: () => pathsSaid(props.view.why!.paths!) + (stretch() ? ` · ${t("time.ofWhole")}` : ""),
      how: () => t("paths.hint"),
      rows: () => ({ columns: ["place", "caller", "requests", "failed", "bytes", "cost", "store_ms", "own_ms"], rows: props.view.why!.paths!.nodes.map((n) => [n.place, props.view.why!.paths!.nodes[n.parent]?.place ?? "", n.requests, n.failed, n.bytes, n.cost, n.storeMs, n.ownMs]) }),
      body: () => <CallPaths why={props.view.why!} currency={p().cost.currency} picked={layer()} onPick={(x) => layer.set(x)} />,
    },
    {
      // the run before and this one, step by step
      id: "steps",
      group: "whole",
      wide: true,
      testID: "steps-chart",
      when: () => movedSteps(props.change?.steps).length > 0,
      title: () => t("steps.title"),
      text: () => stepsSaid(props.change!.steps!),
      how: () => t("steps.hint"),
      body: () => <StepByStep steps={props.change!.steps!} />,
    },
    {
      // the run less what each change saves
      id: "expected",
      group: "whole",
      wide: true,
      testID: "expected-chart",
      when: () => expected().length > 0,
      title: () => t("expected.title"),
      text: () => expectedSaid(expected()),
      how: () => t("expected.hint"),
      body: () => <Expected rows={expected()} onOpen={props.onFinding} />,
    },
    // --- the data: what the run takes for granted of it, what came, what of it was used, what was written and moved
    {
      // what must hold for the run to have been right, each with what breaks it and how to make sure of it
      id: "premises",
      group: "data",
      wide: true,
      testID: "premises-chart",
      when: () => hasPremises(props.view.why),
      title: () => t("premises.title"),
      text: () => premisesSaid(props.view.why!.premises!) + (stretch() ? ` · ${t("time.ofWhole")}` : ""),
      how: () => [t("premises.hint"), hasWindows(props.view.why) ? t("windows.hint") : ""].filter(Boolean).join(" "),
      rows: () => ({ columns: ["kind", "times", "keys", "key", "looked", "acted", "at", "half_ms", "most_ms", "trial"], rows: props.view.why!.premises!.premises.map((x) => [x.kind, x.times, x.keys, x.key, x.looked ?? "", x.acted ?? "", x.at, x.windowMs?.[0] ?? "", x.windowMs?.[1] ?? "", x.trial ?? ""]) }),
      legend: () => (hasWindows(props.view.why) ? windowsLegend(props.view.why!.premises!) : []),
      // the list, then how long each of them had to hold, look by look
      body: () => (
        <View class="gap-3">
          <PremisesList why={props.view.why!} picked={layer()} onPick={(x) => layer.set(x)} />
          <If when={hasWindows(props.view.why)}>
            <View testID="windows-part" class="gap-2">
              <Heading>{t("windows.title")}</Heading>
              <Text class={TEXT.note}>{windowsSaid(props.view.why!.premises!)}</Text>
              <Windows why={props.view.why!} onRequest={props.onRequest} />
            </View>
          </If>
        </View>
      ),
    },
    {
      // each output, what it was made of, and whether that still stood when it was written
      id: "lineage",
      group: "data",
      wide: true,
      testID: "lineage-chart",
      when: () => hasLineage(props.view.why),
      title: () => t("lineage.title"),
      text: () => lineageSaid(props.view.why!.lineage!) + (stretch() ? ` · ${t("time.ofWhole")}` : ""),
      how: () => t("lineage.hint"),
      legend: () => lineageLegend(props.view.why!.lineage!),
      rows: () => ({ columns: ["output", "input", "version", "read_ms", "stale_ms", "wrote_ms", "to_ms", "fate"], rows: props.view.why!.lineage!.outputs.flatMap((o) => o.inputs.map((i) => [o.key, i.key, i.version, i.readMs, i.staleMs ?? "", o.wroteMs, o.toMs ?? "", o.fate])) }),
      body: () => <LineageRows why={props.view.why!} picked={layer()} onPick={(x) => layer.set(x)} />,
    },
    {
      // what came to a folder it lists, and when each was asked for: those never are in red
      id: "came",
      group: "data",
      wide: true,
      testID: "came-chart",
      when: () => hasCame(props.view.why),
      title: () => t("came.title"),
      text: () => cameSaid(props.view.why!.came!) + (stretch() ? ` · ${t("time.ofWhole")}` : ""),
      how: () => t("came.hint"),
      legend: () => cameLegend(props.view.why!.came!),
      rows: () => ({ columns: ["key", "came_ms", "asked_ms", "fate", "from", "by"], rows: props.view.why!.came!.objects.map((o) => [o.key, o.cameMs, o.askedMs ?? "", o.fate, o.from, o.by ?? ""]) }),
      body: () => <Arrivals why={props.view.why!} onRequest={props.onRequest} />,
    },
    {
      // of the bytes downloaded and the names listed, the part used
      id: "taken",
      group: "data",
      wide: true,
      testID: "taken-chart",
      when: () => hasTaken(props.view.why),
      title: () => t("took.title"),
      text: () => takenSaid(props.view.why!.taken!) + (stretch() ? ` · ${t("time.ofWhole")}` : ""),
      how: () => t("took.hint"),
      legend: () => takenLegend(props.view.why!),
      rows: () => takenRows(props.view.why!),
      body: () => <TakenUsed why={props.view.why!} picked={layer()} onPick={(x) => layer.set(x)} />,
    },
    {
      // what became of the bytes, and their way from folder through line to folder
      id: "data",
      group: "data",
      wide: true,
      testID: "data-chart",
      when: () => hasData(props.view.why),
      title: () => t("data.title"),
      text: () => dataSaid(props.view.why!.data!) + (stretch() ? ` · ${t("time.ofWhole")}` : ""),
      how: () => t("data.hint"),
      legend: () => dataLegend(props.view.why!.data!),
      rows: () => ({ columns: ["op", "folder", "place", "as", "bytes", "requests"], rows: props.view.why!.data!.ways.map((w) => [w.op, w.folder ?? "", w.place ?? "", w.as, w.bytes, w.requests]) }),
      body: () => <DataFlow why={props.view.why!} picked={layer()} onPick={(x) => layer.set(x)} />,
    },
    {
      // what it wrote, marked and deleted, and when a crash would leave what it should not
      id: "publishing",
      group: "data",
      wide: true,
      testID: "publishing-chart",
      when: () => hasPublishing(props.view.why),
      title: () => t("publish.title"),
      text: () => publishingSaid(props.view.why!.publishing!) + (stretch() ? ` · ${t("time.ofWhole")}` : ""),
      how: () => t("publish.hint"),
      legend: () => publishingLegend(props.view.why!.publishing!),
      rows: () => ({ columns: ["does", "on", "place", "requests", "from_ms", "to_ms"], rows: [...(props.view.why!.publishing!.tables ?? []).flatMap((x) => x.versions.map((v) => [v.held ? "commit" : "commit:free", `${x.name}@${v.version ?? ""}`, "", v.n, v.fromMs, v.toMs])), ...props.view.why!.publishing!.steps.map((s) => [s.does, s.on, s.place ?? "", s.requests, s.spans[0].fromMs, s.spans[s.spans.length - 1].toMs]), ...props.view.why!.publishing!.gaps.map((g) => [`risk:${g.as}`, "", "", g.objects, g.fromMs, g.toMs])] }),
      body: () => <PublishOrder why={props.view.why!} picked={layer()} onPick={(x) => layer.set(x)} />,
    },
    {
      // the lines whose writes were replaced, and the lines whose writes took their place
      id: "over",
      group: "data",
      wide: true,
      testID: "over-chart",
      when: () => hasOver(props.view.why) || hasHistory(props.view.why),
      title: () => t("over.title"),
      text: () => (hasOver(props.view.why) ? overSaid(props.view.why!.over!) : historySaid(props.view.why!.history!)) + (stretch() ? ` · ${t("time.ofWhole")}` : ""),
      how: () => [t("over.hint"), hasHistory(props.view.why) ? t("lives.hint") : ""].filter(Boolean).join(" "),
      legend: () => (hasOver(props.view.why) ? overLegend(props.view.why!.over!) : historyLegend(props.view.why!.history!)),
      rows: () => ({ columns: ["first", "then", "on", "was", "writes", "at_once", "key"], rows: (props.view.why!.over?.groups ?? []).map((g) => [g.first ?? "", g.then ?? "", g.on, g.was, g.writes, g.atOnce ?? 0, g.key]) }),
      // by the lines that wrote, then a few of the objects, version by version
      body: () => (
        <View class="gap-3">
          <If when={hasOver(props.view.why)}>
            <WroteOver why={props.view.why!} picked={layer()} onPick={(x) => layer.set(x)} />
          </If>
          <LivesPart why={props.view.why!} picked={layer()} onPick={(x) => layer.set(x)} />
        </View>
      ),
    },
    // --- traffic: when, how many at once, how much
    {
      // a trial's run: the run itself over the clean run it is judged against, the faults' moments marked
      id: "trial",
      group: "traffic",
      wide: true,
      zooms: true,
      when: () => overTime() && !!props.clean && timed(props.clean.profile) && props.clean.profile.rate.length > 2,
      title: () => t("trialOver.title"),
      text: () => trialSaid(sig(), faults().length, p().wallMs, props.clean!.profile.wallMs),
      how: () => t("trialOver.hint"),
      legend: () => trialLegend(faults().length > 0),
      body: () => <TrialOverClean trial={p()} clean={props.clean!.profile} faults={faults()} every={(props.view.injected?.length ?? 0) >= props.view.summary.requests} domainMs={zoomMs()} />,
    },
    {
      // what the run's time was spent on, and its slowest requests' time: the why of a slow run, as a picture
      id: "split",
      group: "traffic",
      testID: "spent-chart",
      when: () => spentRows().length > 0,
      title: () => t("spent.title"),
      text: () => [splitSaid(spentRows()), stretch() ? t("time.ofWhole") : ""].filter(Boolean).join(" · "),
      how: () => t("spent.hint"),
      legend: () => splitLegend(spentRows()),
      rows: () => ({ columns: ["bar", "program_ms", "first_byte_ms", "transfer_ms", "throttled_ms", "failed_ms", "unsplit_ms"], rows: spentRows().map((r) => [r.name, r.parts.program, r.parts.firstByte, r.parts.transfer, r.parts.throttled, r.parts.failed, r.parts.unsplit]) }),
      body: () => <TimeSplit rows={spentRows()} share />,
    },
    {
      // the same time on a store as far as S3 is, where this one is beside the program (the demo's): modelled
      id: "atStore",
      group: "traffic",
      testID: "at-store-chart",
      when: () => atStoreRows().length > 0,
      title: () => t("atStore.title", { ms: duration(props.view.why!.atStore!.firstByteMs) }),
      text: () => {
        const x = props.view.why!.atStore!;
        const said = say(x.phrases, x.text);
        return said.charAt(0).toUpperCase() + said.slice(1);
      },
      how: () => t("atStore.hint"),
      legend: () => splitLegend(atStoreRows()),
      body: () => <TimeSplit rows={atStoreRows()} />,
    },
    {
      // what one operation of each kind takes: requests, how much of it the table's log, how much read before
      id: "opKinds",
      group: "traffic",
      wide: true,
      testID: "op-kinds",
      when: () => tellingKinds(props.view.why).length > 0,
      title: () => t("kindsTable.title"),
      text: () => operationsSaid(props.view.why!) + (stretch() ? ` · ${t("time.ofWhole")}` : ""),
      how: () => t("kindsTable.hint"),
      rows: () => ({ columns: ["operations", "count", "requests", "median_requests", "most_requests", "median_ms", "metadata_requests", "read_before"], rows: props.view.why!.operations.map((k) => [`${k.kind} ${k.on}`, k.count, k.requests, k.medianRequests, k.mostRequests, k.medianMs, k.metadata?.requests ?? null, k.againRequests]) }),
      body: () => <OperationKinds why={props.view.why!} />,
    },
    {
      // each of them takes more requests than the one before: how it goes, and where it leads
      id: "growth",
      group: "traffic",
      wide: true,
      testID: "growth-chart",
      when: () => growing(props.view.why).length > 0,
      title: () => t("growth.title"),
      text: () => growing(props.view.why).map(growthSaid).join(" · "),
      how: () => t("growth.hint"),
      legend: () => growthLegend(),
      rows: () => ({ columns: ["operation", "nth", "requests", "bytes", "ms"], rows: growing(props.view.why).flatMap((k) => k.series!.map((x) => [`${k.kind} ${k.on}`, x.n, x.requests, x.bytes, x.ms])) }),
      body: () => (
        <View class="gap-4">
          <Each of={growing(props.view.why).slice(0, 2)} key={(k) => `${k.kind} ${k.on}`}>{(k) => <Growing kind={k()} />}</Each>
        </View>
      ),
    },
    {
      // what fixing each finding would save, beside where the time went: two or more that save something
      id: "saves",
      group: "traffic",
      testID: "saves-chart",
      when: () => saving().rows.filter((r) => !r.all).length >= 2,
      title: () => t("saves.title"),
      text: () => [savingSaid(saving(), p().cost.currency), stretch() ? t("time.ofWhole") : ""].filter(Boolean).join(" · "),
      how: () => t("saves.hint"),
      rows: () => ({ columns: ["fix", saving().measure === "ms" ? "saves_ms" : saving().measure === "cost" ? "saves_cost" : "saves_requests", "modelled_low_ms", "modelled_high_ms"], rows: saving().rows.map((r) => [r.name, r.value, r.low ?? null, r.high ?? null]) }),
      body: () => <FixSavings saving={saving()} currency={p().cost.currency} onOpen={props.onFinding} />,
    },
    {
      // the whole run, its findings marked; the stretch picked here is what every chart follows
      id: "timeline",
      group: "traffic",
      wide: true,
      zooms: true,
      when: () => shaped(),
      title: () => t("timeline.title"),
      // what the slices shown hold; a first slice pressed asks where to end
      text: () => [timelineSaid(zp(), zr()), zoomFrom() !== null ? t("timeline.zoomFrom", { t: moment((zoomFrom() ?? 0) * p().binMs) }) : ""].filter(Boolean).join(" · "),
      how: () => t("timeline.hint"),
      action: () => (
        <If when={zoomFrom() !== null || (stretch() && !props.onStretch)}>
          {/* a first slice pressed, let go (the stretch chosen is cleared from its chip, above the pane) */}
          <Button small variant="outline" icon="x" label={t("timeline.unzoom")} onPress={() => batch(() => (zoomFrom.set(null), !props.onStretch && own.set(null)))} testID="zoom-reset" />
        </If>
      ),
      // every colour of the stack, the line, and what the numbers and rules over the slices are
      legend: () => [...shapeLegend(p(), findingMarks(props.view).length > 0, props.view.injected, !!burst()), ...(faults().length ? [{ label: t("trialOver.faults"), swatch: "bg-status-injected" }] : [])],
      rows: () => ({ columns: ["ms", "ok", "not_found", "client_error", "server_error", "p50_ms", "p95_ms"], rows: zp().rate.map((b) => [b.tMs, b.ok, b.miss, b.client, b.server, b.p50Ms, b.p95Ms]) }),
      body: () => <RunShape profile={zp()} annotate axis marks={findingMarks(props.view)} faults={faults()} injected={props.view.injected} burst={burst()} range={zr()} slice={fromRun(zoomFrom() ?? one())} onSlice={(i) => pick(i === null ? null : toRun(i))} focus={focus} peak={fine() ? zp().peakInFlight : sig().inFlight.peak} class={`${TICK_ROOM} mt-4 ${SHAPE} w-full`} testID="time-shape" />,
    },
    {
      // what ran at once, what waited: each request on its lane; requests that never overlapped are one lane, said in
      // its sentence alone (a lane of one request after another draws nothing a sentence does not say)
      id: "lanes",
      group: "traffic",
      zooms: true,
      testID: "lanes-chart",
      when: () => overlaps(p()) && p().samples.length > 1,
      title: () => t("lanes.title"),
      // above what a run keeps of its requests, the lanes are of a sample: said in the sentence, as the scatter's
      text: () => `${lanesSaid(zp(), zoomMs(), fine() ? null : sig())}${overlapped() ? sampled() : ""}`,
      how: () => t("lanes.hint"),
      body: () => (overlapped() ? <Lanes profile={zp()} domainMs={zoomMs()} onRequest={props.onRequest} focus={focus} injected={props.view.injected} /> : <View testID="lanes-apart" />),
    },
    {
      // requests, bytes, processors and memory on one time
      id: "resources",
      group: "traffic",
      wide: true,
      zooms: true,
      testID: "resources-chart",
      when: () => overTime() && hasUsed(props.view.why),
      title: () => t("used.title"),
      text: () => usedSaid(props.view.why!) + (stretch() ? ` · ${t("time.ofWhole")}` : ""),
      how: () => t("used.hint"),
      body: () => <Resources why={props.view.why!} picked={layer()} domainMs={zoomMs()} focus={focus} />,
    },
    {
      // did more at once get more done: a dot a slice, its mean in flight against what it got done (exact: every
      // request counted); beside the lanes, where requests ran at once
      id: "saturation",
      group: "traffic",
      zooms: true,
      testID: "saturation-chart",
      when: () => overTime() && overlaps(p()) && !few() && overlapped() && saturationOf(p(), false).points.length >= 6,
      title: () => t("saturation.title"),
      text: () => saturationSaid(saturation()),
      how: () => t("saturation.hint"),
      legend: () => saturationLegend(saturation()),
      rows: () => ({ columns: ["ms", "mean_in_flight", saturation().bytes ? "bytes_per_s" : "requests_per_s", "throttled"], rows: saturation().points.map((q) => [q.tMs, q.x, q.y, q.throttled]) }),
      body: () => <Saturation saturation={{ ...saturation(), points: saturation().points.filter((q) => !zoomMs() || (q.tMs >= zoomMs()![0] && q.tMs < zoomMs()![1])) }} binMs={zp().binMs} focus={focus} />,
    },
    {
      // bodies a second, each way
      id: "bytes",
      group: "traffic",
      zooms: true,
      // (a rate: a handful of requests has none; their bytes are the header's and the sizes')
      when: () => overTime() && !few() && sig().bytes.upBytes + sig().bytes.downBytes > 0,
      title: () => t("bytesTime.title"),
      text: () => bytesSaid(zs(), zr()),
      how: () => t("bytesTime.hint"),
      legend: () => bytesLegend(zs()),
      rows: () => ({ columns: ["ms", "sent_bytes_per_s", "received_bytes_per_s"], rows: zs().bytes.up.map((u, i) => [slotMs(zs(), i), u, zs().bytes.down[i] ?? 0]) }),
      body: () => <BytesOverTime signals={zs()} range={zr()} focus={focus} />,
    },
    {
      // how large the bodies were
      id: "sizes",
      group: "traffic",
      stretched: true,
      when: () => sig().sizes.request.length + sig().sizes.response.length > 1,
      title: () => t("sizes.title"),
      text: () => sizesSaid(sa()),
      how: () => t("sizes.hint"),
      legend: () => sizesLegend(sa()),
      rows: () => ({ columns: ["up_to_bytes", "sent", "received"], rows: [...new Set([...sa().sizes.request, ...sa().sizes.response].map((b) => b.leBytes))].sort((a, b) => a - b).map((le) => [le, sa().sizes.request.find((b) => b.leBytes === le)?.count ?? 0, sa().sizes.response.find((b) => b.leBytes === le)?.count ?? 0]) }),
      body: () => <Sizes signals={sa()} />,
    },
    {
      // how fast bodies of each size moved: the median, by kind of request
      id: "throughput",
      group: "traffic",
      stretched: true,
      when: () => sig().sizes.throughput.length > 0,
      title: () => t("throughput.title"),
      text: () => throughputSaid(sa()),
      how: () => t("sizes.hintSpeed"),
      body: () => <Throughput signals={sa()} />,
    },
    // --- latency: which kinds of request were slow, how long, where the time went
    {
      // the run by kind of request: count, error share, median, p95, p99, waiting, cost — the table a reader of
      // dashboards looks for; its title chooses what it is by (a prefix, a line of the program, a size, a key): the
      // same table, of the run's whole, read where the groups are reckoned (said so when a stretch is chosen)
      id: "operations",
      group: "latency",
      wide: true,
      stretched: true,
      when: () => kindStats(props.view).length > 0,
      title: () => (grouped() ? t(`byGroup.${grouped()!}` as never) : t("byOp.title")),
      menu: props.splitOf ? () => <GroupMenu by={by()} onBy={(b) => by.set(b)} /> : undefined,
      text: () =>
        grouped()
          ? [split() ? groupsSaid(groupRows(split()!)) : "", stretch() ? t("time.ofWhole") : ""].filter(Boolean).join(" · ")
          : groupsSaid(kindStats(va()).map((o) => ({ name: o.kind, requests: o.count, errorShare: o.errorShare, p95Ms: o.p95Ms, few: o.few }))),
      how: () => (grouped() ? t("byGroup.hint") : t("byOp.hint")),
      body: () => (
        <If when={grouped()} else={<ByKind view={va()} selected={props.kind} onSelect={props.onKind} />}>
          <Await loading={split.loading() && !split()} error={split.error()} retry={() => split.refetch()}>
            <If when={split()}>
              {(x) => (
                <GroupTable
                  testID="by-group"
                  rows={groupRows(x())}
                  title={t(`split.by.${by()}`)}
                  currency={x().currency}
                  // by caller, a row that names one: its operations (none named: nothing to press)
                  onSelect={props.onCaller && x().rows.some((r) => callerOfRow(x(), r.key || "—")) ? (name) => { const c = callerOfRow(x(), name); if (c) props.onCaller!(c); } : undefined}
                />
              )}
            </If>
          </Await>
        </If>
      ),
    },
    {
      id: "latency",
      group: "latency",
      zooms: true,
      // percentiles over time: of a handful of requests there are none to tell (the histogram counts them)
      when: () => overTime() && !few(),
      title: () => t("latencyTime.title"),
      text: () => latencySaid(zp(), zr()),
      // (no slice with a tail: said, rather than a band named and not drawn)
      how: () => (hasTail(zp()) ? t("latencyTime.hint") : t("latencyTime.hintNoTail")),
      legend: () => latencyLegend(zp(), before(), zoomMs()),
      rows: () => ({ columns: ["ms", "requests", "p50_ms", "p95_ms", "p99_ms"], rows: zp().rate.map((b) => [b.tMs, b.ok + b.miss + b.client + b.server, b.p50Ms, b.p95Ms, b.p99Ms]) }),
      body: () => <LatencyBand profile={zp()} domainMs={zoomMs()} focus={focus} class={`${TICK_ROOM} ${PLOT}`} testID="latency-over-time" axis before={before()} />,
    },
    {
      // the same latencies as a grid: what a band averages away (two modes, a slow few)
      id: "latencyHeat",
      group: "latency",
      zooms: true,
      testID: "latency-heat-chart",
      when: () => overTime(),
      title: () => t("latencyHeat.title"),
      text: () => heatLatencySaid(zp(), zr()),
      how: () => t("latencyHeat.hint"),
      legend: () => heatLegend(zp().latencyHeat.filter((c) => !zr() || (c.bin >= zr()![0] && c.bin <= zr()![1])).map((c) => c.n)),
      body: () => <LatencyHeat profile={zp()} range={zr()} focus={focus} />,
    },
    {
      // the busiest kinds, each over time: which kind got slow, and when
      id: "kinds",
      group: "latency",
      zooms: true,
      // (two kinds at least: one kind's line is the latency's own; and percentiles, of enough requests)
      when: () => overTime() && !few() && kindsRun().length >= 2,
      title: () => t("kinds.title"),
      text: () => kindsSaid(zp(), zoomMs(), kindsShown()),
      how: () => t("kinds.hint"),
      legend: kindsLegend,
      rows: () => ({ columns: ["kind", "ms", "requests", "p50_ms", "p95_ms"], rows: kindsShown().flatMap((k) => k.rows.map((r) => [k.name, r.tMs, r.n, r.p50, r.p95])) }),
      body: () => <KindsOverTime profile={zp()} domainMs={zoomMs()} kinds={kindsShown()} focus={focus} />,
    },
    {
      // every request, when it ran (a press opens it)
      id: "scatter",
      group: "latency",
      zooms: true,
      when: () => timed(p()) && p().samples.length > 1,
      title: () => t("scatter.title"),
      // above what a run keeps of its requests, the dots are of a sample: said
      text: () => `${scatterSaid(zp(), zoomMs())}${sampled()}`,
      how: () => t("scatter.hint"),
      body: () => <RequestScatter profile={zp()} by="time" domainMs={zoomMs()} onRequest={props.onRequest} injected={props.view.injected} focus={focus} />,
    },
    {
      // every request, by how large it was (a press opens it)
      id: "scatterSize",
      group: "latency",
      zooms: true,
      testID: "scatter-size-chart",
      when: () => timed(p()) && p().samples.some((x) => (x.bytes ?? 0) > 0),
      title: () => t("scatterSize.title"),
      text: () => `${sizeSaid(zp(), zoomMs())}${sampled()}`,
      how: () => t("scatterSize.hint"),
      body: () => <RequestScatter profile={zp()} by="size" domainMs={zoomMs()} onRequest={props.onRequest} injected={props.view.injected} />,
    },
    {
      id: "spent",
      group: "latency",
      stretched: true,
      when: () => overlaps(p()),
      title: () => t("profile.spentTitle"),
      text: () => spentSaid(pa()),
      how: () => t("profile.spentHint"),
      body: () => <TimeSpent profile={pa()} />,
    },
    // (the run's slowest requests, split, beside it: of the whole run)
    { id: "distribution", group: "latency", stretched: true, when: () => !!p().latency?.length, title: () => t("dist.title"), text: () => [distSaid(pa()), !sel() && props.view.tail ? say(props.view.tail.phrases, props.view.tail.text) : ""].filter(Boolean).join(" · "), how: () => t("dist.hint"), body: () => <Distribution profile={pa()} selected={props.latency} onSelect={props.onLatency} /> },
    {
      // the wait for the first byte against the rest: only where a first byte was timed
      id: "firstByte",
      group: "latency",
      stretched: true,
      when: () => !!sig().firstByte?.kinds.length,
      title: () => t("firstByte.title"),
      text: () => (sa().firstByte ? t("firstByte.text", { pct: percent(sa().firstByte!.share), n: count(sa().firstByte!.count) }) : ""),
      how: () => t("firstByte.hint"),
      legend: () => [{ label: t("firstByte.first"), swatch: "bg-chart-1" }, { label: t("firstByte.rest"), swatch: "bg-chart-4" }, ...(sig().firstByte?.kinds.some((k) => (k.programMs ?? 0) >= 0.05) ? [{ label: t("firstByte.program"), swatch: SPLIT_TONE.program.swatch }] : [])],
      body: () => <FirstByte signals={sa()} />,
    },
    { id: "chains", group: "latency", when: () => !!p().chains?.length, title: () => t("chains.title"), text: () => chainsSaid(p()), how: () => t("chains.hint"), body: () => <Chains profile={p()} domainMs={zoomMs()} /> },
    // --- errors: when they failed, what share, and every answer the store gave
    {
      id: "errors",
      group: "errors",
      zooms: true,
      // (an error-free run has nothing to draw here: its answers' table says every one)
      when: () => shaped() && failed(),
      title: () => t("failures.title"),
      text: () => failuresSaid(zs(), zr(), sa()),
      how: () => t("failures.hint"),
      legend: () => failureLegend(zs()),
      rows: () => ({ columns: ["ms", "client", "server", "throttled", "transport", "injected", "retries"], rows: zs().errors.series.map((_, i) => [slotMs(zs(), i), zs().errors.client[i] ?? 0, zs().errors.server[i] ?? 0, zs().errors.throttled[i] ?? 0, zs().errors.transport[i] ?? 0, zs().errors.injected[i] ?? 0, zs().errors.retries[i] ?? 0]) }),
      body: () => <ErrorsOverTime signals={zs()} range={zr()} focus={focus} onFailures={props.onFailures ? (ms) => props.onFailures!(ms) : undefined} />,
    },
    {
      // each failure, and what came of it: answered on another try, the program ended, or it went on regardless
      id: "aftermath",
      group: "errors",
      wide: true,
      testID: "aftermath-chart",
      when: () => hasAftermath(props.view.why),
      title: () => t("aftermath.title"),
      text: () => aftermathSaid(props.view.why!.aftermath!) + (stretch() ? ` · ${t("time.ofWhole")}` : ""),
      how: () => t("aftermath.hint"),
      legend: () => aftermathLegend(props.view.why!.aftermath!),
      rows: () => ({ columns: ["kind", "failed", "place", "became", "calls", "attempts", "injected", "first"], rows: props.view.why!.aftermath!.groups.map((g) => [g.kind, g.failed, g.place ?? "", g.became, g.calls, g.attempts, g.injected ?? 0, g.first]) }),
      body: () => <AfterFailures why={props.view.why!} onRequest={props.onRequest} />,
    },
    {
      // each call that was sent again, first failure to last answer, and what each line lost to it
      id: "retries",
      group: "errors",
      wide: true,
      zooms: true,
      testID: "retries-chart",
      when: () => hasRetries(props.view.why),
      title: () => t("retries.title"),
      text: () => retriesSaid(props.view.why!.retries!) + (stretch() ? ` · ${t("time.ofWhole")}` : ""),
      how: () => t("retries.hint"),
      legend: () => retriesLegend(props.view.why!.retries!),
      rows: () => ({ columns: ["kind", "on", "place", "failed", "calls", "again", "gave_up", "lost_ms", "failed_ms", "wait_ms", "cost"], rows: props.view.why!.retries!.groups.map((g) => [g.kind, g.on, g.place ?? "", g.failed, g.calls, g.again, g.gaveUp, g.lostMs, g.failedMs, g.waitMs, g.cost]) }),
      body: () => <RetryChains why={props.view.why!} currency={p().cost.currency} picked={layer()} onPick={(x) => layer.set(x)} onRequest={props.onRequest} domainMs={zoomMs()} />,
    },
    {
      // the rate beside the counts: the share of each slice's requests that failed
      id: "errorRate",
      group: "errors",
      zooms: true,
      when: () => sig().errors.count > 0 && shaped() && timed(p()),
      title: () => t("errorRate.title"),
      text: () => errorRateSaid(zs(), zr()) + (props.budget?.maxErrors != null ? budgetSaid("errors", sig().errors.count > props.budget.maxErrors, { n: count(sig().errors.count), budget: count(props.budget.maxErrors) }) : ""),
      how: () => t("errorRate.hint"),
      rows: () => ({ columns: ["ms", "requests", "failed"], rows: zs().errors.series.map((x, i) => [slotMs(zs(), i), Math.round(((zs().rate.series[i] ?? 0) * zs().binMs) / 1000), x]) }),
      // a handful of requests has no rate to draw: its sentence says how many of how many
      body: () => (few() ? <View testID="error-rate-few" /> : <ErrorRate signals={zs()} range={zr()} focus={focus} budgetShare={errorBudget()} />),
    },
    { id: "statuses", group: "errors", stretched: true, when: () => sig().statuses.length > 0, title: () => t("statuses.title"), text: () => statusesSaid(sa()), how: () => t("statuses.hint"), body: () => <Statuses signals={sa()} selected={props.status} onSelect={props.onStatus} /> },
    // --- where: which prefixes, at what cost, on which path
    {
      // where by prefix: how many, and how near S3's per-prefix limit each came in its busiest second
      id: "prefixes",
      group: "where",
      stretched: true,
      when: () => p().prefixes.some((x) => x.prefix !== "other"),
      title: () => t("prefixUse.title"),
      // and the busiest prefix's headroom, modelled, of the whole run
      text: () => [prefixSaid(pa()), !sel() && props.view.headroom?.length ? say(props.view.headroom[0].phrases, props.view.headroom[0].text) : ""].filter(Boolean).join(" · "),
      how: () => t("prefixUse.hint"),
      body: () => <PrefixUse profile={pa()} rates={sa().prefixes} selected={props.prefix} onSelect={props.onPrefix} />,
    },
    {
      // what the run cost, and when: its requests, its bytes out, what it left stored
      id: "costTime",
      group: "where",
      zooms: true,
      testID: "cost-time-chart",
      // a run that cost under a cent has nothing to show over its time: "What did the requests cost?" says it
      when: () => overTime() && runCost() >= CENT,
      title: () => t("costTime.title"),
      text: () => costTimeSaid(zp(), zr()),
      how: () => t("costTime.hint"),
      legend: () => costTimeLegend(zp()),
      rows: () => ({ columns: ["ms", "requests", "transfer", "storage_a_month"], rows: zp().rate.map((b, i) => [slotMs(zp(), i), b.requestsCost ?? 0, b.transferCost ?? 0, b.storageCost ?? 0]) }),
      body: () => <CostOverTime profile={zp()} range={zr()} focus={focus} />,
    },
    {
      // who in the program sent what: with two callers or more (of the whole run; a row, its operations)
      id: "ledger",
      group: "where",
      wide: true,
      when: () => (props.view.ledger?.callers.length ?? 0) > 1,
      title: () => t(props.view.ledger?.requesters ? "ledger.titleRequesters" : "ledger.title"),
      text: () => [t("ledger.text", { place: props.view.ledger!.callers[0].place, time: duration(props.view.ledger!.callers[0].waitedMs) }), stretch() ? t("time.ofWhole") : ""].filter(Boolean).join(" · "),
      how: () => t("ledger.hint"),
      body: () => <LedgerTable ledger={props.view.ledger!} currency={p().cost.currency} onSelect={props.onCaller ? (place) => place && props.onCaller!(place) : undefined} />,
    },
    { id: "cost", group: "where", stretched: true, when: () => sig().cost.kinds.some((x) => x.cost > 0), title: () => t("costBy.title"), text: () => costSaid(sa(), sel() ? null : p().cost), how: () => t("costBy.hint"), body: () => <CostBy signals={sa()} /> },
    { id: "heat", group: "where", zooms: true, when: () => !!p().heat?.length, title: () => t("heat.title"), text: () => heatSaid(zp(), zr()), how: () => t("heat.hint"), legend: () => heatLegend(zp().heat.filter((c) => !zr() || (c.bin >= zr()![0] && c.bin <= zr()![1])).map((c) => c.n)), body: () => <Heat profile={zp()} range={zr()} /> },
    {
      // the same grid by what its requests met: each prefix's p95 a slice, its failures and throttles ringed (where the
      // app's bridge reckoned them: a shared page has the counts alone)
      id: "prefixLatency",
      group: "where",
      zooms: true,
      testID: "prefix-latency-chart",
      when: () => timed(p()) && p().rate.length > 1 && p().heat.some((c) => c.p95Ms != null),
      title: () => t("prefixLatency.title"),
      text: () => prefixLatencySaid(zp(), zr()),
      how: () => t("prefixLatency.hint"),
      legend: () => prefixLatencyLegend(zp(), zr()),
      rows: () => ({ columns: ["prefix", "ms", "requests", "p95_ms", "failed", "throttled"], rows: zp().heat.filter((c) => c.p95Ms != null).map((c) => [zp().prefixes[c.prefix]?.prefix ?? "", slotMs(zp(), c.bin), c.n, c.p95Ms ?? null, c.failed ?? 0, c.throttled ?? 0]) }),
      body: () => <PrefixLatency profile={zp()} range={zr()} />,
    },
    { id: "flows", group: "where", wide: true, stretched: true, testID: "flows-chart", when: () => !!p().flows?.length, title: () => t("flows.title"), text: () => flowsSaid(pa()), how: () => t("flows.hint"), body: () => <Flows profile={pa()} /> },
  ];
  // while the run grows, a chart once shown keeps its slot (its rule may say no for a moment: a stretch of few
  // requests, a kind that is no longer among two): the board does not move under its reader. Ended, the rules
  // alone say what shows. (Group by's table and a trial's are the reader's and the run's own, never kept.)
  const kept = new Set<string>();
  const keeps = (c: ChartSpec) => c.id !== "groups" && c.id !== "trial";
  const waits = (c: ChartSpec) => !!props.live && keeps(c) && kept.has(c.id) && !c.when();
  const of = (g: Group) => {
    const live = !!props.live;
    if (!live) kept.clear();
    const shown = charts.filter((c) => c.group === g && (c.when() || (live && keeps(c) && kept.has(c.id))));
    if (live) for (const c of shown) if (keeps(c)) kept.add(c.id);
    return shown;
  };
  /** a chart's sentence, and beside it the stretch it is of: one reckoned again for the stretch chosen, or one zoomed to it */
  const said = (c: ChartSpec) => {
    const text = c.text?.();
    const z = zoomMs();
    const stretch = c.stretched ? ofStretch() : c.zooms && z ? t("time.ofStretch", { a: moment(z[0]), b: moment(z[1]) }) : "";
    return stretch ? (text ? `${text} · ${stretch}` : stretch) : text;
  };
  // the groups that have a chart to show, each with its charts
  const board = computed(() => GROUPS.map((group) => ({ group, charts: of(group) })).filter((x) => x.charts.length > 0));
  // the board as rows, in the four groups' reading order: a chart line under its group's heading; a group folded is
  // its heading alone
  const rows = computed((): BoardRow[] => {
    const out: BoardRow[] = [];
    board().forEach(({ group, charts: shown }, index) => {
      const folded = isFolded(foldOf(group));
      out.push({ key: group, group, index, head: true, folded, n: shown.length });
      if (folded) return;
      let line: ChartSpec[] = [];
      const flush = () => {
        if (line.length) out.push({ key: line.map((c) => c.id).join("+"), group, index, head: false, charts: line, under: out[out.length - 1].head });
        line = [];
      };
      for (const c of shown) {
        if (c.wide) flush();
        line.push(c);
        if (c.wide || line.length === 2) flush();
      }
      flush();
    });
    return out;
  });
  // a signal pressed scrolls its chart's line into view (the list builds it as it comes), its group opened if folded;
  // under the strip, which stays over the board
  let list: ListRef | undefined;
  let pane: ScrollRef | undefined;
  // the strip's height: what a line scrolled to stands under (none once it goes: a run left with one group)
  const stripMeasured = signal(0);
  const stripHeight = () => (board().length > 1 ? stripMeasured() : 0);
  // the chart asked for before the board was there: shown once it is
  let wanted: string | null = null;
  const show = (id: string) => {
    const group = charts.find((c) => c.id === id)?.group;
    if (group) setFolded(foldOf(group), false);
    const at = untracked(rows).findIndex((r) => !r.head && r.charts.some((c) => c.id === id));
    wanted = list && at >= 0 ? null : id;
    if (list && at >= 0) list.scrollToIndex({ index: at, viewPosition: 0, viewOffset: untracked(stripHeight) });
  };
  // the strip: a press brings its group's heading under it (opened, if it was folded); the group in view is lit — the
  // one pressed while it is still in view (the board's last group may not reach the top), else the first in view
  const asked = signal<Group | null>(null);
  const inView = signal<Group[]>([]);
  const current = () => {
    const a = asked();
    return a && inView().includes(a) ? a : (inView()[0] ?? board()[0]?.group ?? "traffic");
  };
  const jump = (g: Group) => {
    setFolded(foldOf(g), false);
    asked.set(g);
    // the first group: the board's top, where the header folded away comes back (under the strip, its heading is a
    // gap's height down, not at the top)
    if (untracked(board)[0]?.group === g && pane) return pane.scrollTo({ y: 0 });
    const at = untracked(rows).findIndex((r) => r.head && r.group === g);
    if (list && at >= 0) list.scrollToIndex({ index: at, viewPosition: 0, viewOffset: untracked(stripHeight) });
  };
  const fold = (g: Group) => setFolded(foldOf(g), !isFolded(foldOf(g)));
  // whether the board is scrolled away from its top (told to `onAway` as it changes)
  let away = false;
  cleanup(() => away && props.onAway?.(false));
  let revealed = -1;
  effect(() => {
    const r = props.reveal;
    if (!r || r.n === revealed) return;
    revealed = r.n;
    const chart = charts.find((c) => c.id === SIGNAL_CHART[r.id]);
    // an error-free run has no errors chart: its answers, then
    const target = chart && untracked(chart.when) ? chart : charts.find((c) => c.group === (chart?.group ?? "traffic") && untracked(c.when));
    if (target) show(target.id);
  });
  return (
    <Scroll
      testID="time-pane"
      class="min-h-0 flex-1"
      contentClass="gap-4 pb-4"
      // the board fades at the window's foot while more of it is below (its top is the groups' strip, kept whole)
      fadingEdgeLength={{ end: 16 }}
      ref={(r) => (pane = r)}
      // away from the top past a few lines, back at it near its top: no flicker at the edge. Only a board that, with
      // the header's room given to it, still scrolls past BACK goes away: one that overflows by less would lose its
      // overflow to the fold, be clamped back near its top, unfold, and fold again at the next wheel step
      onScroll={props.onAway ? (e) => {
        const y = e.offset.y;
        const room = e.contentSize.height - e.size.height - (props.foldRoom ?? 0);
        if (!away && y > AWAY && room > BACK) props.onAway!((away = true));
        else if (away && y < BACK) props.onAway!((away = false));
      } : undefined}
    >
      {/* the board's groups, over it as it scrolls: a press brings one into view, the one in view lit (a run with one
          group has nothing to jump between) */}
      <If when={board().length > 1}>
        <View testID="board-strip" class="sticky top-0 z-10 flex-row items-center gap-2 bg-background pb-2" onLayout={(e) => stripMeasured.set(Math.round(e.bounds.size.height))}>
          <Segmented testID="board-groups" value={current()} items={board().map((b) => ({ value: b.group, title: t(`board.${b.group}`) }))} onChange={(g) => jump(g as Group)} />
          {/* the line chosen on one chart is every group's: let go from wherever the board stands */}
          <If when={layer()}>
            {(x) => <Button small variant="outline" icon="x" label={t("whole.clear", { what: pickedName(props.view.why!, x()) })} onPress={() => layer.set(null)} class="min-w-0 shrink" testID="whole-clear" />}
          </If>
        </View>
      </If>
      {/* a log without times (CloudTrail): when and what, never how long */}
      <If when={!timed(p())}>
        <Notice testID="untimed" text={t("profile.untimed")} />
      </If>
      {/* the board: the four groups in their reading order, every chart in the one frame, by one loop; a list
          in the pane's scroll, so a chart is built as it comes into view and opening the pane builds a screenful */}
      <List
        viewport="parent"
        each={rows()}
        keyExtractor={(r) => r.key}
        estimatedItemSize={260}
        viewabilityConfig={{ itemVisibleThreshold: 0.25 }}
        onViewableItemsChange={({ viewableItems }) => {
          const seen = [...new Set(viewableItems.filter((v) => v.isViewable).sort((a, b) => (a.index ?? 0) - (b.index ?? 0)).map((v) => v.item.group))];
          batch(() => {
            inView.set(seen);
            if (asked() && !seen.includes(asked()!)) asked.set(null);
          });
        }}
        ref={(r) => {
          list = r;
          if (wanted) show(wanted);
        }}
      >
        {(r) => (
          <If
            when={r().head}
            else={
              // two abreast where there is room (a last one alone takes the row); a chart is as high as its content
              <View class={`flex-row flex-wrap items-start gap-4 ${(r() as { under?: boolean }).under ? "pt-3" : "pt-4"}`}>
                <Each of={r().head ? [] : (r() as { charts: ChartSpec[] }).charts} key={(c) => c.id}>
                  {(c) => (
                    <View class={c().wide ? "w-full" : HALF}>
                      <If
                        when={!waits(c())}
                        else={
                          // kept while the run grows, its rule saying no for now: its slot, its question, and that it waits
                          <Chart flat testID={c().testID ?? `chart-${c().id}`} title={c().title()} empty={t("time.waiting")} />
                        }
                      >
                        <Chart flat testID={c().testID ?? `chart-${c().id}`} title={c().title()} text={said(c())} how={c().how?.()} action={c().action?.()} menu={c().menu?.()} legend={c().legend?.()} empty={c().stretched ? noneHeld() : null}>
                          {c().body()}
                        </Chart>
                      </If>
                    </View>
                  )}
                </Each>
              </View>
            }
          >
            {/* one surface: each group a section under a hairline and its name, its charts unboxed under it (each
                says its question) */}
            <View testID={`board-${r().group}`} class={`gap-3 ${r().index > 0 ? "pt-6" : ""}`}>
              <If when={r().index > 0}>
                <View class="h-px bg-border" />
              </If>
              {/* past the whole run, a closer look: every chart of one side of it */}
              <If when={r().index === 1 && board()[0]?.group === "whole"}>
                <Text testID="board-closer" class={TEXT.note}>{t("board.closer")}</Text>
              </If>
              {/* its name folds it and opens it again (kept as left); folded, how many charts it holds */}
              <View class="flex-row items-center gap-2">
                {/* (a heading holding the button that folds it: a screen reader's headings still reach the group) */}
                <Pressable label={t(`board.${r().group}`)} expanded={!(r() as { folded?: boolean }).folded} onPress={() => fold(r().group)} testID={`board-fold-${r().group}`} heading={2}>
                  <View class="flex-row items-center gap-1">
                    <View class={`${(r() as { folded?: boolean }).folded ? "" : "rotate-90"} ${TRANSITION}`}>
                      <Icon name="chevron-right" size={ICON.small} tint="muted-foreground" />
                    </View>
                    <Title>{t(`board.${r().group}`)}</Title>
                  </View>
                </Pressable>
                <If when={(r() as { folded?: boolean }).folded}>
                  <Text testID={`board-folded-${r().group}`} class={TEXT.note}>{t("board.folded", { n: (r() as { n?: number }).n ?? 0 })}</Text>
                </If>
              </View>
            </View>
          </If>
        )}
      </List>
    </Scroll>
  );
}
