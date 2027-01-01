// Runs: what programs did to their object stores, and where a program is
// run. The list on the left, by day, the newest first (a program running
// now is the newest row); with none chosen, the command bar. A run reads
// from its figures and what stands out (each a filter) down to its
// operations — outcome, time, family, place in time — and an inspector
// beside them that goes from an operation to its requests to one request in
// full. When sonde ran the program, its Output tab lines its output up
// beside the operations (its terminal, while it runs): choose one and the
// other lights up. A run also shows as a timeline, replays on another endpoint, is held
// against the run before on its History (did the change work?), and opens in a window of its own.

import { batch, cleanup, computed, effect, type JSX, keymap, platform, resource, Scroll, signal, Text, untracked, View, type ViewRef } from "nsh";
import { ResizablePanel, ResizablePanelGroup, type DataTableRef } from "nsh/base";
import { isAvailable, type MenuItem, Window } from "nsh/desktop";
import { count, duration, moment } from "../format";
import { t } from "../i18n";
import { analysis } from "../analysis";
import { pagedOperations } from "../paged";
import { api, asError } from "../native";
import { applyDemoFix, isDemoJob } from "../demo";
import { againOnOpen, type PlaceCommand, offerCommands, away, chooseBucket, prefix as storePrefix, copy, copyRows, endpoints, findingOnOpen, go, newRunAsked, openRun, paneOnOpen, openRunFile, reading, report, runsChanged, runList, runsTick, showInSidebar, showingRun, startDemo, useEndpoint } from "../store";
import type { Diagnosis, FixEdit, LogLine, Observation, RunInfo, RunView, StatusPick } from "../types";
import { FixEditDialog } from "../ui/fixedit";
import { ReplayDialog } from "../ui/compare";
import { iconSvg } from "../ui/icon";
import { Await, BREAK, Button, Empty, IconButton, More, Notice, PanelHeader, popupMenu, Recoverable, Segmented, RunSkeleton, SidePanel, SIZES, SPLIT_HANDLE, SPLIT_GAP, PANE, TEXT, windowFace, glideLayout } from "../ui/kit";
import { Toaster } from "../ui/toast";
import { paletteOpen } from "../ui/palette";
import { fileName, removeRun, rename, RenameDialog, runName, shareRun } from "../ui/manage";
import { rememberedSize } from "../ui/sizes";
import { linesOf, OperationDetail, OperationsTable, OutputTable, RecordingNote, RunHeader, RunList } from "../ui/runparts";
import { Diagnoses, Elsewhere, diagnosesOf, findingMarks, FixDetail, headOf, operationsRows, placeOf, runMeta, sharedFolder, storeFixOf } from "../ui/runview";
import { AskAgent, reviewsKept } from "../ui/askagent";
import { ReviewLine } from "../ui/review";
import { episodeTitle } from "../phrases";
import { heldByCheck, programOf, ranCommand, unjudgedSaid } from "../ui/runview";
import { HistoryPane, scenarioLabel } from "../ui/history";
import { TrialDialog, trialsKept } from "../ui/trial";
import { ConfirmRunDialog } from "../ui/external";
import type { Confirmed } from "../types";
import { sinceLastOf, statesOf } from "../ui/fixloop";
import { callerWords, latencyWords, statusWords, TimePane } from "../ui/profile";
import type { SignalId } from "../signals";
import { RestsOn, RunShape, SHAPE_STRIP, TICK_ROOM, faultMoments, began } from "../ui/plots";
import { RecordDetail } from "../ui/request";
import { type Range, rangeOnOpen, rangeParam, shownRange } from "../range";
import { busy, lastRun, recordingPath, running, runAgain, stop, stoppable, stoppedRun } from "../run";
import { NewRun, NoRequests, ProgramTerminal } from "./Run";

type Pane = "operations" | "output" | "time" | "runs";

const program = programOf;
/** How often a run's file written by another program (`sonde run -o`, an agent's) is looked at: a stat, never a read. */
const FOLLOW_MS = 1500;

/** How many operations "Copy operations as a table" takes: what a paste into a sheet or a ticket holds well. */
const COPY_ROWS = 20000;
/** The budget a run's program has in its project's sonde.toml (null: none, or no folder to find it from). */
const budgetOf = (path: string) => {
  try {
    return api.runs.budget(path);
  } catch {
    return null;
  }
};
/** The inspector's width, as the user leaves it. */
const inspectorWidth = rememberedSize("runs.inspector", PANE.inspector);

/** One run: its figures, its operations (and output), the inspector, and what can be done with it. */

/** Showing a file where the system's file manager has it, in its name: Finder, Explorer, the file manager. */
export const revealLabel = () => (platform.os === "macos" ? t("runs.revealMac") : platform.os === "windows" ? t("runs.revealWindows") : t("runs.revealFiles"));

export function RunPane(props: { path: string; others: () => RunInfo[]; tick: () => number; onOpen?: (p: string) => void; inWindow?: boolean; /** shown only because it is the newest, not because anyone opened it */ passing?: boolean }) {
  // read here, whatever way led here: an empty run is not tidied away under its reader.
  // The newest run shown on a visit to the place was not opened by anyone: a run
  // the toast said was not kept is not kept by passing it
  if (!props.passing) reading(props.path);
  const op = signal<number | null>(null);
  const rec = signal<number | null>(null);
  const opHighlight = signal<number[]>([]);
  const outHighlight = signal<number[]>([]);
  // the diagnosis chosen, by its id (a live run's are ranked again as it grows: a place would name another): its
  // operations narrowed, its fix in the inspector
  const filter = signal<string | null>(null);
  // a kind of request chosen (Group by's row, the Time pane's by-kind table): the operations that sent one
  const kind = signal<string | null>(null);
  // a row of the statuses, a bar of the latency's histogram, a row of the prefixes (the Time pane's): the operations
  // that got that answer, sent a request that took that long, went under that prefix
  const status = signal<StatusPick | null>(null);
  const latency = signal<[number, number | null] | null>(null);
  const prefix = signal<string | null>(null);
  // a caller chosen (Group by's row, a finding's line of code, a request's): the operations it sent a request of
  const caller = signal<string | null>(null);
  // the run History compares this one with, where a link asked for one (a replay); none: the run before
  const against = signal<string | null>(null);
  const replaying = signal(false);
  const tryingFaults = signal(false);
  // the scenarios the trial dialog ticks at first (History's "Run trials again": what did not survive); none: every one
  const trialOnly = signal<string[] | undefined>(undefined);
  // the agent's claims, open
  const reviewOpen = signal(false);
  // a run from elsewhere, asked to run again: its command and folder, asked about before anything starts
  const askAgain = signal<Confirmed | null>(null);
  // a signal pressed in the header: the Time pane, on its chart
  const reveal = signal<{ id: SignalId | "premises"; n: number } | null>(null);
  const showSignal = (id: SignalId | "premises") => batch(() => (reveal.set({ id, n: (reveal()?.n ?? 0) + 1 }), pane.set("time")));
  let opsRef: DataTableRef | undefined;
  let outRef: DataTableRef | undefined;

  // its file written again by another program (`-o`) and read again here: each time, one more
  const reloads = signal(0);
  // read again as it grows, when a trial of it ends (what broke is among its findings), and when its file is another
  const read = analysis(() => props.path, () => `${props.tick()}:${trialsKept()}:${reviewsKept()}:${reloads()}`);
  const view = read.view;
  // the run against its program's run before: its findings' states, what was fixed (read again with the file)
  const since = sinceLastOf(() => props.path, () => recordingPath() === props.path, reloads);
  // a trial's run: the clean run it is judged against, for the Time pane to draw it over
  const clean = analysis(() => view()?.trial?.clean ?? null);
  // the program's budget, for the Time pane's lines: read once per run shown
  const budget = computed(() => budgetOf(props.path));
  // this pane's own size (in a run's window too, where windowSize() is the main window's)
  const box = signal({ w: 1000, h: 760 });
  // its output, read off the interface's thread (a large run is read whole the first time), again as it grows
  const linesRead = resource(
    computed(() => `${props.tick()}:${reloads()}\n${props.path}`),
    async () => {
      const path = untracked(() => props.path);
      // (read while the program still ran: more may come)
      const ran = untracked(() => recordingPath() === path);
      try {
        return { path, ran, lines: await api.runs.logLines(path) };
      } catch {
        return { path, ran, lines: [] as LogLine[] };
      }
    },
  );
  const lines = (): LogLine[] => {
    const r = linesRead();
    return r && r.path === props.path ? r.lines : [];
  };
  // whether it has any (a boolean: what is drawn does not follow every line that arrives); its view says so before
  // its lines are read, so its Output tab is there from the first frame
  const hasOutput = computed(() => lines().length > 0 || !!view()?.output);
  // recorded now (a program, the demo's job, Record…): its terminal (or what to point an application at) stands
  // where its output will
  const live = () => recordingPath() === props.path;
  // a run opens on its operations; a program running now on its Output, its terminal
  const pane = signal<Pane>(untracked(live) ? "output" : "operations");
  // the program's run before this one, read once the Time pane shows (not a trial's: it has its clean run): its median
  // under this one's
  const before = analysis(() => (pane() === "time" && !view()?.trial ? (since()?.previous ?? null) : null));
  // Stop pressed on it: what it did up to then, to diagnose — its operations and findings, not its terminal
  effect(() => {
    if (!live() && stoppedRun() === props.path) untracked(() => batch(() => (pane() === "output" && pane.set("operations"), stoppedRun.set(null))));
  });
  // a program that ended here with something to say: its findings, as Stop shows them; one with none stays where it
  // is (its output). Judged once, on the run read whole after its end (a finished file has its version, `stamp`)
  let endedHere = false;
  effect(() => {
    if (live()) return void (endedHere = true);
    const v = view();
    if (!endedHere || !v?.stamp) return;
    endedHere = false;
    if (diagnosesOf(v).length > 0) untracked(() => pane() === "output" && pane.set("operations"));
  });
  // a run with no output (a program that ended having printed nothing) has no Output to stay on: once its lines are
  // read after it ended (not before: a read while it ran, or one under way as it ends, says nothing of its last lines)
  effect(() => {
    const r = linesRead();
    if (pane() === "output" && !live() && r && r.path === props.path && !r.ran && r.lines.length === 0 && !linesRead.loading()) untracked(() => pane.set("operations"));
  });
  // a trial tried again: its fresh run, on its runs
  effect(() => {
    const o = paneOnOpen();
    if (o && o.path === props.path) untracked(() => batch(() => (pane.set(o.pane), paneOnOpen.set(null))));
  });
  // the demo's run: its first diagnosis chosen, its line of code and its fix in the inspector
  effect(() => {
    const o = findingOnOpen();
    const v = view();
    // (once the run is read with it: read while it was still recorded it may have none yet)
    if (o && v && o.path === props.path && o.index < diagnosesOf(v).length) untracked(() => batch(() => (filter.set(diagnosesOf(v)[o.index].id), findingOnOpen.set(null))));
  });
  // (a run with no finding there opens on all its operations: what it asked goes with its pane)
  cleanup(() => untracked(findingOnOpen)?.path === props.path && findingOnOpen.set(null));
  cleanup(() => untracked(againOnOpen) === props.path && againOnOpen.set(null));
  /** The place of the diagnosis chosen among the run's, while the run has it. */
  const chosenAt = (): number | null => {
    const v = view();
    const id = filter();
    const i = v && id !== null ? diagnosesOf(v).findIndex((d) => d.id === id) : -1;
    return i < 0 ? null : i;
  };
  /** The diagnosis chosen, while the run has it. */
  const diagnosis = () => {
    const i = chosenAt();
    return i === null ? null : (diagnosesOf(view()!)[i] ?? null);
  };
  // a chosen diagnosis the run no longer has (read again, it is found no more): let go
  effect(() => {
    if (view() && filter() !== null && chosenAt() === null) untracked(() => filter.set(null));
  });
  /** Chooses the diagnosis at `i` among the run's (none: lets it go), and shows its fix. */
  const chooseDiagnosis = (i: number | null) => {
    const v = untracked(view);
    batch(() => (filter.set(v && i !== null ? (diagnosesOf(v)[i]?.id ?? null) : null), op.set(null), rec.set(null), opHighlight.set([])));
  };
  // the chosen finding's setting fix, where it is one exact edit of a file in the program's folder (Rust says none for
  // a run recorded elsewhere; the demo's Apply changes its code)
  // (read again once an edit is closed: the file is not what it was)
  const edits = signal(0);
  const editKey = computed(() => {
    const v = view();
    const d = diagnosis();
    const o = v && d ? headOf(v, d) : undefined;
    return v && o?.identity && !v.external && !isDemoJob(v) && o.fixes?.some((f) => f.setting?.where) ? JSON.stringify([edits(), props.path, o.identity]) : "";
  });
  const editPlan = resource(editKey, async () => {
    const key = untracked(editKey);
    if (!key) return null;
    const [, path, identity] = JSON.parse(key) as [number, string, string];
    try {
      const edit = await api.runs.fixPlan(path, identity);
      return edit ? { key, identity, edit } : null;
    } catch {
      return null;
    }
  });
  const edit = () => {
    const p = editPlan();
    return p && p.key === editKey() ? p : null;
  };
  // the edit asked for: shown, then made or not
  const editing = signal<{ identity: string; edit: FixEdit } | null>(null);
  /** The finding whose operations the chosen diagnosis narrows the table to: its headline, when it has any. */
  const narrowedTo = (): number | null => {
    const v = view();
    const d = diagnosis();
    const o = v && d ? headOf(v, d) : undefined;
    return d && o && (o.operationsTotal ?? o.operations.length) > 0 ? d.findings[0] : null;
  };
  // a link with a stretch of time: the Time pane, over it
  const linkRange = signal<Range | null>(null);
  effect(() => {
    const o = rangeOnOpen();
    if (o && o.name === fileName(props.path)) untracked(() => batch(() => (linkRange.set(o.range), pane.set("time"), rangeOnOpen.set(null))));
  });

  /** A link to this run, over the stretch its Time pane shows (when one is chosen there). */
  const link = () => {
    const r = pane() === "time" ? (shownRange()[props.path] ?? null) : null;
    const q = r ? rangeParam(r) : "";
    // one of the runs folder by its name; any other file by its path
    return info() ? `sonde://run/${encodeURIComponent(fileName(props.path))}${q ? `?${q}` : ""}` : `sonde://open?path=${encodeURIComponent(props.path)}${q ? `&${q}` : ""}`;
  };

  // its operations: the first page with the view, the rest in pages as the table scrolls,
  // sorted and narrowed where they are kept (a run of a hundred thousand is never whole here)
  // (each ask names the version of the file the view is of: one written again since is refused, and read again)
  const source = pagedOperations(() => props.path, view, { stamp: () => (live() ? null : (view()?.stamp ?? null)), onChanged: () => void Promise.resolve().then(fileMoved) });
  // the operation chosen, whole (every request's id): read once per choice, and again when the run is
  const episode = computed(() => {
    const i = op();
    return i === null || !view() ? null : source.episode(i);
  });
  // read once per request chosen, off the interface's thread (a large run's from its file):
  // the inspector asks for it in several places
  const recordRead = resource(
    () => {
      const id = rec();
      return id === null ? false : ([id] as const);
    },
    async ([id]) => {
      try {
        return { id, record: await api.runs.record(props.path, id) };
      } catch (e) {
        report(e);
        return { id, record: null };
      }
    },
  );
  const record = () => {
    const id = rec();
    const r = recordRead();
    return id !== null && r?.id === id ? r.record : null;
  };
  /** The run's one selection of time: a stretch of its slices (first and last), picked on the
   * Operations strip (a slice) or on the Time pane's timeline (two presses) — the same on both. */
  const stretch = signal<[number, number] | null>(null);
  // a live run's slices change length as it grows: a picked one would point at another time
  let binMs: number | undefined;
  effect(() => {
    const b = view()?.profile?.binMs;
    if (binMs !== undefined && b !== binMs) untracked(() => stretch.set(null));
    binMs = b;
  });
  /** A failure bar pressed on the Time pane: the operations that failed in its slice (ms from the run's start). */
  const failedIn = signal<[number, number] | null>(null);
  /** The stretch as the time it covers, from the run's start (a failure bar's slice, while one is pressed). */
  const window = (): [number, number] | null => {
    const v = view();
    const z = stretch();
    if (failedIn()) return failedIn();
    if (!v || z === null || !v.profile) return null;
    const a = v.profile.rate[z[0]]?.tMs ?? 0;
    return [a, (v.profile.rate[z[1]]?.tMs ?? a) + v.profile.binMs];
  };
  /** The one slice chosen, when the stretch is one. */
  const slice = () => {
    const z = stretch();
    return z && z[0] === z[1] ? z[0] : null;
  };
  /** The operations shown: all, those the chosen diagnosis is about, and those running in the chosen slice —
   * narrowed where they are kept, whatever order the table has them in. */
  effect(() => {
    const f = narrowedTo();
    const w = window();
    const k = kind();
    const failed = failedIn() !== null;
    const st = status();
    const lat = latency();
    const pre = prefix();
    const by = caller();
    untracked(() => {
      const { finding: _, slice: __, kind: ___, failed: ____, status: _st, latency: _lat, prefix: _pre, caller: _by, ...kept } = source.query();
      source.ask({
        ...kept,
        ...(f === null ? {} : { finding: f }),
        ...(w ? { slice: w } : {}),
        ...(k === null ? {} : { kind: k }),
        ...(failed ? { failed: true } : {}),
        ...(st ? { status: st } : {}),
        ...(lat ? { latency: lat } : {}),
        ...(pre === null ? {} : { prefix: pre }),
        ...(by === null ? {} : { caller: by }),
      });
    });
  });
  /** A caller pressed (Group by's row, a finding's line, a request's): the operations it sent a request of, on
   * Operations; pressed again, let go. */
  const chooseCaller = (place: string) => batch(() => (caller.set(caller() === place ? null : place), pane() !== "output" && pane.set("operations")));

  const chooseOperation = (i: number) => {
    // the inspector opening moves the table over, smoothly
    if (op() === null) glideLayout();
    op.set(i);
    rec.set(null);
    opHighlight.set([i]);
    const e = hasOutput() ? source.episode(i) : null;
    if (!e) return;
    const ls = linesOf(lines(), e);
    outHighlight.set(ls);
    if (ls.length) outRef?.scrollToRow(ls[0]);
  };
  const chooseLine = (i: number) => {
    const v = view();
    const line = lines()[i];
    outHighlight.set([i]);
    if (!v || !line) return;
    const ops = source.at(line.time);
    opHighlight.set(ops);
    if (ops.length) {
      op.set(ops[0]);
      rec.set(null);
      // the row as the table shows it: sorted by a column, it is not the operation's index
      const at = source.rowOf(ops[0]);
      if (at >= 0) opsRef?.select({ row: at });
    }
  };
  /** The chosen operation's row, in view: where the table shows it, sorted or narrowed. */
  const showOperation = () => {
    const i = op();
    if (i === null || !view()) return;
    const at = source.rowOf(i);
    if (at >= 0) opsRef?.scrollToRow(at);
  };
  /** A request pressed on a chart: its inspector, and the operation it belongs to chosen with
   * it — marked in the operations, its row in view when they show. */
  const chooseRequest = (id: number) => {
    const i = source.ownerOf(id) ?? -1;
    batch(() => {
      if (i >= 0) {
        op.set(i);
        opHighlight.set([i]);
      }
      rec.set(id);
    });
    showOperation();
  };
  /** Closes what the inspector shows: an operation or a request (back to the chosen diagnosis's fix, if one is
   * chosen), else the fix, letting the diagnosis go. */
  const closeInspector = () => {
    glideLayout();
    // at once: the inspector goes whole, not its request first and then what held it
    batch(() => {
      if (op() === null && rec() === null) filter.set(null);
      op.set(null);
      rec.set(null);
      opHighlight.set([]);
      outHighlight.set([]);
    });
  };

  const openWindow = () => openRunWindow(props.path);
  /** Another run from here (a trial's, the clean run's, a run of the trend): where this pane's holder shows it. */
  const open = (p: string) => (props.onOpen ? props.onOpen(p) : openRun.set(p));
  /** What sonde answered of a trial's requests: all of them said as such, else how many of how many. */
  const trialSaid = (v: RunView, run: string, scenario: string) => {
    const n = v.summary.requests;
    const answered = v.injected?.length ?? 0;
    return answered >= n ? t("trial.noteAll", { run, scenario, n: count(n) }) : t("trial.note", { run, scenario, answered: count(answered), n: count(n) });
  };
  /** A trial's run says so under its title, with the way back to the run it is a trial of. */
  const trialNote = (v: () => RunView) => (
    <If when={v().trial}>
      {(x) => (
        <Notice testID="trial-note" icon="flask-conical" text={trialSaid(v(), program(v().header.command) ?? x().of ?? "", scenarioLabel(x().scenario))}>
          <If when={x().clean}>
            <Button small variant="outline" icon="chevron-left" label={t("trial.openClean")} onPress={() => open(x().clean!)} testID="trial-open-clean" />
          </If>
        </Notice>
      )}
    </If>
  );

  /** The operation's commands: native menus where there are any. */
  const operationActions = (i: number): { label: string; icon: "copy" | "file" | "scroll-text" | "boxes"; run: () => void }[] => {
    const e = view() ? source.episode(i) : null;
    if (!e) return [];
    const targets = () => {
      try {
        return api.runs.records(props.path, e.records).map((r) => r.target);
      } catch {
        return [];
      }
    };
    return [
      { label: t("runs.copyTitle"), icon: "copy", run: () => copy(episodeTitle(e)) },
      { label: t("runs.copyKeys"), icon: "file", run: () => copy([...new Set(targets())].join("\n")) },
    ];
  };
  const operationMenu = (i: number) => {
    if (!view() || !isAvailable) return;
    chooseOperation(i);
    void popupMenu(operationActions(i));
  };
  let moreButton: ViewRef | undefined;
  const info = () => props.others().find((s) => s.path === props.path) ?? null;
  // the run's commands besides its one primary: behind ⋯, and in the menu bar's Run menu and the palette while it is
  // shown (one list: what one offers, the others do)
  const runCommands = (): PlaceCommand[] => {
    if (!view()) return [];
    const tryable = ranCommand(view()?.header.command) && !view()?.trial;
    const me = info();
    return [
      // the same command under faults is asked first what will run (a trial is no run of its own)
      ...(tryable ? [{ id: "run-try", label: t("trial.try"), icon: "flask-conical" as const, disabled: !!running(), run: () => batch(() => { trialOnly.set(undefined); tryingFaults.set(true); }) }] : []),
      // the same requests on another store: will it work there? (one level, in ⋯ and the palette)
      { id: "run-another", label: t("compare.another"), icon: "repeat-2" as const, disabled: !!running(), run: () => replaying.set(true) },
      // then what opens, copies or shares it
      { id: "run-window", label: t("runs.window"), icon: "app-window" as const, disabled: !!props.inWindow, separated: true, run: openWindow },
      { id: "run-share", label: t("runs.share"), icon: "share-2" as const, run: () => void shareRun(props.path) },
      // its file, where the system's file manager shows it (Finder, Explorer, Files)
      { id: "run-reveal", label: revealLabel(), icon: "folder-open" as const, run: () => void api.runs.reveal(props.path).catch(report) },
      { id: "run-copy-path", label: t("runs.copyPath"), icon: "copy" as const, run: () => copy(props.path) },
      // a link that opens it in sonde, over the stretch of time the Time pane shows
      { id: "run-copy-link", label: pane() === "time" && shownRange()[props.path] ? t("runs.copyLinkRange") : t("runs.copyLink"), icon: "link" as const, run: () => copy(link()) },
      // the operations as shown, for a ticket or a spreadsheet: in the order shown; figures as numbers in one unit (not
      // "840 ms" beside "2.35 s"); as many as a paste holds well (the rest are said to be left out). The table is there
      // only on its own pane
      {
        id: "run-copy-table",
        label: t("runs.copyTable"),
        icon: "copy" as const,
        disabled: pane() !== "operations",
        run: () => {
          const v = view();
          if (v)
            void source
              .first(COPY_ROWS)
              .then(({ rows, total }) => copyRows(operationsRows(v, rows), total > rows.length ? t("runs.copiedFirst", { n: rows.length, of: total }) : undefined))
              // (a file written again since: the pane reads it again, or says so)
              .catch((e) => void (asError(e).kind !== "changed" && report(e)));
        },
      },
      // a run written elsewhere (`-o`) is listed and opened here, never renamed or removed: its file is its writer's
      ...(me && !me.elsewhere
        ? [
            { id: "run-rename", label: t("runs.rename"), icon: "pencil" as const, separated: true, run: () => rename(me, props.inWindow ? props.path : null) },
            { id: "run-delete", label: t("runs.removeMenu"), icon: "trash" as const, disabled: me.live, run: () => void removeRun(me) },
          ]
        : []),
    ];
  };
  // (a run's own window has no palette)
  if (!props.inWindow) offerCommands(() => t("palette.run"), runCommands);
  const moreMenu = () => {
    if (!isAvailable) return;
    void popupMenu(
      [
        // where and when it ran, its commit and who sent its requests (the title's tooltip says it too)
        ...(view() ? ([{ label: runMeta(view()!), disabled: true }, { type: "separator" }] as MenuItem[]) : []),
        // (each run once this menu has closed: macOS shows no menu, Compare's, opened while one is closing)
        ...runCommands().flatMap((c, i): MenuItem[] => [...(c.separated && i > 0 ? [{ type: "separator" } as const] : []), { label: c.label, icon: iconSvg(c.icon), disabled: c.disabled, onSelect: () => setTimeout(() => c.run(moreButton), 0) }]),
      ],
      moreButton,
    );
  };

  const detail = (back: boolean) => (
    <If
      when={record()}
      else={
        <If when={episode()} else={<If when={diagnosis()} else={<Empty icon="list-filter" text={t("runs.pickOperation")} />}>{(d) => fix(d)}</If>}>
          {(e) => <OperationDetail path={props.path} episode={e()} shared={view()?.sharedNotes ?? []} onRecord={(id) => rec.set(id)} onBack={back ? () => op.set(null) : undefined} />}
        </If>
      }
    >
      {(r) => <RecordDetail path={props.path} record={r()} onBack={() => rec.set(null)} onRecord={chooseRequest} runStart={view()?.span?.start} onCaller={chooseCaller} caller={caller()} />}
    </If>
  );

  let opsAnchor: ViewRef | undefined;
  // (each part is given the view as an accessor and reads it where it draws: a live run's
  // pane is not rebuilt each second, so a stretch zoomed to or a finding chosen stays)
  const operations = (v: () => RunView) => (
    <View class="min-h-0 flex-1" ref={(r: ViewRef) => (opsAnchor = r)}>
      <OperationsTable view={v()} source={source} onSelect={chooseOperation} onContextMenu={isAvailable ? operationMenu : undefined} ref={(r) => ((opsRef = r), showOperation())} highlight={opHighlight()} inspecting={op() !== null} follow={props.others().some((x) => x.path === props.path && x.live)} />
    </View>
  );
  // the program's output: its terminal while it runs (a recording with no program: what to point one at), its lines
  // once it has ended
  const output = () => (
    <If when={live()} else={<OutputTable lines={lines()} onSelect={chooseLine} ref={(r) => (outRef = r)} highlight={outHighlight()} />}>
      <If when={running()?.kind === "record" ? running() : null} else={<ProgramTerminal />}>
        {(r) => <RecordingNote url={r().url ?? ""} exports={r().exports ?? ""} />}
      </If>
    </If>
  );

  const v0 = () => view();
  // a run of a program has runs (a trial is no run of its own: its verdict is on the run it is a trial of)
  const hasRuns = () => (ranCommand(v0()?.header.command) || !!since()?.previous) && !v0()?.trial;
  // the four tabs are there for every run, whatever it holds: one with nothing to show is
  // dimmed and says why, it does not go (and the others do not move)
  const panes = () => [
    { value: "operations", title: t("runs.operations"), icon: "list-filter" as const },
    // (Output where the run has output, or will: a run that ended with none never has any, and has no tab for it)
    ...(live() || hasOutput() ? [{ value: "output", title: t("runs.output"), icon: "scroll-text" as const }] : []),
    { value: "time", title: t("profile.pane"), icon: "chart-pie" as const },
    { value: "runs", title: t("history.pane"), icon: "clock" as const, disabled: !hasRuns() && !against(), why: t("runs.noRuns") },
  ];

  /** A finding whose fix is a tool of Buckets (incomplete uploads): that section, on the bucket and endpoint its requests went to. */
  const openStoreFix = async (o: Observation) => {
    const v = view();
    const to = storeFixOf(o);
    if (!v || !to) return;
    try {
      // the uploads' bucket, and the folder they share (the first of them, a few dozen at most, read)
      const firsts = o.operations.slice(0, 50).flatMap((i) => api.runs.episode(props.path, i)?.records.slice(0, 1) ?? []);
      const rows = firsts.length ? api.runs.records(props.path, firsts) : [];
      const place = rows.length ? placeOf(rows[0].target) : null;
      const under = rows.map((r) => placeOf(r.target)).filter((p) => p.bucket === place?.bucket);
      openInBuckets(to, place?.bucket ?? null, sharedFolder(under.map((p) => p.key)));
    } catch (e) {
      report(e);
    }
  };
  /** A section of Buckets, on the store the run went to, a bucket and a prefix of it. */
  const openInBuckets = (to: "multipart", b: string | null, under: string) => {
    const ep = view()?.header.endpoint;
    batch(() => {
      if (ep && (ep === "demo" || endpoints().some((e) => e.id === ep))) useEndpoint(ep);
      if (b) {
        chooseBucket(b);
        storePrefix.set(under);
      }
      go(to);
    });
  };

  const findings = (v: () => RunView) => (
    <Diagnoses
      view={v()}
      dense={dense()}
      // a narrow pane keeps the line for what was found; what it saves is in the inspector
      narrow={!roomy() || inspecting()}
      selected={chosenAt()}
      onSelect={(i) => {
        // the fix opening moves the table over, smoothly; an operation or a request shown gives way to it
        if (!inspecting()) glideLayout();
        chooseDiagnosis(i);
      }}
      states={statesOf(since())}
      // a short window keeps a few rows in view (the rest scroll): the operations need their rows
      maxHeight={box().h < BREAK.short ? SIZES.findingsShort : Math.max(SIZES.findingsLeast, Math.round(box().h * SIZES.findingsShare))}
    />
  );
  /** A diagnosis in the inspector: its fix, and what can be done with it. */
  const fixState = (d: Diagnosis) => {
    const id = headOf(view()!, d)?.identity;
    const f = id ? statesOf(since())[id] : undefined;
    return f && f.state !== "open" && f.state !== "fixed" && f.state !== "gone" ? f.state : null;
  };
  const fix = (d: () => Diagnosis) => (
    <FixDetail
      view={view()!}
      diagnosis={d()}
      state={fixState(d())}
      onStore={openStoreFix}
      // (a run a sonde.toml can hold: a file imported or a replay is held to no expect)
      onExpect={heldByCheck(view()!.header.command) ? (o) => copy(`${JSON.stringify(o.identity)} = ${JSON.stringify(t("expect.reason"))}`, t("expect.copied")) : undefined}
      onOpenCode={(place) => api.runs.openCode(props.path, place).catch(report)}
      // a line of the program (an imported log's requester): the operations it sent
      onCaller={chooseCaller}
      caller={caller()}
      requesters={!!view()!.requesters}
      // the demo's job: its fix applied to its code, and run again; a setting set in a file of the program's folder:
      // that line, shown first
      onApply={isDemoJob(view()) ? () => void applyDemoFix() : edit() ? () => editing.set({ identity: edit()!.identity, edit: edit()!.edit }) : undefined}
      applyLabel={isDemoJob(view()) ? undefined : t("fixEdit.open", { place: edit()?.edit.place ?? "" })}
    />
  );
  /** When: the run's requests over its time, full width, the findings' numbers where they begin; a press picks a slice. */
  const strip = (v: () => RunView) => (
    <If when={v().profile && box().h >= BREAK.short}>
      <RunShape strip axis profile={v().profile} slice={slice()} picked={stretch()} onSlice={(i) => (i === null ? stretch.set(null) : began(v().profile, i, i) && stretch.set([i, i]))} annotate marks={findingMarks(v())} faults={faultMoments(v().profile, v().injected)} injected={v().injected} class={`mt-3 ${TICK_ROOM} ${SHAPE_STRIP} w-full shrink-0`} />
    </If>
  );
  const body = (v: () => RunView) => {
    if (pane() === "time") return <TimePane view={v()} live={live()} splitOf={(by) => api.runs.split(props.path, by)} kind={kind()} onKind={(k) => batch(() => (kind.set(k), k !== null && pane.set("operations")))} status={status()} onStatus={(x) => batch(() => (status.set(x), x !== null && pane.set("operations")))} latency={latency()} onLatency={(x) => batch(() => (latency.set(x), x !== null && pane.set("operations")))} prefix={prefix()} onPrefix={(x) => batch(() => (prefix.set(x), x !== null && pane.set("operations")))} onCaller={chooseCaller} stretchOf={(a, b) => api.runs.stretch(props.path, a, b)} onRequest={chooseRequest} reveal={reveal()} clean={clean.view()} before={before.view()} change={v().trial ? null : (since()?.change ?? null)} budget={budget()} range={linkRange()} onFailures={(ms) => batch(() => (failedIn.set(ms), pane.set("operations")))} stretch={stretch()} onStretch={(z) => batch(() => (stretch.set(z), failedIn.set(null)))} onRange={(r) => shownRange.set({ ...shownRange(), [props.path]: r })} onAway={(a) => boardAway.set(a)} foldRoom={headerRoom()} onFinding={(i) => {
      // a saving's bar: its finding, its fix in the inspector, as the plan's row opens it
      if (!inspecting()) glideLayout();
      chooseDiagnosis(i);
    }} />;
    if (pane() === "runs" && !v().trial) return <HistoryPane path={props.path} onOpen={open} onTrials={(only) => batch(() => { trialOnly.set(only); tryingFaults.set(true); })} against={against() ?? since()?.previous ?? null} previous={since()?.previous ?? null} onAgainst={(p) => against.set(p)} />;
    // a run that ended having sent nothing, whichever way it was opened: how to point its program at sonde
    if (!live() && v().operationsTotal === 0) return <NoRequests command={v().header.command ?? ""} endpoint={v().header.endpoint} elsewhere={v().elsewhere} last={lastRun()?.path === props.path ? lastRun() : null} />;
    // Output: the program's output (its terminal, while it runs) beside the operations, each lighting up the other
    if (pane() === "output" && (live() || hasOutput()))
      return (
        <ResizablePanelGroup axis="horizontal" class="min-h-0 flex-1" handleClass={SPLIT_GAP} handleAccessibilityLabel={t("runs.resizeOutput")}>
          <ResizablePanel minSize={PANE.outputLeast}>
            <View class="flex-1 pr-2">{output()}</View>
          </ResizablePanel>
          <ResizablePanel minSize={PANE.outputLeast}>
            <View class="flex-1 pl-2">{operations(v)}</View>
          </ResizablePanel>
        </ResizablePanelGroup>
      );
    // Operations, on every run: when (the strip), what stands out, and the operations
    return (
      <View class="min-h-0 flex-1 gap-3">
        {strip(v)}
        <Elsewhere of={v().elsewhere} />
        {findings(v)}
        <If when={box().h >= BREAK.short}>
          <View class="flex-row flex-wrap items-center gap-2">
            <RestsOn why={v().why} onPress={() => showSignal("premises")} />
            <ReviewLine review={v().review} open={reviewOpen} />
            <If when={!live() && !v().trial}>
              {/* no finding is no word on what the data means: who can tell, beside it */}
              <If when={!v().review && v().operationsTotal > 0 && !diagnosesOf(v()).length}>
                <Text class={TEXT.note} testID="unjudged">{unjudgedSaid(v())}</Text>
              </If>
              <AskAgent path={props.path} again={!!v().review} onKept={() => reviewOpen.set(true)} />
            </If>
          </View>
        </If>
        {operations(v)}
      </View>
    );
  };

  // the run's command again; `confirmed`: the user's yes to it, for a run from elsewhere (Rust starts nothing of one
  // without, and says what to ask about: asked then, whatever this view took the run for)
  const again = async (confirmed: Confirmed | null) => {
    const h = view()?.header;
    if (!h?.command) return;
    if (!endpoints().some((e) => e.id === h.endpoint) && (h.endpoint !== "demo" || !(await startDemo()))) return;
    runAgain({ path: props.path, confirmed, onAsk: (ask) => askAgain.set(ask) }, h.command, h.endpoint, h.cwd);
  };
  const canAgain = () => {
    const v = view();
    return !!v && !live() && ranCommand(v.header.command) && !v.trial && (v.header.endpoint === "demo" || endpoints().some((e) => e.id === v.header.endpoint));
  };
  const pressAgain = () => {
    // one program at a time: a press while another runs says so, with its Stop
    if (running()) return busy();
    const h = view()!.header;
    // a run sonde did not record here: its command is someone else's, read whole and confirmed first
    if (view()!.external) return askAgain.set({ command: h.command!, cwd: h.cwd ?? null });
    void again(null);
  };
  // (asked from the notification of its end: once it is read, and the endpoints are known)
  effect(() => {
    if (againOnOpen() !== props.path || !canAgain()) return;
    againOnOpen.set(null);
    untracked(pressAgain);
  });
  const actions = () => (
    <View class="flex-row items-center gap-2">
      {/* the program running now: Stop, its one primary */}
      <If when={live() && stoppable(running())}>
        <Button small variant="destructive" icon="square" label={t("run.stop")} onPress={stop} testID="run-stop" />
      </If>
      {/* the program again, after a change: its new run opens, saying what changed since this one */}
      {/* the built-in demo is not saved: running a demo run again starts it */}
      <If when={canAgain()}>
        <Button
          small
          // one primary a screen: a diagnosis's Apply, while it shows, is; while anything is at work (a trial of this
          // run), its Stop is
          variant={applying() || running() ? "outline" : "primary"}
          icon="play"
          label={t("runs.runAgain")}
          onPress={pressAgain}
          testID="run-again"
        />
      </If>
      {/* one primary, and the rest behind ⋯ by their words (and in the palette): Try under faults, Compare…, On
          another store… — the command keeps its room */}
      <If when={isAvailable}>
        <IconButton ref={(r) => (moreButton = r)} icon="ellipsis" label={t("common.more")} hasPopup onPress={moreMenu} testID="run-more" />
      </If>
    </View>
  );

  /** What the Time pane's presses narrow the operations to, in words: a kind, an answer, a latency, a prefix. */
  const picked = () => {
    const st = status();
    const lat = latency();
    const by = caller();
    return [kind(), st ? statusWords(st) : null, lat ? latencyWords(lat) : null, prefix(), by !== null ? callerWords(by, !!view()?.requesters) : null].filter((x): x is string => !!x);
  };
  const filterNote = () => {
    const v = view();
    const f = narrowedTo();
    const w = window();
    const by = picked();
    if (!v || (f === null && !w && by.length === 0)) return null;
    const n = source.total();
    // what narrows them first, then how many of how many
    const of = t("runs.filtered", { n: count(n), of: count(v.operationsTotal) });
    return [...by, failedIn() ? t("runs.failedOnly") : null, w ? `${moment(w[0])} – ${moment(w[1])}` : null, of].filter(Boolean).join(" · ");
  };
  /** Lets go of everything that narrows the operations: the chip's ✕, Escape, the palette. */
  const clearFilter = () => batch(() => (filter.set(null), stretch.set(null), kind.set(null), failedIn.set(null), status.set(null), latency.set(null), prefix.set(null), caller.set(null)));
  const filtered = () => filterNote() !== null;
  // Escape lets it go where nothing else has Escape: no dialog, no inspector, no comparison open
  const escapes = () => filtered() && !inspecting() && !replaying() && !tryingFaults() && !askAgain() && !paletteOpen();
  // the inspector beside the run (over it, it is a sheet, with Escape its own): Escape closes it first
  const closes = () => beside() && inspecting() && !replaying() && !tryingFaults() && !askAgain() && !paletteOpen() && !editing();
  // (heard wherever the focus is, before a focused view's own Escape, and passed on to it: the operations table may
  // have it as a pane opens)
  keymap.bind("escape", () => untracked(() => void (closes() ? closeInspector() : escapes() && clearFilter())), { when: "always", passThrough: true, overFocused: true });

  // A run's file another program writes (`sonde run -o`, an agent's; any file opened from elsewhere), followed: its
  // version looked at every second or so while the window is there (a stat, never a read), and once it is another
  // that has stayed so and is whole, the run read again in place — where the reader is at rest; else said, with
  // its Reload. (The app's own run, recorded now, grows by its tick; one it finished does not change.)
  const follows = () => !live() && !view()?.trial && (!!view()?.external || !!info()?.elsewhere || !info());
  /** Nothing chosen, narrowed, grouped or open over the run: reading it again moves nothing under its reader. */
  const atRest = () => !filtered() && !inspecting() && !replaying() && !tryingFaults() && !askAgain() && !paletteOpen();
  /** The file is another than the view's, and not read again yet: said, with its Reload. */
  const moved = signal(false);
  /** Read again as many times as it is tried and still not shown (each reading failed, or gave the version before):
   * said, with its Reload, and not read again on its own until that is pressed. */
  const stuck = signal(false);
  // the version asked for last (a whole file's, `complete`), and one seen once, waiting to be seen again (a file still
  // being written moves on)
  let asked: string | null = null;
  let seen: string | null = null;
  // the version asked for and still not shown: asked again after `retry` milliseconds, each time twice as long, a few
  // times at most (each a reading asked, not a notice said). The versions are compared, not the views: a reading of the
  // run's tick or its trials that lands the version before is no answer, and a view of a file still written has none
  let askedAt = 0;
  let retry = 0;
  let tries = 0;
  const TRIES = 5;
  /** Reads the file again in place: what was asked for once the reading is in. */
  const reload = () =>
    batch(() => {
      moved.set(false);
      reloads.set(reloads() + 1);
    });
  /** Reload pressed: read again now, and followed afresh. */
  const reloadNow = () =>
    batch(() => {
      tries = 0;
      retry = FOLLOW_MS * 2;
      askedAt = Date.now();
      stuck.set(false);
      reload();
    });
  /** The file is another than the view's: read again where the reader is at rest, else said (with its Reload). */
  function fileMoved() {
    untracked(() => {
      askedAt = Date.now();
      if (stuck()) return void moved.set(true);
      if (!atRest()) return void moved.set(true);
      tries++;
      reload();
    });
  }
  const followTimer = setInterval(() => {
    if (away() || !untracked(follows)) return;
    // (a view of a file still written carries no version: the finished file is another)
    const v = untracked(view);
    if (!v) return;
    let now: { stamp: string; complete: boolean } | null = null;
    try {
      now = api.runs.stamp(props.path);
    } catch {
      return;
    }
    // (gone: the pane says so when it is next read; the version shown: nothing)
    if (!now || now.stamp === (v.stamp ?? null)) return void (seen = null);
    // asked for already and still not shown (a reading that failed or was lost, or gave the version before): asked
    // again past its backoff, while tries are left; then said, with its Reload
    if (now.stamp === asked) {
      seen = null;
      if (untracked(stuck) || Date.now() - askedAt < retry) return;
      if (tries >= TRIES) return void untracked(() => batch(() => (stuck.set(true), moved.set(true))));
      retry = Math.min(retry * 2, 60000);
      return void fileMoved();
    }
    // written again, whole, and still so a moment later: another version to read
    if (!now.complete || now.stamp !== seen) return void (seen = now.stamp);
    seen = null;
    asked = now.stamp;
    retry = FOLLOW_MS * 2;
    tries = 0;
    untracked(() => stuck.set(false));
    fileMoved();
  }, FOLLOW_MS);
  cleanup(() => clearInterval(followTimer));
  // read again: what was asked for is what is shown, and nothing waits to be said
  effect(() => {
    const v = view();
    if (v?.stamp && v.stamp === asked) untracked(() => batch(() => (moved.set(false), stuck.set(false))));
  });
  // a reading asked for that failed: said, with its Reload (not left showing the version before, saying nothing)
  effect(() => {
    if (read.error() && asked !== null && untracked(view)?.stamp !== asked) untracked(() => batch(() => (stuck.set(true), moved.set(true))));
  });
  // the reader back at rest (the filter let go, the inspector closed) with a newer file waiting: read it now
  effect(() => {
    if (moved() && atRest() && !stuck()) untracked(() => fileMoved());
  });
  // another version read in place: what was chosen in it by its place (a finding, an operation, a request, a stretch of
  // slices) would point at something else in this one, and is let go
  let shownStamp: string | undefined;
  effect(() => {
    const v = view();
    if (!v) return;
    const before = shownStamp;
    shownStamp = v.stamp;
    if (before && v.stamp && v.stamp !== before)
      untracked(() => batch(() => (filter.set(null), op.set(null), rec.set(null), stretch.set(null), failedIn.set(null), opHighlight.set([]), outHighlight.set([]))));
  });
  // (a run's own window has no palette)
  if (!props.inWindow)
    offerCommands(
      () => t("palette.run"),
      () => [
        ...(filtered() ? [{ id: "run-clear-filter", label: t("runs.clearFilter"), icon: "x" as const, run: clearFilter }] : []),
      ],
    );

  const chip = () => (
    <If when={filterNote()}>
      {(n) => (
        // what narrows the operations, and the press that lets it go
        <Button small variant="outline" icon="x" label={n()} tip={t("runs.clearFilter")} onPress={clearFilter} testID="clear-filter" />
      )}
    </If>
  );
  // on the Time pane, the same stretch of time as its one chip: every chart follows it, a press lets it go
  const timeChip = () => (
    <If when={window()}>
      {(w) => <Button small variant="outline" icon="x" label={`${moment(w()[0])} – ${moment(w()[1])}`} tip={t("timeline.unzoom")} onPress={() => stretch.set(null)} testID="clear-filter" />}
    </If>
  );
  const tabs = () => <Segmented testID="run-pane-mode" value={pane()} items={panes()} onChange={(p) => pane.set(p as Pane)} />;
  // how the program ended, where that is news: stopped, or an exit other than 0 (the run it ran as)
  const exitNote = () => (
    <If when={lastRun()?.path === props.path && (lastRun()!.killed || lastRun()!.exit !== 0) ? lastRun() : null}>
      {/* (stopped: a partial run, what the program did up to Stop) */}
      {(r) => <Notice testID="run-exit" tone="warn" text={r().killed ? t("run.stoppedNote") : t("run.exitNote", { code: `${r().exit ?? "?"}` })} />}
    </If>
  );
  // what the run is (its command, its figures), then what is shown of it:
  // the pane chosen takes all the room under its tabs
  const main = (v: () => RunView) => (
    <View class="min-h-0 flex-1">
      {/* (its height open: the room a fold gives the board, at most) */}
      <View class="shrink-0 px-4 pt-4" onLayout={(e) => untracked(folded) || headerRoom.set(Math.round(e.bounds.size.height))}>
        <RunHeader view={v()} actions={actions} onSignal={showSignal} since={v().trial ? null : since()} onHistory={hasRuns() ? () => pane.set("runs") : undefined} folded={folded()}>
          {trialNote(v)}
          {exitNote()}
          {/* its file written again by another program while the reader was at something: said, with the way to read it */}
          <If when={moved()}>
            <Notice testID="run-changed" icon="refresh-cw" text={t("runs.changedNote")}>
              <Button small variant="outline" icon="refresh-cw" label={t("runs.reload")} onPress={reloadNow} testID="run-reload" />
            </Notice>
          </If>
        </RunHeader>
      </View>
      {/* (what does not fit beside the tabs goes under them, never off the pane) */}
      <View class="shrink-0 flex-row flex-wrap items-center gap-x-3 gap-y-2 border-b border-border px-4 pb-3 pt-3">
        {tabs()}
        <View class="flex-1" />
        {/* what narrows the operations, said where they are */}
        {/* (on the Time pane: what its presses narrowed the operations to, else the stretch of time) */}
        <If when={pane() === "operations" || pane() === "output" || (pane() === "time" && picked().length > 0)} else={<If when={pane() === "time"}>{timeChip()}</If>}>
          {chip()}
        </If>
      </View>
      <View class="min-h-0 flex-1 px-4 pb-4 pt-3">
        {body(v)}
      </View>
    </View>
  );

  // a short pane's header folds to its command while the Time board is scrolled away from its top: the charts get
  // the room its headline and figures took (a third of the least window); back at the top, they are back
  const boardAway = signal(false);
  const headerRoom = signal(0);
  const folded = () => boardAway() && pane() === "time" && box().h < BREAK.short;
  // room for the inspector beside the operations, or it comes in from the edge
  const roomy = () => box().w >= BREAK.inspector;
  const inspecting = () => !!(episode() || record() || diagnosis());
  /** The inspector shows a diagnosis's Apply (the demo's job): the screen's one primary. */
  const applying = () => !episode() && !record() && !!diagnosis() && ((isDemoJob(view()) && !!headOf(view()!, diagnosis()!)?.fixes?.length) || !!edit());
  const inspectorTitle = () => (record() ? t("inspector.request") : episode() ? t("inspector.operation") : diagnosis() ? t("fix.title") : t("inspector.operation"));
  // the findings a line each, the one chosen in full, so the operations keep the room; a tall window has it for both
  const dense = () => box().h < BREAK.tall;
  // the inspector beside the run where there is room, from the edge where not; on Output (two columns already) from the edge
  const beside = () => roomy() && pane() !== "output";

  const inspector = () => (
    <View testID="inspector" class={`flex-1 bg-inspector ${beside() ? "border-l border-border" : ""}`}>
      <PanelHeader icon={record() ? "radio" : episode() || !diagnosis() ? "layers" : "sparkles"} title={inspectorTitle()} onClose={closeInspector} closeTestID="inspector-close">
        {/* the operation's commands, as its context menu has them: reached by the keyboard too */}
        <If when={!record() && op() !== null}>
          <More testID="operation-more" actions={() => (op() === null ? [] : operationActions(op()!))} />
        </If>
      </PanelHeader>
      <Scroll testID="inspector-scroll" class="flex-1" contentClass="p-4">
        {detail(false)}
      </Scroll>
    </View>
  );

  return (
    <View class="flex-1" testID="run-pane" onLayout={(e) => box.set({ w: Math.round(e.bounds.size.width), h: Math.round(e.bounds.size.height) })}>
      {/* being read (in outline), unreadable (why), or there */}
      <If
        when={view()}
        else={
          <If when={read.reading()} else={<Await loading={false} error={read.error() ?? t("runs.unreadable")} testID="run"><View /></Await>}>
            <RunSkeleton />
          </If>
        }
      >
        {(v) => (
            <If
              when={beside()}
              else={
                <View class="flex-1">
                  {main(v)}
                  <SidePanel open={inspecting()} onClose={closeInspector} size="narrow" label={inspectorTitle()} returnFocus={() => opsAnchor}>
                    {inspector()}
                  </SidePanel>
                </View>
              }
            >
              <ResizablePanelGroup axis="horizontal" class="flex-1" handleClass={SPLIT_HANDLE} handleAccessibilityLabel={t("runs.resizeInspector")}>
                <ResizablePanel minSize={PANE.runLeast}>{main(v)}</ResizablePanel>
                <If when={inspecting()}>
                  <ResizablePanel size={inspectorWidth.size()} onResize={inspectorWidth.onResize} minSize={PANE.inspectorLeast} maxSize={PANE.inspectorMost}>
                    {inspector()}
                  </ResizablePanel>
                </If>
              </ResizablePanelGroup>
            </If>
        )}
      </If>
      <FixEditDialog
        edit={editing()?.edit ?? null}
        path={props.path}
        identity={editing()?.identity ?? ""}
        onClose={() => batch(() => (editing.set(null), edits.set(edits() + 1)))}
        // the program again, its run saying what changed since this one: the finding fixed, or not
        onRunAgain={() => (running() ? busy() : void again(null))}
      />
      <If when={askAgain()}>
        {(ask) => (
          <ConfirmRunDialog
            ask={ask()}
            endpoint={view()?.header.endpoint}
            onClose={() => askAgain.set(null)}
            onConfirm={() => {
              const yes = ask();
              askAgain.set(null);
              void again(yes);
            }}
          />
        )}
      </If>
      <If when={tryingFaults()}>
        {/* started, the run's History follows it */}
        <TrialDialog path={props.path} only={trialOnly()} onClose={() => tryingFaults.set(false)} onStarted={() => pane.set("runs")} />
      </If>
      <ReplayDialog
        path={props.path}
        open={replaying()}
        onClose={() => replaying.set(false)}
        onDone={(replay) => {
          runsChanged();
          // the two compared on the run's History (a run's own window: the replay in the main window too)
          if (props.inWindow) props.onOpen?.(replay);
          batch(() => (against.set(replay), pane.set("runs")));
        }}
      />
    </View>
  );
}

const windowId = (path: string) => {
  let h = 2166136261;
  for (let i = 0; i < path.length; i++) h = Math.imul(h ^ path.charCodeAt(i), 16777619);
  return `run-${fileName(path)}-${(h >>> 0).toString(36)}`;
};

/** Opens a run in a window of its own, or brings its window forward: one
 * window per run, titled as the run is named everywhere. */
function openRunWindow(path: string) {
  const open = Window.get(windowId(path));
  if (open) {
    open.focus();
    return;
  }
  const me = api.runs.list().find((s) => s.path === path);
  Window.open(
    () => (
      // a pane that fails to draw says so in its window, and can try again
      <View class={`flex-1 ${windowFace()}`}>
        <Recoverable>
          <RunWindow path={path} />
        </Recoverable>
      </View>
    ),
    { id: windowId(path), title: me ? runName(me) : fileName(path), defaultSize: { width: 1100, height: 720 }, restoreBounds: true },
  );
}

/** The list a second later, while a run is live: its row's count from the recording (no folder read each
 * second); the whole list read again once it has ended. */
function withLive(list: RunInfo[]): RunInfo[] {
  const now = api.runs.current();
  if (!now) return api.runs.list();
  return list.map((s) => (s.live && s.path === now.path ? { ...s, requests: now.requests } : s));
}

/** A run in a window of its own: it grows while live, says what it did
 * here (its own toasts and rename), and opens another run in the main
 * window. Its title follows the run's name; it closes when its run
 * is deleted. */
function RunWindow(props: { path: string }) {
  const tick = signal(0);
  const others = signal<RunInfo[]>(untracked(runList));
  const timer = setInterval(() => {
    if (away() || !others().some((s) => s.path === props.path && s.live)) return;
    others.set(withLive(others()));
    tick.set(tick() + 1);
  }, 1000);
  cleanup(() => clearInterval(timer));
  effect(() => {
    const list = runList();
    untracked(() => others.set(list));
  });
  // it was there when the window opened: gone from the list, it was deleted
  let seen = false;
  effect(() => {
    const me = others().find((s) => s.path === props.path);
    untracked(() => {
      try {
        const w = Window.get(windowId(props.path));
        if (me) {
          seen = true;
          w?.set({ title: runName(me) });
        } else if (seen) w?.close();
      } catch {
        // no windows here
      }
    });
  });
  return (
    <View class="flex-1 bg-background">
      <RenameDialog window={props.path} />
      <RunPane
        path={props.path}
        others={others}
        tick={tick}
        inWindow
        onOpen={(p) => {
          openRun.set(p);
          go("runs");
        }}
      />
      <Toaster />
    </View>
  );
}

/** What the place was showing, kept while another place is on screen: the run chosen. */
const selected = signal<string | null>(null);

export function Runs() {
  const runs = signal<RunInfo[]>(untracked(runList));
  // the newest run of each program past its baseline: marked on its row (what v21's program list said)
  const past = resource(
    () => [runsTick(), runs().length] as const,
    async () => {
      try {
        return new Set((await api.runs.programs()).filter((p) => p.regressed && p.latest).map((p) => p.latest!));
      } catch {
        return new Set<string>();
      }
    },
  );
  // the run asked for, else the one it showed last, else none: the command bar
  // (a program started from the bar is shown in passing: nobody opened it, so its run is not held as read, and one
  // that sent nothing is not kept)
  let passing: string | null = null;
  untracked(() => {
    const was = selected();
    selected.set(openRun() ?? (was && runs().some((s) => s.path === was) ? was : null));
  });
  // a new run asked for (⌘N, the sidebar's Runs pressed here): the command bar, whatever run was shown
  effect(() => {
    if (newRunAsked()) untracked(() => batch(() => (selected.set(null), newRunAsked.set(false))));
  });
  const choose = (p: string | null) => {
    if (p === passing && p !== null) {
      // chosen now: read from here on
      passing = null;
      reading(p);
    }
    selected.set(p);
  };
  const tick = signal(0);

  // another place asked for a run (a run that ended, the palette, the sidebar)
  effect(() => {
    const p = openRun();
    if (!p) return;
    untracked(() => {
      runs.set(api.runs.list());
      if (p === recordingPath()) passing = p;
      selected.set(p);
      openRun.set(null);
    });
  });
  // the list changed elsewhere (as it first stands it is the one read above, or the newer one a run asked for read: not
  // put back over that)
  let first = true;
  effect(() => {
    const list = runList();
    if (first) return void (first = false);
    untracked(() => runs.set(list));
  });
  // a live run grows: follow it
  const timer = setInterval(() => {
    if (!away() && runs().some((s) => s.live)) {
      runs.set(withLive(runs()));
      tick.set(tick() + 1);
    }
  }, 1000);
  cleanup(() => clearInterval(timer));

  const openInWindow = openRunWindow;
  const remove = async (s: RunInfo) => {
    const list = runs();
    const at = list.findIndex((x) => x.path === s.path);
    // the one after it takes its place, before the list changes
    await removeRun(s, () => {
      if (selected() === s.path) selected.set(list[at + 1]?.path ?? list[at - 1]?.path ?? null);
    });
    runs.set(api.runs.list());
  };
  const rowMenu = (s: RunInfo, at?: { x: number; y: number }) => {
    if (!isAvailable) return;
    void popupMenu(
      [
        { label: t("runs.window"), icon: iconSvg("app-window"), onSelect: () => openInWindow(s.path) },
        { label: t("runs.share"), icon: iconSvg("share-2"), onSelect: () => void shareRun(s.path) },
        { label: revealLabel(), icon: iconSvg("folder-open"), onSelect: () => void api.runs.reveal(s.path).catch(report) },
        { label: t("runs.copyPath"), icon: iconSvg("copy"), onSelect: () => copy(s.path) },
        // a run written elsewhere (`-o`) is listed and opened here, never renamed or removed: its file is its writer's
        ...(s.elsewhere
          ? []
          : ([
              { type: "separator" },
              { label: t("runs.rename"), icon: iconSvg("pencil"), onSelect: () => rename(s) },
              { label: t("runs.removeMenu"), icon: iconSvg("trash"), disabled: s.live, onSelect: () => void remove(s) },
            ] as MenuItem[])),
      ],
      at,
    );
  };
  // (the place's name is the row over it, and a run is found by ⌘K: no heading, no field)
  const list = () => (
    <View class="flex-1 pt-2">
      <If when={runs().length > 0} else={<Empty compact text={t("timeline.empty")} />}>
          <View class="min-h-0 flex-1 px-2">
          <RunList
            runs={runs()}
            past={past()}
            selected={selected()}
            onSelect={choose}
            onContextMenu={isAvailable ? rowMenu : undefined}
            actions={(s) => [
              { name: "window", label: t("runs.window"), run: () => openInWindow(s.path) },
              { name: "share", label: t("runs.share"), run: () => void shareRun(s.path) },
              ...(s.elsewhere ? [] : [{ name: "rename", label: t("runs.rename"), run: () => rename(s) }]),
              ...(s.live || s.elsewhere ? [] : [{ name: "delete", label: t("runs.removeMenu"), run: () => void remove(s) }]),
            ]}
          />
          </View>
      </If>
    </View>
  );
  const pane = (p: string) => (
    <RunPane
      path={p}
      passing={p === passing}
      others={runs}
      // only a live run is read again as it grows, and once more as it ends (its ticks count from 1, the ended run's 0)
      tick={() => (runs().some((s) => s.path === p && s.live) ? tick() + 1 : 0)}
      // another run asked for from this one (a trial's, a replay's, a run of the trend): shown
      onOpen={(np) => {
        runs.set(api.runs.list());
        selected.set(np);
      }}
    />
  );

  // a pane per run: another run gets a fresh one (no selection carried over)
  const keyed = () => (
    <Each of={selected() ? [selected()!] : []} key={(p) => p}>
      {(p) => pane(p())}
    </Each>
  );

  // a run removed elsewhere (its own pane's menu, a run that sent nothing not kept): back to the command bar
  // (a trial's run is in no list: it stays while the run it is a trial of names it)
  effect(() => {
    const p = selected();
    if (p && p !== recordingPath() && !runs().some((s) => s.path === p || s.trials?.some((x) => x.run === p))) untracked(() => selected.set(null));
  });

  // the runs are the sidebar's list while this place shows
  cleanup(showInSidebar("runs", list));
  // the run on screen: one that ends here needs no toast
  cleanup(showingRun(selected));

  return (
    <View class="flex-1" testID="screen-runs">
      <RenameDialog />
      {/* none chosen: the command bar; else the run */}
      <If when={selected()} else={<NewRun />}>
        {keyed()}
      </If>
    </View>
  );
}
