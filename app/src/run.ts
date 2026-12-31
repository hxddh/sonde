// What sonde has at work: one at a time — a program (from the command bar,
// a run's Run again), the demo's job, a trial of a run, or a recording with
// no program — outliving the screen that started it. A program's output is
// kept (the last 2 MB) so a terminal mounted later shows it from the start;
// listeners get what arrives after.

import { announce, batch, effect, lifecycle, Notifications, platform, signal } from "nsh";
import { isAvailable, Tray, Window } from "nsh/desktop";
import { t } from "./i18n";
import { api, asError } from "./native";
import { againOnOpen, area, findingOnOpen, go, notify, openRun, report, runsChanged, shownRun, wasRead } from "./store";
import type { Confirmed, RunEvent, RunResult } from "./types";
import { iconSvg } from "./ui/icon";
import { programOf, scrubCommand } from "./ui/runview";
import { toast } from "./ui/toast";

/** What is at work: `program` (the command bar, Run again), `demo` (the demo's job), `trial` (a run tried under
 * faults: `path` is the run it tries), `record` (Record…: no program, an address to point one at). */
export interface Running {
  kind: "program" | "demo" | "trial" | "record";
  command: string;
  /** its run, once it has begun */
  path: string | null;
  /** a recording's address, and what points an application at it */
  url?: string;
  exports?: string;
}

/** What is at work, or null: the one busy state. The toolbar's pill, the sidebar's dot, the Dock's progress,
 * the palette's and the tray's Stop, Run and Run again, and Updates all read it. */
export const running = signal<Running | null>(null);
/** Whether Stop ends what is at work (the demo's job plays to its end in a few seconds). */
export const stoppable = (r: Running | null) => !!r && r.kind !== "demo";
/** The run being recorded now (a program's, the demo's, a recording's; a trial's runs are its own). */
export const recordingPath = () => {
  const r = running();
  return r && r.kind !== "trial" ? r.path : null;
};
/** What is at work, in a word, as a sentence says it: its program (the demo's job: the Demo), or that it records. */
export const workName = (r: Running) => (r.kind === "record" ? t("run.recordingName") : (programOf(r.command) ?? scrubCommand(r.command)));

/** That something is at work, by its name ("python is at work: stop it first"). */
export function busyWords(r: Running | null): string {
  if (!r) return t("run.busyAny");
  const s = t("run.busy", { name: workName(r) });
  // (the app's own word starts the sentence: a capital; a program's name is as it is spelled)
  return r.kind === "record" ? s.charAt(0).toUpperCase() + s.slice(1) : s;
}

/** The question before quitting while `r` is at work: its title (Exit on Windows, as its menu says), what quitting
 * does to it (a trial cut short keeps nothing; a program's, the demo's or a recording's run is kept), and the
 * button that quits. For the quit and close dialogs. */
export function quitWords(r: Running, os: string = platform.os): { title: string; text: string; commit: string } {
  const exit = os === "windows";
  return {
    title: t(exit ? "app.exitTitle" : "app.quitTitle", { name: workName(r) }),
    text: t(r.kind === "trial" ? "app.quitTextTrial" : "app.quitText"),
    commit: t(exit ? "menu.exit" : "menu.quit"),
  };
}
/** How the last run ended. */
export const lastRun = signal<(RunResult & { command: string; killed: boolean; /** its recording is gone: not kept (it sent nothing), or deleted */ removed?: boolean; /** deleted by the user */ deleted?: boolean; endpoint: string }) | null>(null);

/** A run deleted: if it was the last one, it is no longer said to be. */
export function forgetRun(path: string) {
  const last = lastRun();
  if (last?.path === path) lastRun.set({ ...last, removed: true, deleted: true });
}
/** The newest command, for the field. */
export const command = signal("");
/** When the running program started (ms since the epoch). */
export const startedAt = signal<number | null>(null);

// While something is at work, the tray says so: a press brings the window back. Not on macOS, whose Dock icon says it
// already (its progress, its badge) and whose menu bar keeps an extra only where the user asked for one.
if (isAvailable && platform.os !== "macos") {
  effect(() => {
    const r = running();
    try {
      Tray.set(
        r
          ? {
              icon: iconSvg("circle-dot"),
              tooltip: t("run.trayTip", { command: workName(r) }),
              onClick: () => Window.get("main")?.show(),
              menu: [{ label: t("run.trayShow"), onSelect: () => Window.get("main")?.show() }, ...(stoppable(r) ? [{ label: t("run.stop"), onSelect: stop }] : [])],
            }
          : null,
      );
    } catch {
      // no tray on this desktop
    }
  });
}
export const cwd = signal("");

const MAX = 2 * 1024 * 1024;
let buffer = "";
let killed = false;
// Stop pressed before the program's run had begun: its run, once it has, is the one Stop ended
let stopBeforeStart = false;
const listeners = new Set<(data: string) => void>();

/** Everything the program printed, so far (up to 2 MB). */
export const output = () => buffer;

/** Calls `f` with each piece of output from now on; returns the unsubscribe. */
export function onOutput(f: (data: string) => void): () => void {
  listeners.add(f);
  return () => listeners.delete(f);
}

let size = { cols: 100, rows: 30 };
/** The terminal's size: told to the program when it runs. */
export function resize(cols: number, rows: number) {
  size = { cols, rows };
  if (running()) api.runs.resize(cols, rows);
}

async function tellTheUser(r: RunResult, cmd: string, killed: boolean) {
  try {
    const v = await api.runs.view(r.path);
    // a run that made no request leaves nothing to read: it is not kept, unless asked
    if (v.summary.requests === 0) {
      let keep = false;
      toast({ id: "run-empty", kind: "info", title: t("run.emptyNotKept"), action: t("run.keepEmpty"), onAction: () => (keep = true), duration: 8000 });
      setTimeout(() => {
        // kept, or opened meanwhile by any way in: never removed under its reader
        if (keep || wasRead(r.path)) return;
        void api.runs
          .remove(r.path)
          .then(() => {
            // nothing left to open
            const last = lastRun();
            if (last?.path === r.path) lastRun.set({ ...last, removed: true });
            runsChanged();
          })
          .catch(() => {
            // already gone
          });
      }, 8500);
      return;
    }
    const warnings = v.observations.filter((o) => o.level === "warn").length;
    const body = [t("run.bandRequests", { n: v.summary.requests }), t("figure.operationsN", { n: v.operationsTotal }), ...(warnings ? [t("run.toLook", { n: warnings })] : [])].join(" · ");
    const title = killed ? t("run.toastStopped", { command: programOf(cmd) ?? scrubCommand(cmd) }) : t("run.toastEnded", { command: programOf(cmd) ?? scrubCommand(cmd), code: String(r.exit ?? "?") });
    // read out to a screen reader wherever the focus is
    announce(`${title}. ${body}`);
    // its own view says it, while it is the run shown; anywhere else a toast does
    if (area() !== "runs" || shownRun() !== r.path)
      toast({
        id: "run-ended",
        kind: r.exit === 0 && !warnings ? "success" : "warning",
        title,
        description: body,
        action: t("run.toastOpen"),
        // this run, whatever ran since
        onAction: () => {
          openRun.set(r.path);
          go("runs");
        },
        duration: 8000,
      });
    // away from the window: a failed run asks for attention
    if (lifecycle() !== "active" && !killed && (r.exit !== 0 || warnings > 0)) {
      try {
        // a failure bounces until seen; warnings ask once
        Window.get("main")?.requestAttention({ critical: r.exit !== 0 && r.exit !== null });
      } catch {
        // no windows here
      }
    }
    // what is left to look at, on the Dock's icon or the taskbar button, until the window is back
    if (lifecycle() !== "active" && warnings > 0) await Notifications.setBadge(warnings).catch(() => {});
    // asked for when the run began (something the user did), not now
    if ((await Notifications.permission()) !== "granted") return;
    // the run in the id: pressed after the app was quit, it still opens that run
    // (what is worth doing next, where the system shows buttons; a press beside them opens the run)
    const actions = [...(v.diagnoses?.length ? [{ id: FINDINGS, label: t("run.notifyFindings") }] : []), { id: AGAIN, label: t("runs.runAgain") }];
    await Notifications.show({ id: `${NOTIFY}${r.path}`, title: t("run.notifyTitle", { command: programOf(cmd) ?? scrubCommand(cmd) }), body, actions });
    if (lifecycle() === "active") await Notifications.setBadge(0).catch(() => {});
  } catch {
    // no notifications here (an unbundled app): the screen says it
  }
}

/** A run to run again: its file (Rust reads the command there), and for a run from elsewhere the user's yes to its
 * command and folder (`confirmed`) and who asks for one where there is none (`onAsk`). */
export interface Again {
  path: string;
  confirmed: Confirmed | null;
  onAsk?: (ask: Confirmed) => void;
}

/** Runs a run's command again, on its endpoint, where it ran before: change the program, then its new run (the
 * newest, shown as it goes) says what the change did since the run before. The run is named by its file: what
 * runs is read from it in Rust, and a run sonde did not record here starts nothing until the user has confirmed
 * its exact command and folder (`again.onAsk` is told what to ask about). `cmd`, `endpoint` and `dir` are the
 * run's, for what the app says while it is at work. */
export function runAgain(again: Again, cmd: string, endpoint: string, dir?: string | null) {
  if (running() || !cmd.trim()) return;
  void launch("program", cmd, endpoint, dir ?? null, again);
}

/** A run asked for while another program runs: said, with its Stop (one program at a time). */
export function busy() {
  notify(busyWords(running()), stoppable(running()) ? { kind: "warning", action: t("run.stop"), onAction: stop } : { kind: "warning" });
}

/** Runs `cmd` against `endpoint` from the command bar (or a run's Run again), its requests recorded; whether it
 * started. */
export function start(cmd: string, endpoint: string): boolean {
  if (running() || !cmd.trim()) return false;
  void launch("program", cmd, endpoint, cwd() || null);
  return true;
}

/** Runs `cmd` (a program, or the demo's job) on `endpoint` in `dir`, recorded: the run is the newest in the list,
 * open there as it goes. Its result once it has ended; null when it did not start (said). */
export async function launch(kind: "program" | "demo", cmd: string, endpoint: string, dir: string | null, again?: Again): Promise<RunResult | null> {
  askToNotify();
  if (running()) return (busy(), null);
  // at work from the press: a second press starts nothing
  running.set({ kind, command: cmd, path: null });
  killed = false;
  stopBeforeStart = false;
  try {
    const onEvent = (e: RunEvent) => {
      if ("started" in e) {
        // the run before stays said until this one has begun
        buffer = "";
        batch(() => {
          // a run's command again is the newest command, once it has started (never one not yet confirmed)
          // (one with a secret its file hides is run as typed, but never put back with `…` in its place)
          if (again && !cmd.includes("…")) {
            command.set(cmd);
            cwd.set(dir ?? "");
          }
          lastRun.set(null);
          startedAt.set(Date.now());
          running.set({ kind, command: cmd, path: e.started.path });
          // the run is the newest in the list, and opens there as it goes
          openRun.set(e.started.path);
          // stopped as it started: it opens on what it did, as any run Stop ended (D-476)
          if (stopBeforeStart) stoppedRun.set(e.started.path);
          stopBeforeStart = false;
          runsChanged();
        });
      } else if ("data" in e) {
        buffer += e.data;
        if (buffer.length > MAX) {
          // cut at a line, so no escape sequence or surrogate pair is split
          const from = buffer.indexOf("\n", buffer.length - MAX);
          let at = from < 0 ? buffer.length - MAX : from + 1;
          // never start on the second half of a pair
          if (/[\udc00-\udfff]/.test(buffer[at] ?? "")) at += 1;
          buffer = buffer.slice(at);
        }
        for (const l of listeners) l(e.data);
      }
    };
    // a run again is named by its file: Rust reads what runs there, and holds a run from elsewhere to the user's yes
    const r = again ? await api.runs.runAgain(again.path, size.cols, size.rows, again.confirmed, onEvent) : await api.runs.run(cmd, dir, endpoint, "allow", size.cols, size.rows, onEvent);
    batch(() => {
      running.set(null);
      lastRun.set({ ...r, command: cmd, killed, endpoint });
    });
    runsChanged();
    // this run's own: a new run may start before the analysis is back
    void tellTheUser(r, cmd, killed);
    return r;
  } catch (e) {
    running.set(null);
    // a run from elsewhere, not confirmed (or not this command): asked about, with what Rust says would run
    const err = asError(e);
    if (again?.onAsk && err.kind === "confirm" && typeof err.command === "string") again.onAsk({ command: err.command, cwd: err.cwd ?? null });
    else report(e);
    return null;
  }
}

let stopRecordPending = false;

/** Records with no program (Record…): the recording is the newest run, open there as it goes, saying what to point
 * an application at; Stop ends it. Whether it began. */
export async function record(endpoint: string): Promise<boolean> {
  if (running()) return (busy(), false);
  stopRecordPending = false;
  running.set({ kind: "record", command: "", path: null });
  try {
    // what it may do: the [record] policy of the project in the command bar's folder, as for a program run there
    const v = await api.runs.start(endpoint, cwd() || null);
    batch(() => {
      running.set({ kind: "record", command: "", path: v.path, url: v.url, exports: v.exports });
      openRun.set(v.path);
      runsChanged();
    });
    if (stopRecordPending) {
      stopRecordPending = false;
      stoppedRun.set(v.path);
      void endRecording();
    }
    return true;
  } catch (e) {
    stopRecordPending = false;
    running.set(null);
    report(e);
    return false;
  }
}

/** The run Stop ended (a program's, a recording's), until its pane has turned from its terminal to what it did:
 * stopped to be diagnosed, it opens on its operations and findings. */
export const stoppedRun = signal<string | null>(null);

/** Ends what is at work: a program (one still starting, as soon as it runs: said "Stopped" only when it was), a
 * trial (which keeps nothing), a recording (its run, whole, stays open). */
export function stop() {
  const r = running();
  if (r?.kind === "record") {
    if (r.path === null) {
      stopRecordPending = true;
      return;
    }
    stoppedRun.set(r.path);
    return void endRecording();
  }
  if (api.runs.kill()) {
    killed = true;
    if (r?.kind === "program") {
      if (r.path === null) stopBeforeStart = true;
      else stoppedRun.set(r.path);
    }
  }
}

let ending = false;
async function endRecording() {
  if (ending) return;
  ending = true;
  let path: string | null = null;
  try {
    // (once the file is whole: what reads it next reads all of it)
    path = await api.runs.stop();
  } catch (e) {
    report(e);
  } finally {
    ending = false;
    if (running()?.kind === "record") running.set(null);
    runsChanged();
    if (path) openRun.set(path);
  }
}

/** Text typed into the program's terminal. */
export function input(data: string) {
  if (running()) api.runs.input(data);
}

const NOTIFY = "sonde-run:";
/** The buttons of a run's notification: its first finding, and its command once more. */
const FINDINGS = "findings";
const AGAIN = "again";

/** The first run asks once whether sonde may say when a run ends (the
 * system asks only when the user did something; starting a run is that). */
function askToNotify() {
  void Notifications.permission()
    .then((p) => (p === "default" ? Notifications.requestPermission() : p))
    .catch(() => {});
}

export function pressed(path: string, action: string | null | undefined, open: (path: string) => void) {
  batch(() => {
    if (action === FINDINGS) findingOnOpen.set({ path, index: 0 });
    if (action === AGAIN) againOnOpen.set(path);
    open(path);
  });
}

/** A pressed notification opens the run it told of (the one that
 * started the app too), its button on what it names; the badge goes as the window comes back. */
export function followNotifications(open: (path: string) => void) {
  try {
    Notifications.on("press", ({ id, action }) => {
      if (id.startsWith(NOTIFY)) pressed(id.slice(NOTIFY.length), action, open);
    });
  } catch {
    // no notifications here
  }
  effect(() => {
    if (lifecycle() === "active") void Notifications.setBadge(0).catch(() => {});
  });
}

/** The app is quitting: ends the program being recorded (and what it started)
 * and a running trial, and has the recording written as a finished run.
 * Resolves once the file is whole; the system waits 200 ms for it. A trial
 * cut short keeps nothing, as when it is stopped by hand. */
export async function endForQuit(): Promise<void> {
  try {
    await api.runs.quit();
  } catch {
    // nothing was being recorded, or the bridge has gone first: there is nothing left to end
  }
}
