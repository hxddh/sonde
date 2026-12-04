// The runs in the sidebar, newest first, by day: a row a run — its
// program (or the endpoint), what tells it from its neighbours and its time;
// then where it went and its requests, and a mark of its requests over its
// time.

import { computed, type ContextMenuEvent, effect, type JSX, List, type ListRef, Text, untracked, View } from "nsh";
import { isAvailable } from "nsh/desktop";
import { DEMO_COMMAND, programOf, scrubCommand } from "../command";
import { now } from "../clock";
import { clock, day, hm } from "../format";
import { t } from "../i18n";
import type { RunInfo } from "../types";
import { Dot, Heading, InWindowMenu, ListRow, TEXT, TONE } from "./kit";
import { Sparkline } from "./plots";

const DAY = 86400000;
/** A day's heading over the runs, in points (8 above its caption's 16 pt line, 4 under it, its hairline): what a
 * run brought to the top keeps clear of it. */
const DAY_HEAD = 29;
function dayLabel(iso: string): string {
  const d = new Date(iso);
  const today = new Date(now());
  today.setHours(0, 0, 0, 0);
  // rounded: a day of 23 or 25 hours (a clock change) is still a day
  const diff = Math.round((today.getTime() - new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime()) / DAY);
  if (diff <= 0) return t("time.today");
  if (diff === 1) return t("time.yesterday");
  return day(iso);
}

/** Arguments of one program's runs, each cut so that what tells it from the
 * others shows first: where they all begin alike past a few characters, that
 * beginning is left out and each starts at what differs, from the edge of its
 * word or of its path's part (`--table orders`, `users.csv`), so a column that
 * cuts at its end cuts only there, never what differs. Alone, or already
 * different at their start, they stay whole. */
export function tellApart(args: string[]): string[] {
  const distinct = [...new Set(args)];
  if (distinct.length < 2) return args;
  let common = distinct[0];
  for (const a of distinct) while (!a.startsWith(common)) common = common.slice(0, -1);
  // back to an edge: a word's, or a part of a path or of an option's value
  const edge = Math.max(...[" ", "/", "=", ":", ","].map((c) => common.lastIndexOf(c)));
  common = common.slice(0, edge + 1);
  // a short beginning is worth keeping whole
  if (common.trim().length < 12) return args;
  return args.map((a) => a.slice(common.length));
}

/** How each run's row tells it from the others of its program: its arguments (`tellApart`), and whether it is a
 * `twin`, the same command started in the same minute as another (its time is then said to the second, which the
 * minute alone does not tell apart; the same command an hour or a day later reads apart by its minute). */
export function toldApart(runs: { path: string; created: string; name: string; args: string }[]): Map<string, { args: string; twin: boolean }> {
  const by = new Map<string, typeof runs>();
  for (const r of runs) by.set(r.name, [...(by.get(r.name) ?? []), r]);
  // a minute of the clock (every time zone's offset is whole minutes: the reader's minute too)
  const minute = (iso: string) => Math.floor(new Date(iso).getTime() / 60000);
  const out = new Map<string, { args: string; twin: boolean }>();
  for (const group of by.values()) {
    const shown = tellApart(group.map((x) => x.args));
    const times = new Map<string, number>();
    const at = (x: (typeof runs)[number]) => `${minute(x.created)} ${x.args}`;
    for (const x of group) times.set(at(x), (times.get(at(x)) ?? 0) + 1);
    group.forEach((x, i) => out.set(x.path, { args: shown[i], twin: (times.get(at(x)) ?? 0) > 1 }));
  }
  return out;
}

/** A run's name in a list: its title, else its program (the demo's job: the Demo), else its endpoint. */
export const runName = (s: Pick<RunInfo, "title" | "command" | "endpoint">) => s.title || programOf(s.command) || s.endpoint;

/** The rest of a run's command after its program, scrubbed; the whole of it when the program is not its first word
 * (`cd etl && python load.py`); nothing for a title or the demo's job. */
function argsOf(s: RunInfo): string {
  const p = programOf(s.command);
  if (s.title || !s.command || !p || p.endsWith("…") || s.command.trim() === DEMO_COMMAND) return "";
  const c = scrubCommand(s.command);
  const [first, ...rest] = c.split(" ");
  if (first.replace(/^['"]|['"]$/g, "").split(/[\\/]/).pop() === p) return rest.join(" ");
  return c === p ? "" : c;
}

/** Each run's name, and what tells it from the others of its name (`toldApart`): the sidebar's rows and the
 * palette's say the same. */
export function runsTold(runs: RunInfo[]): Map<string, { name: string; args: string; twin: boolean }> {
  const named = runs.map((s) => ({ path: s.path, created: s.created, name: runName(s), args: argsOf(s) }));
  const told = toldApart(named);
  return new Map(named.map((r) => [r.path, { name: r.name, ...told.get(r.path)! }]));
}

/** What sent a run's requests, before where they went: its clients, the dominant first ("Lance, boto3"); "" for
 * none known. */
const clientsOf = (s: RunInfo) => (s.clients ?? []).slice(0, 2).join(", ");

/** The runs, newest first, by day: the program (or the endpoint), its time and requests. */
export function RunList(props: {
  runs: RunInfo[];
  selected: string | null;
  /** The runs past their program's baseline (each program's newest, when it is): marked on their rows. */
  past?: Set<string> | null;
  onSelect: (p: string) => void;
  onContextMenu?: (s: RunInfo, at?: { x: number; y: number }) => void;
  /** The context menu's commands, offered to screen readers on each row. */
  actions?: (s: RunInfo) => { name: string; label: string; run: () => void }[];
}) {
  // one list, the days as headers that stay in view while their runs scroll
  type Row = { day: string } | { s: RunInfo; i: number };
  const rows = (): Row[] => {
    const out: Row[] = [];
    let last = "";
    props.runs.forEach((s, i) => {
      const day = dayLabel(s.created);
      if (day !== last) out.push({ day: (last = day) });
      out.push({ s, i });
    });
    return out;
  };
  const dayOf = (r: Row) => ("day" in r ? r.day : null);
  const headers = () => rows().flatMap((r, i) => ("day" in r ? [i] : []));
  // runs of one program are told apart by the argument that differs (said even where the command is the same to
  // the letter, so three `curl`s read as what each fetched); worked out once per list, each command read once: rows
  // ask for it as they draw
  const told = computed(() => runsTold(props.runs));
  // the days whose rows say seconds: every row of a day where one needs them (a command run twice in one minute),
  // so a day's times read in one column, alike
  const toSecond = computed(() => new Set(props.runs.filter((s) => told().get(s.path)?.twin).map((s) => dayLabel(s.created))));
  // a run chosen from elsewhere (the palette, a file opened, a run just ended) and not wholly in view is brought
  // to the list's top, just under the day that stays there (its height kept clear), so the day never cuts it; one
  // pressed in the list, or already in view, stays where it is
  let list: ListRef | undefined;
  let pressed = false;
  let whole = new Set<number>();
  effect(() => {
    const sel = props.selected;
    if (pressed) {
      pressed = false;
      return;
    }
    if (!sel) return;
    const at = untracked(rows).findIndex((r) => !("day" in r) && r.s.path === sel);
    if (at >= 0 && !whole.has(at)) setTimeout(() => list?.scrollToIndex({ index: at, viewPosition: 0, viewOffset: DAY_HEAD, animated: false }), 0);
  });
  const select = (path: string) => {
    pressed = true;
    props.onSelect(path);
  };
  // where the system has no menus to pop up (the web): the
  // same commands in Native Shell's own, on a right press or Shift+F10
  const inWindowMenu = (x: () => { s: RunInfo; i: number }, body: JSX.Element) => (
    <InWindowMenu enabled={!props.onContextMenu && !!props.actions && !isAvailable} actions={() => (props.actions?.(x().s) ?? []).filter((a) => a.name !== "window")}>
      {body}
    </InWindowMenu>
  );
  const row = (x: () => { s: RunInfo; i: number }) => inWindowMenu(x,
    <View
      onContextMenu={props.onContextMenu ? (e: ContextMenuEvent) => props.onContextMenu!(x().s, e.pagePosition) : undefined}
      accessibilityActions={props.actions?.(x().s).map(({ name, label }) => ({ name, label }))}
      onAccessibilityAction={props.actions ? ({ actionName }) => props.actions!(x().s).find((a) => a.name === actionName)?.run() : undefined}
    >
    <ListRow
      lines={2}
      testID={`run-${x().i}`}
      label={x().s.title ?? (x().s.command ? scrubCommand(x().s.command!) : x().s.name)}
      selected={props.selected === x().s.path}
      onPress={() => select(x().s.path)}
      class="mb-1"
    >
      {/* what ran, what tells it apart and when; then where it went, how much it did, and its requests over its time */}
      <View class="flex-row items-center gap-2">
        <If when={x().s.live}>
          <Dot tone="live" label={t("timeline.live")} />
        </If>
        <Text class={`min-w-0 shrink ${TEXT.body} line-clamp-1`}>{told().get(x().s.path)?.name ?? runName(x().s)}</Text>
        {/* what tells it from its neighbours: its arguments (the same command again: its time too, to the second) */}
        <Text class={`min-w-0 flex-1 ${TEXT.codeQuiet} line-clamp-1`}>{told().get(x().s.path)?.args}</Text>
        {/* the same command run again in the same minute: its time to the second, and so every time of its day */}
        <Text testID={told().get(x().s.path)?.twin ? "run-time" : undefined} class={`shrink-0 tabular-nums ${TEXT.meta}`}>{toSecond().has(dayLabel(x().s.created)) ? clock(x().s.created, "s") : hm(x().s.created)}</Text>
      </View>
      <View class="flex-row items-center gap-2">
        {/* how much it did, then what sent it and where: one line cut at its end, so the count is never cut and
            what sent it and where give way first, with no gap between them */}
        <Text testID="run-requests" class={`min-w-0 flex-1 ${TEXT.meta} line-clamp-1`}>{[t("runs.requestsN", { n: x().s.requests }), clientsOf(x().s), x().s.endpoint].filter(Boolean).join(" · ")}</Text>
        {/* its program's newest run, past the baseline its runs are held to */}
        <If when={props.past?.has(x().s.path)}>
          <Dot tone="warn" label={t("runs.pastBaseline")} />
          <Text testID="run-past" class={`shrink-0 ${TEXT.captionSize} ${TONE.warn.text}`}>{t("runs.pastBaseline")}</Text>
        </If>
        <If when={x().s.shape?.length}>
          <Sparkline shape={x().s.shape!} id={x().s.path} />
        </If>
      </View>
    </ListRow>
    </View>,
  );
  return (
    <List
      ref={(r: ListRef) => (list = r)}
      testID="run-list"
      class="flex-1"
      each={rows()}
      stickyHeaderIndices={headers()}
      estimatedItemSize={46}
      keyExtractor={(r) => ("day" in r ? `day:${r.day}` : r.s.path)}
      scrollbar={false}
      viewabilityConfig={{ itemVisibleThreshold: 1 }}
      onViewableItemsChange={({ viewableItems }) => (whole = new Set(viewableItems.map((v) => v.index)))}
    >
      {(r) => {
        // a recycled cell: what it shows follows the item it is given. A run's row reads the last run the
        // cell was given: as the cell turns into a day's heading (a row deleted above it), the row's words are
        // read once more before it goes, and must not read a heading as a run
        let held: { s: RunInfo; i: number } | undefined;
        const run = () => {
          const v = r();
          if (!("day" in v)) held = v as { s: RunInfo; i: number };
          return held!;
        };
        return (
        <If when={dayOf(r())} else={row(run)}>
          {(day) => (
            // the sidebar's own fill and a hairline under it: what scrolls under the day goes under it whole
            <View class="border-b border-border bg-sidebar px-2 pb-1 pt-2">
              <Heading quiet>{day()}</Heading>
            </View>
          )}
        </If>
        );
      }}
    </List>
  );
}
