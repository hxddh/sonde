// Typed access to sonde/native, and error parsing.

import { Listing, Runs, Sonde } from "sonde/native";
import { setScrubber } from "./command";
import type * as T from "./types";

// a command's secrets hidden by Rust's scrub, the one there is (command.ts shows what it gives back)
setScrubber((command) => Runs.scrubCommand(command) as string);

export { Listing, Runs, Sonde };

/** The structured error sonde/native rejects or throws with. */
export function asError(e: unknown): T.SondeError {
  // one of ours already (a press that says why: `report({ kind: "config", message })`), not "[object Object]"
  if (e && typeof e === "object" && !(e instanceof Error) && typeof (e as { message?: unknown }).message === "string") return e as T.SondeError;
  const message = e instanceof Error ? e.message : String(e);
  try {
    const v = JSON.parse(message);
    if (v && typeof v === "object" && "message" in v) return v as T.SondeError;
  } catch {
    // not JSON: a runtime error
  }
  return { kind: "runtime", message };
}

export const api = {
  endpoints: () => Sonde.endpoints() as T.EndpointView[],
  vendors: () => Sonde.vendors() as T.VendorInfo[],
  saveEndpoint: (input: Record<string, unknown>) => Sonde.saveEndpoint(input) as T.EndpointView,
  removeEndpoint: (id: string) => Sonde.removeEndpoint(id),
  importableProfiles: () => Sonde.importableProfiles() as T.EndpointView[],
  importProfiles: (names: string[]) => Sonde.importProfiles(names),
  testEndpoint: async (id: string) => (await Sonde.testEndpoint(id)) as T.ConnectivityReport,
  startDemo: async () => (await Sonde.startDemo()) as T.EndpointView,
  /** Why config.toml did not load, or null: while it stands there are no endpoints, default settings, and no save. */
  configError: () => (Sonde as unknown as { configError(): string | null }).configError(),
  /** Reads config.toml again; throws with why it still does not load. */
  reloadConfig: () => (Sonde as unknown as { reloadConfig(): void }).reloadConfig(),
  settings: () => Sonde.settings() as T.Settings,
  saveSettings: (s: T.Settings) => Sonde.saveSettings(s),
  paths: () => Sonde.paths() as Record<string, string>,
  /** `SONDE_NOW` (RFC 3339) where a test fixes the clock times are said against, else null (`clock.ts`). */
  fixedNow: () => (Sonde as unknown as { fixedNow(): string | null }).fixedNow(),
  buckets: async (ep: string) => (await Sonde.buckets(ep)) as T.BucketEntry[],
  objectDetail: async (ep: string, b: string, k: string, v?: string | null) => (await Sonde.objectDetail(ep, b, k, v ?? null)) as T.ObjectDetail,
  presign: (ep: string, b: string, k: string, secs: number) => Sonde.presign(ep, b, k, secs, null),
  download: (ep: string, b: string, k: string) => Sonde.download(ep, b, k),
  search: (ep: string, b: string, p: string, needle: string) => Sonde.search(ep, b, p, needle),
  jobs: () => Sonde.jobs() as T.JobInfo[],
  cancelJob: (id: string) => Sonde.cancelJob(id),
  /** Follows the engine instead of asking it on a timer: `request` with the
   * newest record's id as records come, `jobs` with the number running as
   * jobs change; each at once with the value now. Stops with the view that
   * called it, or with the function it returns. */
  on: ((event: string, listener: (v: number) => void) => Sonde.on(event, (v) => listener(v as number))) as (event: "jobs", listener: (v: number) => void) => () => void,
  mpuScan: (ep: string, b: string, p: string) => Sonde.mpuScan(ep, b, p),
  planAbort: (ep: string, b: string, rows: T.UploadRow[]) => Sonde.planAbort(ep, b, rows) as T.Plan,
  planLifecycle: async (ep: string, b: string, p: string, days: number) => (await Sonde.planLifecycle(ep, b, p, days)) as T.Plan,
  versioning: async (ep: string, b: string) => (await Sonde.versioning(ep, b)) as T.VersioningStatus,
  timeline: async (ep: string, b: string, k: string) => (await Sonde.timeline(ep, b, k)) as T.Timeline,
  planRestore: async (ep: string, b: string, k: string) => (await Sonde.planRestore(ep, b, k)) as T.Plan,
  planDeleteVersions: (ep: string, b: string, targets: { key: string; versionId: string; size: number | null }[]) => Sonde.planDeleteVersions(ep, b, targets) as T.Plan,
  executePlan: async (plan: string, confirmation: string) => (await Sonde.executePlan(plan, confirmation)) as T.Outcome,
  discardPlan: (plan: string) => Sonde.discardPlan(plan),
  auditLog: (n: number) => Sonde.auditLog(n) as T.AuditEntry[],
  duScan: (ep: string, b: string, p: string, mpu: boolean) => Sonde.duScan(ep, b, p, mpu),
  duCached: (ep: string, b: string, p: string) => Sonde.duCached(ep, b, p) as T.DuReport | null,
  duExport: (ep: string, b: string, p: string, format: "json" | "csv") => Sonde.duExport(ep, b, p, format),
  runs: {
    list: () => Runs.list() as T.RunInfo[],
    /** The programs run here, newest first, with their runs' trend. */
    programs: async () => (await Runs.programs()) as T.ProgramInfo[],
    /** A run as a window opens it: its totals, signals, profile and findings, and the first page of its operations. Read off the interface's thread. */
    view: async (path: string) => (await Runs.view(path)) as T.RunView,
    /** The requests that started in a stretch of it (ms from its first request's start), reckoned as a run of their own: what the Time pane's charts not drawn over time read while a stretch is chosen. Off the interface's thread. */
    stretch: async (path: string, fromMs: number, toMs: number) => (await Runs.stretch(path, fromMs, toMs)) as T.Stretch,
    /** A range of its operations, sorted and narrowed as the table asks. */
    /** `stamp`, here and in the four that follow: the view's (`RunView.stamp`), so that a file written again since
     * is refused (`kind: "changed"`) rather than read as the one shown; null for a run still recorded. */
    episodes: async (path: string, query: T.EpisodeQuery, stamp: string | null = null) => (await Runs.episodes(path, query, stamp)) as T.EpisodePage,
    /** One operation by its index, with every one of its requests' ids. */
    episode: (path: string, index: number, stamp: string | null = null) => Runs.episode(path, index, stamp) as T.EpisodeRow | null,
    /** The operation a request belongs to. */
    episodeOf: (path: string, recordId: number, stamp: string | null = null) => Runs.episodeOf(path, recordId, stamp),
    /** The row the table shows an operation at under a query; -1 where the query leaves it out. */
    episodeRow: (path: string, query: T.EpisodeQuery, index: number, stamp: string | null = null) => Runs.episodeRow(path, query, index, stamp),
    /** The operations running at a moment (at most 200), else the nearest one. */
    episodesAt: (path: string, time: string, stamp: string | null = null) => Runs.episodesAt(path, time, stamp) as number[],
    /** The version of a run's file there now, as a view's `stamp` says it, and whether the file is whole (a finished
     * run, or one ending on a complete line): a stat, never a read. Null where there is no file. */
    stamp: (path: string) => Runs.stamp(path) as { stamp: string; complete: boolean } | null,
    /** A range of the operations a finding is about (a view lists its first 200). */
    observationEpisodes: (path: string, observation: number, offset: number, limit: number) => Runs.observationEpisodes(path, observation, offset, limit) as number[],
    records: (path: string, ids: number[]) => Runs.records(path, ids) as T.RecordSummary[],
    /** The operations table split by a dimension (Group by), with its sentence. Read off the interface's thread. */
    split: async (path: string, by: T.SplitBy) => (await Runs.split(path, by)) as T.Split,
    /** Every request of one key, whatever its operation, in time order (the inspector's history). */
    keyHistory: async (path: string, bucket: string, key: string) => (await Runs.keyHistory(path, bucket, key)) as T.KeyRequest[],
    /** What a request is part of: the attempts of its SDK call, and how the ranged reads of its object covered it. Off the interface's thread. */
    requestContext: async (path: string, id: number) => (await Runs.requestContext(path, id)) as T.RequestContext,
    /** What to try when a command sent sonde nothing, as the CLI says it (its own client's way first). */
    noRequests: (command: string, endpoint: string) => Runs.noRequests(command, endpoint) as T.NoRequestsText,
    /** One request in full. Off the interface's thread (a large run's is read from its file). */
    record: async (path: string, id: number) => (await Runs.record(path, id)) as T.RequestRecord | null,
    /** A request as a command, written for a shell: this platform's unless one is named. */
    copy: (path: string, id: number, kind: "cli" | "curl", shell: "platform" | "sh" | "powershell" | "cmd" = "platform") => Runs.copy(path, id, kind, shell) as string | null,
    start: async (endpoint: string, cwd: string | null) => (await Runs.start(endpoint, cwd)) as T.RecordingView,
    current: () => Runs.current() as T.RecordingView | null,
    /** Stops the recording begun with no program: its run's path once the file is whole. */
    stop: async () => (await Runs.stop()) as string | null,
    example: () => Runs.example() as string,
    /** The budget the run's program has in its project's sonde.toml, for the charts' lines; null without one. */
    budget: (path: string) => Runs.budget(path) as T.ProjectBudget | null,
    import: (name: string, text: string) => Runs.import(name, text) as string,
    /** A run file or a log of traffic at a path added to the runs (one of them already: opened as it is). Off the interface's thread. */
    importPath: (path: string) => Runs.importPath(path) as Promise<string>,
    pick: (runsKind: string, trafficKind: string) => Runs.pick(runsKind, trafficKind) as Promise<string | null>,
    pickFolder: () => Runs.pickFolder() as Promise<string | null>,
    /** The demo's job, written afresh into its folder: the command that plays it on the demo store, and that folder. */
    demoJob: () => Runs.demoJob() as { command: string; cwd: string },
    /** The demo job's finding fixed in its file, as a person would change the code. */
    demoFix: () => Runs.demoFix() as boolean,
    /** A finding's setting fix as an edit of one line of the program's own file; null where it is no exact edit. Off
     * the interface's thread. */
    fixPlan: async (path: string, identity: string) => (await Runs.fixPlan(path, identity)) as T.FixEdit | null,
    /** The edit made, only as it was shown (its file, line, before and after) and while that line is still the before; its
     * `id` undoes it. Nothing of the file is kept. */
    fixApply: async (path: string, identity: string, e: T.FixEdit) => (await Runs.fixApply(path, identity, e.file, e.line, e.before, e.after)) as T.FixEdit,
    /** The edit made here by `fixApply` undone, while its line is still the one written. */
    fixUndo: (id: number) => Runs.fixUndo(id) as boolean,
    /** The sonde.toml History offers to write for a run, whole before and after (`before` null: a new file), as
     * `sonde check --init` writes it; null where none is offered. Off the interface's thread. */
    tomlPlan: async (path: string) => (await Runs.tomlPlan(path)) as T.TomlPlan | null,
    /** That sonde.toml written, only as it was shown (refused if the file changed since), in one step. */
    tomlWrite: async (path: string, p: T.TomlPlan) => (await Runs.tomlWrite(path, p.file, p.before, p.after)) as { file: string; place: string },
    /** The commands a folder likely runs, the likeliest first (none when nothing is found). */
    suggest: async (cwd: string) => (await Runs.suggest(cwd)) as T.SuggestedCommand[],
    openCode: (run: string, place: string) => Runs.openCode(run, place) as Promise<void>,
    rename: (path: string, title: string) => Runs.rename(path, title) as boolean,
    /** To the system's trash (deleted where there is none). */
    remove: (path: string) => Runs.remove(path) as Promise<boolean>,
    /** Shows a file or folder in the file manager. */
    reveal: (path: string) => Runs.reveal(path) as Promise<void>,
    share: async (path: string) => (await Runs.share(path)) as { file: string },
    openPage: (path: string) => Runs.openPage(path) as Promise<void>,
    run: (command: string, cwd: string | null, endpoint: string, policy: "allow" | "no-delete" | "read-only", cols: number, rows: number, onEvent: (e: T.RunEvent) => void) =>
      Runs.run(command, cwd, endpoint, policy, cols, rows, (e) => onEvent(e as T.RunEvent)) as Promise<T.RunResult>,
    /** A run's command again, in its folder, on its endpoint: read from the run's file in Rust. A run from elsewhere
     * (`RunView.external`) is refused (`kind: "confirm"`, with the command and folder to ask about) unless
     * `confirmed` is exactly those. */
    runAgain: (path: string, cols: number, rows: number, confirmed: T.Confirmed | null, onEvent: (e: T.RunEvent) => void) =>
      Runs.runAgain(path, cols, rows, confirmed, (e) => onEvent(e as T.RunEvent)) as Promise<T.RunResult>,
    input: (data: string) => Runs.input(data),
    resize: (cols: number, rows: number) => Runs.resize(cols, rows),
    kill: () => Runs.kill(),
    /** The app is quitting: the program being recorded and a running trial are ended, and the recording is written as a finished run, within the 200 ms a quitting app has. */
    quit: async () => (await Runs.quit()) as { program: boolean; trial: boolean; run: string | null },
    /** The case an agent would be given of a run, kept until it is asked with or let go. */
    reviewPlan: async (path: string, redact: boolean, folder: string | null, lang: string) => (await Runs.reviewPlan(path, redact, folder, lang)) as T.ReviewPlan,
    /** Asks an agent with the case that was shown; its answer, held to the recording, is kept with the run. */
    review: (id: number, command: string, onEvent: (e: { again: "facts" | "unread"; n?: number }) => void) => Runs.review(id, command, (e) => onEvent(e as { again: "facts" | "unread"; n?: number })) as Promise<T.ReviewAnswer>,
    reviewStop: () => Runs.reviewStop() as boolean,
    reviewForget: () => Runs.reviewForget(),
    /** What trying a run's program under faults would run, said before it runs; throws with why there is no trial. */
    trialPlan: (path: string) => Runs.trialPlan(path) as T.TrialPlan,
    /** The run's command again, once per scenario (`slowdown:3`: its first three attempts at each request), sonde answering in the store's place; `kill` cancels (and nothing is kept). A run from elsewhere wants `confirmed`, as `runAgain`. */
    trial: (path: string, scenarios: string[], policy: "allow" | "no-delete" | "read-only", samePlace: boolean, cols: number, rows: number, confirmed: T.Confirmed | null, onEvent: (e: T.TrialEvent) => void) =>
      Runs.trial(path, scenarios, policy, samePlace, cols, rows, confirmed, (e) => onEvent(e as T.TrialEvent)) as Promise<T.TrialResult>,
    /** Its output as timed lines. Off the interface's thread (a run not yet read is read whole). */
    logLines: async (path: string) => (await Runs.logLines(path)) as T.LogLine[],
    replayPlan: (path: string, endpoint: string) => Runs.replayPlan(path, endpoint),
    replay: (path: string, endpoint: string, prefix: string) => Runs.replay(path, endpoint, prefix),
    compare: async (a: string, b: string) => await Runs.compare(a, b),
    history: async (path: string) => (await Runs.history(path)) as T.ProgramHistory | null,
    setBaseline: (path: string, on: boolean) => Runs.setBaseline(path, on) as boolean,
    /** What the run's program relies on, and how each store it was replayed on answered; null where it was replayed on none. */
    coverage: async (path: string) => (await Runs.coverage(path)) as T.StoresTried | null,
    compareRuns: async (before: string, after: string) => (await Runs.compareRuns(before, after)) as T.RunChange,
    /** A run against its program's run before it: its findings with their state and measured savings; null for no run of a program. */
    sinceLast: async (path: string) => (await Runs.sinceLast(path)) as T.SinceLast | null,
    codeChange: async (before: string, after: string) => (await Runs.codeChange(before, after)) as T.CodeChange,
  },
};

/**
 * Follows a job until it ends: `onEvent` gets progress and partial results.
 * Cancels it when the calling component goes (call from a component body or
 * handler: the returned `cancel` also stops it).
 */
export function watch<R>(id: string, onEvent?: (e: T.JobEvent) => void): Promise<R> {
  return Sonde.watchJob(id, (e) => onEvent?.(e as T.JobEvent)) as Promise<R>;
}
