// Shared steps: go to a place, open the app on the demo endpoint.

import { type App, open as openEntry } from "nsh/test";
import host from "./host.env.json";

export const desktop = { platform: "macos" as const, width: 1280, height: 860 };

/** A test that runs a program (or sonde's demo job) while the app watches: on the system's clock, which the program is
 * on too. */
export const live = { ...desktop, clock: undefined };

/** Opens the app at the size `options` say (the desktop's, unless they say), on a clock its steps move: a scroll is
 * played at 60 frames a second, 10 points each, and then waited out for 100 ms, so on the system's clock 300 points of
 * the Time pane took 600 ms whatever they built, and a test that reached four charts half a minute of waiting. */
export function open(entry: string, options: Parameters<typeof openEntry>[1] = desktop): Promise<App> {
  return openEntry(entry, { clock: {}, ...options });
}

/** A file's URL as a file manager drops it: `file:///C:/a%20b/x.sonde` on Windows, `file:///tmp/x.sonde` elsewhere. */
export function fileUrl(path: string): string {
  const p = path.replace(/\\/g, "/");
  return `file://${/^[A-Za-z]:/.test(p) ? "/" : ""}${encodeURI(p)}`;
}

/** A wait for what the app does as fast as its machine lets it (a view made, a pane read), stretched on the machines
 * CI's runners are slowest on: macOS's and Windows' are shared and cold, and waits fixed at Linux's ten seconds failed
 * there with the app at work (scripts/ui-tests.sh says which machine: host.env.json). A bound, never a pause: a view
 * that comes at once ends the wait at once. */
export function slow(ms: number): number {
  return (host as { os?: string }).os === "macos" || (host as { os?: string }).os === "windows" ? ms * 3 : ms;
}

/** Whether the view `selector` names is gone or takes no input: a press it was given has been taken. One look that
 * cannot throw: between `shows` true and `enabled`, a view the press unmounts (Welcome, once its demo starts) is
 * gone, and `enabled` of a view that is gone throws "no view matches". Gone is moved on. */
export function goneOrBusy(app: App, selector: string): boolean {
  try {
    return !app.shows(selector) || !app.enabled(selector);
  } catch {
    return true;
  }
}

/** Whether `selector` is on screen and can be pressed: false, not a throw, while a list is made again and the view
 * is gone for a frame (a trial's row as its run's History reads the verdicts kept). */
export function pressable(app: App, selector: string): boolean {
  try {
    return app.shows(selector) && app.enabled(selector);
  } catch {
    return false;
  }
}

const STORE = ["browse", "capacity", "multipart"];
const SETTINGS = ["settings", "endpoints"];
const ACTIVITY = ["jobs", "audit"];

/** Goes to a place, or to a tab of one: Settings in a window of their own (⌘,), Activity from the edge (⌘⇧A),
 * Buckets' sections from the place's one row of sections; "run" is Runs with no run chosen, its command bar. */
export async function place(app: App, where: string) {
  const area = STORE.includes(where) ? "store" : SETTINGS.includes(where) ? "settings" : ACTIVITY.includes(where) ? "activity" : where;
  if (area === "settings") {
    await app.keyboard.press("mod+,");
    await app.waitFor("id:screen-settings-area");
    await app.press(`id:tab-${where}`);
    return;
  }
  // Buckets' sections, from its row of them
  if (area === "store") {
    // a narrow window folds the sidebar away
    if (!app.shows("id:nav-store")) await app.keyboard.press("mod+b");
    await app.press("id:nav-store");
    await app.press(`id:store-section-${where}`);
    await app.waitFor(`id:screen-${where}`);
    return;
  }
  if (area === "activity") {
    if (!app.shows("id:activity")) await app.keyboard.press("mod+shift+a");
    await app.waitFor("id:activity");
    await app.press(`id:activity-tab-${where}`);
    return;
  }
  if (!app.shows("id:nav-runs")) await app.keyboard.press("mod+b");
  // (pressed in Runs, Runs is a new run: the run shown stays unless one is asked for)
  if (!app.shows("id:screen-runs")) await app.press("id:nav-runs");
  // a new run: the command bar (Runs pressed again, in Runs)
  if (where === "run") {
    if (!app.shows("id:run-command")) await app.press("id:nav-runs");
    await app.waitFor("id:run-command");
  }
}

/** Opens the app, starts the demo, and goes to Store (selecting `bucket`). */
export async function withDemo(bucket?: string, options: Parameters<typeof open>[1] = desktop): Promise<App> {
  const app = await open("../App.tsx", options);
  await place(app, "endpoints");
  await openDemo(app);
  await app.waitFor("text:Demo (built-in)", { timeout: 10000 });
  await place(app, "browse");
  await app.waitFor("id:bucket-demo", { timeout: 10000 });
  if (bucket) await app.press(`id:bucket-${bucket}`);
  return app;
}

/** Runs the command in Run's field by the command bar's one Run. */
export async function runCommand(app: App) {
  // (the button follows the field a frame later)
  await app.waitUntil(() => app.enabled("id:run-start"), { timeout: 10000 });
  await app.press("id:run-start");
}

/** Waits for a run to show its own view in Runs (its header read off the interface's thread), its program ended. */
export async function runView(app: App) {
  await app.waitFor("id:run-pane", { timeout: 25000 });
  await app.waitFor("id:run-summary", { timeout: 10000 });
  // (a program started here: its run opens as it starts; read once it has ended)
  await app.waitFor("id:run-stop", { state: "gone", timeout: 60000 });
  await tabsStand(app);
}

/** Waits until an ended run's tabs stand where they stay. One that printed nothing loses its Output once its lines are
 * read, and the tabs after it move into its place: a press begun just then ends beside the tab and is none (53.0, one
 * run of the tests in ten under load). */
async function tabsStand(app: App) {
  await app.waitUntil(() => !(app.shows("id:run-pane-mode-output") && app.accessibility("id:run-pane-mode-output")?.selected && !app.shows("id:output")), { timeout: slow(10000) });
  const at = () => app.layout("id:run-pane-mode-runs")?.x;
  for (let n = 0, was = at(); n < 20; n++) {
    await app.wait(100);
    if (at() === was) return;
    was = at();
  }
}

/** Presses Run again and waits until the run it began is the one shown, ended. Its file is in the list before the app hears
 * that it has begun, and until then the run before stands there, ended, and takes a press meant for the new one (the
 * nightly's Windows, 2026-12-28; again in 53.0). What tells the two: from the press to the run's end something is at work,
 * and Run again is not the screen's primary. */
export async function againToItsEnd(app: App) {
  const { api } = await import("../src/native");
  const colour = () => (app.shows("id:run-again") ? (app.viewStyle("id:run-again")?.backgroundColor ?? null) : null);
  await app.waitUntil(() => colour() !== null, { timeout: 10000 });
  const [primary, before] = [colour(), api.runs.list().length];
  await app.press("id:run-again");
  await app.waitUntil(() => api.runs.list().length > before && colour() === primary && !app.shows("id:run-0 >> label:Live"), { timeout: slow(30000) });
  await tabsStand(app);
}

/** A run's command besides its one primary (Try under faults…, Compare… and its On another store…): behind its header's `⋯`,
 * by its words. */
export async function runAction(app: App, label: string) {
  // (the menu up before it is chosen from; pressed again if the header, settling, took the first press)
  for (let n = 0; n < 2 && !app.menu(); n++) {
    await app.press("id:run-more");
    await app.waitUntil(() => !!app.menu(), { timeout: 2000 }).catch(() => {});
  }
  await app.chooseMenuItem(label);
}

/** The words of the run header's `⋯` menu, the menu closed again. */
export async function runMenu(app: App): Promise<string[]> {
  await app.press("id:run-more");
  const labels = app.menu()?.map((m) => m.label) ?? [];
  await app.closeMenu();
  return labels;
}

/** The example run, from its door: the palette's (`zh`: the window is in Chinese). */
export async function openExample(app: App, zh = false) {
  await app.press("id:palette");
  await app.waitFor("id:palette-command");
  await app.type("id:palette-command", zh ? "示例" : "example");
  await app.press(zh ? "id:palette-dialog >> text:打开示例" : "id:palette-dialog >> text:Open the example");
}

/** The demo store, started from the palette (its one door after the welcome) where it is not the endpoint in use
 * yet (an earlier test in the same run may have made it so, and then the palette does not offer it). */
export async function openDemo(app: App) {
  // (the callers are on Endpoints: there the demo says when it is the one in use already)
  if (await app.waitFor("id:endpoint-demo >> text:In use", { timeout: 500 }).then(() => true, () => false)) return;
  await app.press("id:palette");
  await app.waitFor("id:palette-command");
  // the demo is among the endpoints, before it has started too: chosen, it starts (found by its own name: "demo"
  // finds every run on it too)
  await app.type("id:palette-command", "built-in");
  if (await app.waitFor("id:palette-dialog >> text:Demo (built-in)", { timeout: 2000 }).then(() => true, () => false)) {
    await app.press("id:palette-dialog >> text:Demo (built-in)");
    // (chosen, the palette closes)
    await app.waitFor("id:palette-command", { state: "gone", timeout: 2000 }).catch(() => {});
  }
  if (app.shows("id:palette-command")) await app.keyboard.press("escape");
}

/** A run's file, made up: `n` reads of 50 keys by boto3 on the demo, 5 ms apart from `created`, one in 97 not found,
 * and a line of output every fifth (`processed part 5`, …) — the text of a `.sonde` file, for `importRun`. With
 * `throttled`, every fifth read is refused 503 SlowDown instead (a warning: as many throttles as a check lets a run grow). */
export function runText(n: number, command: string, created: string, throttled = false): string {
  const t0 = Date.parse(created);
  const ua = "Boto3/1.34.0 md/Botocore#1.34.0 ua/2.0 os/linux lang/python#3.12";
  const lines = [JSON.stringify({ format: "sonde-run", version: 2, created, endpoint: "demo", url: "http://127.0.0.1:1/", region: "us-east-1", command, cwd: "/home/me/job" })];
  for (let i = 1; i <= n; i++) {
    const time = new Date(t0 + 5 * i).toISOString();
    const key = `data/part-${`${i % 50}`.padStart(4, "0")}.parquet`;
    const miss = i % 97 === 0;
    const slow = throttled && i % 5 === 0;
    lines.push(
      JSON.stringify({
        id: i, time, endpoint: "demo", kind: "GetObject", method: "GET", url: `http://127.0.0.1:1/demo/${key}`, bucket: "demo", key, query: [], status: slow ? 503 : miss ? 404 : 200,
        latencyMs: 2 + (i % 13) * 0.7, retries: 0, requestId: `R${i}`, hostId: "h", requestHeaders: [{ name: "user-agent", value: ua }],
        responseHeaders: [{ name: "content-length", value: miss ? "0" : "4096" }], requestBytes: 0, responseBytes: miss ? 0 : 4096, firstByteMs: 1,
      }),
    );
    if (i % 5 === 0) lines.push(JSON.stringify({ log: { time, text: `processed part ${i}\r\n` } }));
  }
  return `${lines.join("\n")}\n`;
}

/** Twelve hours of a store's access log, as its import is kept: a web service that reads two folders twice a minute, and
 * a nightly writer. The `changed` day, the writer never comes, and reads of one folder take ten times as long from the
 * fifth hour on. */
export function logText(created: string, changed = false): string {
  const t0 = Date.parse(created);
  const lines = [JSON.stringify({ format: "sonde-run", version: 3, created, endpoint: "demo", url: "", region: "", command: "logs of s3://demo/logs/", wholeSeconds: true })];
  let id = 0;
  const add = (at: number, role: string, kind: string, key: string, took: number) =>
    lines.push(
      JSON.stringify({
        id: ++id, time: new Date(t0 + at * 1000).toISOString(), endpoint: "demo", kind, method: kind === "PutObject" ? "PUT" : "GET", url: "", bucket: "shop", key, query: [], status: 200,
        latencyMs: took, retries: 0, requestId: `L${id}`, hostId: null, requestHeaders: [], responseHeaders: [], requestBytes: kind === "PutObject" ? 9000 : null, responseBytes: kind === "PutObject" ? 0 : 9000,
        firstByteMs: took - 2, requester: `arn:aws:sts::123456789012:assumed-role/${role}/i-${id % 3}`,
      }),
    );
  for (let i = 0; i < 12 * 60; i++) {
    const slow = changed && i >= 5 * 60;
    add(i * 60, "shop-web", "GetObject", `images/${i}.webp`, 20 + (i % 7));
    add(i * 60 + 30, "shop-web", "GetObject", `prices/${i}.json`, (20 + (i % 7)) * (slow ? 10 : 1));
    if (!changed && i % 10 === 0) add(i * 60 + 45, "shop-export", "PutObject", `exports/${i}.csv`, 40);
  }
  return `${lines.join("\n")}\n`;
}

/** A run that keeps `folders` folders busy for `seconds`, a read of each every second: the heat maps' fullest grid. */
export function gridText(folders: number, seconds: number, created: string): string {
  const t0 = Date.parse(created);
  const lines = [JSON.stringify({ format: "sonde-run", version: 2, created, endpoint: "demo", url: "http://127.0.0.1:1/", region: "us-east-1", command: "python spread.py", cwd: "/home/me/job" })];
  for (let i = 0; i < folders * seconds; i++) {
    const key = `lake/table-${i % folders}/part-${i}.parquet`;
    lines.push(
      JSON.stringify({
        id: i + 1, time: new Date(t0 + Math.floor(i / folders) * 1000 + (i % folders) * 90).toISOString(), endpoint: "demo", kind: "GetObject", method: "GET", url: `http://127.0.0.1:1/demo/${key}`, bucket: "demo", key, query: [], status: 200,
        latencyMs: 5 + (i % 17), retries: 0, requestId: `G${i}`, hostId: "h", requestHeaders: [], responseHeaders: [{ name: "content-length", value: "4096" }], requestBytes: 0, responseBytes: 4096, firstByteMs: 4,
      }),
    );
  }
  return `${lines.join("\n")}\n`;
}

/** A Python program's run that commits `n` times to a Delta table from one line, reading `log(i)` files of its log
 * before the `i`th — the text of a `.sonde` file, for `importRun`. */
export function commitsText(n: number, log: (i: number) => number, created: string): string {
  const t0 = Date.parse(created);
  const lines = [JSON.stringify({ format: "sonde-run", version: 2, created, endpoint: "demo", url: "http://127.0.0.1:1/", region: "us-east-1", command: "python commit_orders.py", cwd: "/home/me/job" })];
  let id = 0;
  const add = (kind: string, method: string, name: string, bytes: number) => {
    const key = `orders/${name}`;
    id += 1;
    lines.push(
      JSON.stringify({
        id, time: new Date(t0 + 6 * id).toISOString(), endpoint: "demo", kind, method, url: `http://127.0.0.1:1/demo/${key}`, bucket: "demo", key, query: [], status: 200, latencyMs: 4, retries: 0, requestId: `C${id}`, hostId: "h",
        requestHeaders: [{ name: "user-agent", value: "object_store/0.13.2" }, { name: "x-sonde-caller", value: "commit_orders.py:12 save" }],
        responseHeaders: [{ name: "content-length", value: `${method === "GET" ? bytes : 0}` }], requestBytes: method === "PUT" ? bytes : 0, responseBytes: method === "GET" ? bytes : 0, firstByteMs: 1,
      }),
    );
  };
  const version = (v: number) => `_delta_log/${`${v}`.padStart(20, "0")}.json`;
  for (let i = 1; i <= n; i++) {
    for (let v = 0; v < log(i); v++) add("GetObject", "GET", version(v), 900);
    add("PutObject", "PUT", `part-${`${i}`.padStart(5, "0")}-6f1d2c3b-0a1b-4c2d-8e3f-${`${i}`.padStart(12, "0")}.snappy.parquet`, 4000);
    add("PutObject", "PUT", version(20 + i), 900);
  }
  return `${lines.join("\n")}\n`;
}

/** Opens a run's text as a file picked in Runs (⌘O) is opened: it joins the runs folder, and its pane shows. */
/** A run of a program sonde started and looked at from inside (45.0): it loads for 0.1 s, `fetch` reads 20 objects for
 * `orders` and 10 for `users`, it sleeps for `nap` ms and computes for 0.2 s in a process of its own; its code at
 * `commit`, where one is given. */
export function pathsText(nap: number, created: string, commit?: string): string {
  const t0 = Date.parse(created);
  const [first, sent] = [100, 30];
  const slept = first + sent * 10;
  const end = slept + nap + 200;
  const lines = [
    JSON.stringify({ format: "sonde-run", version: 3, created, endpoint: "demo", url: "http://127.0.0.1:1/", region: "us-east-1", command: "python walk_paths.py", cwd: "/home/me/job", programStart: created, programMs: end + 20, exitCode: 0, ...(commit ? { git: { commit, dirty: false } } : {}) }),
    JSON.stringify({ places: { pid: 7, time: t0 * 1000, known: 0, names: ["walk.py:1 <module>", "walk.py:20 nap", "walk.py:30 main"], paths: ["", "walk.py:20 nap < walk.py:9 main", ""], at: [[0, first * 1000, 0, -1], [first * 1000, slept * 1000, -1, -1], [slept * 1000, (slept + nap) * 1000, 1, -1], [(slept + nap) * 1000, end * 1000, 2, -1]], doing: [2, 0, 3, 6] } }),
    JSON.stringify({ places: { pid: 8, time: (t0 + slept + nap) * 1000, known: 0, names: ["walk.py:40 crunch"], paths: [""], at: [[0, 200000, 0, -1]], doing: [1] } }),
  ];
  for (let i = 0; i < sent; i++) {
    const key = `walk/${i}`;
    const from = i < 20 ? "walk.py:5 orders" : "walk.py:6 users";
    const headers = { "user-agent": "Boto3/1.45.0 md/Botocore#1.45.0 lang/python#3.13", "x-sonde-caller": `walk.py:3 fetch < ${from}`, "x-sonde-path": `walk.py:3 fetch < ${from} < walk.py:9 main`, "x-sonde-pid": "7" };
    lines.push(
      JSON.stringify({
        id: i + 1, time: new Date(t0 + first + i * 10).toISOString(), endpoint: "demo", kind: "GetObject", method: "GET", url: `http://127.0.0.1:1/demo/${key}`, bucket: "demo", key, query: [], status: 200, latencyMs: 9, retries: 0, requestId: `W${i}`, hostId: "h",
        requestHeaders: Object.entries(headers).map(([name, value]) => ({ name, value })), responseHeaders: [{ name: "content-length", value: "900" }], requestBytes: 0, responseBytes: 900, firstByteMs: 8,
      }),
    );
  }
  return `${lines.join("\n")}\n`;
}
/** A run whose failures ended differently, and that wrote over its own: `drops` deletes refused and passed over, one read
 * answered at its second attempt, and a log flushed `flushes` times to one key, each time with other contents, unread. */
export function passedOverText(drops: number, flushes: number, created: string): string {
  const t0 = Date.parse(created);
  const lines: string[] = [];
  let at = 20;
  const send = (kind: "GetObject" | "PutObject" | "DeleteObject", key: string, status: number, caller: string, call = "") => {
    const id = lines.length + 1;
    const headers = { "user-agent": "Boto3/1.45.0 md/Botocore#1.45.0 lang/python#3.13", "x-sonde-caller": caller, "x-sonde-pid": "6", ...(call ? { "amz-sdk-invocation-id": call } : {}) };
    lines.push(
      JSON.stringify({
        id, time: new Date(t0 + at).toISOString(), endpoint: "demo", kind, method: kind === "GetObject" ? "GET" : kind === "PutObject" ? "PUT" : "DELETE", url: `http://127.0.0.1:1/demo/${key}`, bucket: "demo", key, query: [], status, latencyMs: 9, retries: 0, requestId: `P${id}`, hostId: "h",
        requestHeaders: Object.entries(headers).map(([name, value]) => ({ name, value })), responseHeaders: status === 200 ? [{ name: "etag", value: `"${id}"` }] : [], requestBytes: kind === "PutObject" ? 500 : 0, responseBytes: kind === "GetObject" ? 500 : 0, firstByteMs: 8,
        ...(status === 403 ? { errorCode: "AccessDenied" } : status === 503 ? { errorCode: "SlowDown" } : {}),
      }),
    );
    at += 20;
  };
  send("GetObject", "in/orders.csv", 503, "sweep.py:4 read", "call-1");
  send("GetObject", "in/orders.csv", 200, "sweep.py:4 read", "call-1");
  for (let i = 0; i < flushes; i++) send("PutObject", "log/today.jsonl", 200, "sweep.py:9 flush");
  for (let i = 0; i < drops; i++) send("DeleteObject", `old/${i}`, 403, "sweep.py:14 drop");
  send("PutObject", "done", 200, "sweep.py:20 main");
  const head = JSON.stringify({ format: "sonde-run", version: 3, created, endpoint: "demo", url: "http://127.0.0.1:1/", region: "us-east-1", command: "python sweep.py", cwd: "/home/me/job", programStart: created, programMs: at + 50, exitCode: 0 });
  return `${[head, ...lines].join("\n")}\n`;
}
/** A run throttled on its way: `calls` puts one after another, each answered 503 SlowDown and sent again half a second
 * (and `i` tenths) later, its processors and memory looked at every 0.1 s. */
export function throttledText(calls: number, created: string): string {
  const t0 = Date.parse(created);
  const lines: string[] = [];
  let at = 50;
  let id = 0;
  const send = (key: string, attempt: number, status: number) => {
    id += 1;
    const headers = { "user-agent": "Boto3/1.45.0 md/Botocore#1.45.0 lang/python#3.13", "x-sonde-caller": "load.py:8 save", "x-sonde-pid": "9", "amz-sdk-invocation-id": `call-${key}`, "amz-sdk-request": `attempt=${attempt}; max=5` };
    lines.push(
      JSON.stringify({
        id, time: new Date(t0 + at).toISOString(), endpoint: "demo", kind: "PutObject", method: "PUT", url: `http://127.0.0.1:1/demo/${key}`, bucket: "demo", key, query: [], status, latencyMs: 20, retries: 0, requestId: `T${id}`, hostId: "h",
        requestHeaders: Object.entries(headers).map(([name, value]) => ({ name, value })), responseHeaders: [], requestBytes: 40000, responseBytes: status === 200 ? 0 : 200, firstByteMs: 19, ...(status === 200 ? {} : { errorCode: "SlowDown" }),
      }),
    );
    at += 20;
  };
  for (let i = 0; i < calls; i++) {
    send(`load/${i}`, 1, 503);
    at += 500 + i * 100;
    send(`load/${i}`, 2, 200);
    at += 10;
  }
  const head = JSON.stringify({ format: "sonde-run", version: 3, created, endpoint: "demo", url: "http://127.0.0.1:1/", region: "us-east-1", command: "python load.py", cwd: "/home/me/job", programStart: created, programMs: at + 50, exitCode: 0 });
  // every 0.1 s, half a processor busy and a megabyte more held
  const looks = Array.from({ length: Math.ceil(at / 100) }, (_, i) => i);
  const usage = JSON.stringify({ usage: { time: t0 * 1000, at: looks.map((i) => [i * 100000, i * 50000, (40 + i) * 1024]) } });
  return `${[head, usage, ...lines].join("\n")}\n`;
}
export async function importRun(app: App, name: string, text: string) {
  if (!app.shows("id:screen-runs")) await app.press("id:nav-runs");
  app.onPick((p) => (p.filters[0]?.extensions.includes("sonde") ? [{ name, data: new TextEncoder().encode(text) }] : null));
  await app.keyboard.press("mod+o");
  await app.waitFor("id:run-pane", { timeout: 10000 });
  await app.waitFor("id:run-summary", { timeout: 10000 });
}

/** A shell command for the command bar that writes a run outside the runs folder and lists it there as `sonde run -o` does (the
 * runs folder's index names it, `elsewhere`), then sends the demo one request, so the run it is ends and is kept. */
export function elsewhereCommand(command: string): string {
  const head = JSON.stringify({ format: "sonde-run", version: 2, created: "2026-01-02T08:00:00Z", endpoint: "demo", url: "http://127.0.0.1:1/", region: "us-east-1", command, cwd: "/home/me/agent" });
  const rec = JSON.stringify({ id: 1, time: "2026-01-02T08:00:00.005Z", endpoint: "demo", kind: "GetObject", method: "GET", url: "http://127.0.0.1:1/demo/a.txt", bucket: "demo", key: "a.txt", query: [], status: 200, latencyMs: 2, retries: 0, requestId: "R1", hostId: "h", requestHeaders: [], responseHeaders: [], requestBytes: 0, responseBytes: 10 });
  const get = "curl -s --aws-sigv4 aws:amz:us-east-1:s3 -u $AWS_ACCESS_KEY_ID:$AWS_SECRET_ACCESS_KEY -o /dev/null $AWS_ENDPOINT_URL/demo/README.md";
  // a file of its own for each command (the tests share one data folder)
  const file = `${command.replace(/[^A-Za-z0-9]+/g, "-")}.sonde`;
  return `d="$SONDE_DATA_DIR/out" && mkdir -p "$d" "$SONDE_DATA_DIR/runs" && printf '%s\\n' '${head}' '${rec}' > "$d/${file}" && printf '{"name":"%s","set":"elsewhere","value":true}\\n' "$(cd "$d" && pwd -P)/${file}" >> "$SONDE_DATA_DIR/runs/.index.jsonl" && ${get}`;
}

/** The app's language, chosen in Settings (the setting outlives a test: a test that chooses Chinese chooses English
 * again before it ends). */
export async function language(app: App, to: "zh" | "en") {
  await place(app, "settings");
  await app.press(to === "zh" ? "label:Language" : "label:语言");
  await app.press(to === "zh" ? "text:中文" : "text:English");
  await app.waitFor(to === "zh" ? "text:通用" : "text:General");
  await app.keyboard.press("mod+w");
}

/** Presses `query` until `then` shows. A run that has just ended is read once more, and what is drawn of it anew: a
 * press begun on what was there before is no press. (Three at most: what never opens fails.) */
export async function pressFor(app: App, query: string, then: string) {
  for (let i = 0; i < 3; i++) {
    await app.press(query);
    const shown = await app.waitFor(then, { timeout: 4000 }).then(() => true, () => false);
    if (shown) return;
  }
  await app.waitFor(then);
}

/** Scrolls `pane` by `by` at a time until `query` shows. A pane whose content has not come yet cannot be scrolled, and
 * `app.scroll` throws there (macOS's History, "at 0 of 0", 48.0): it is looked at again, for ten seconds. */
export async function scrollTo(app: App, pane: string, query: string, by = 300) {
  for (let still = 0; still < 200 && !app.shows(query); ) {
    // (moved: the count starts again)
    still = await app.scroll(pane, by).then(() => 0, () => still + 1);
    // (the chart it brought built)
    await app.waitFor(query, { timeout: 50 }).catch(() => {});
  }
  await app.waitFor(query);
}

/** Scrolls the Time pane down until `query` shows, its middle in the pane: the board builds a chart a page or so ahead
 * of the view, and a press on one below it presses nothing. `group`: the board's group it is in, gone to by the strip
 * that names them, as a person goes (from the top each time, every chart on the way built and scrolled past, a test that
 * reached four took its whole two minutes on macOS's runner, three scheduled runs of the last ten: 51.0). */
export async function reach(app: App, query: string, group?: "whole" | "data" | "traffic" | "latency" | "errors" | "where") {
  if (group && app.shows(`id:board-groups-${group}`)) await app.press(`id:board-groups-${group}`);
  await scrollTo(app, "id:time-pane", query);
  const below = () => {
    const [at, pane] = [app.layout(`${query} >> nth=0`), app.layout("id:time-pane")];
    return !!at && !!pane && at.y + at.height / 2 > pane.y + pane.height;
  };
  // (the board's end: it goes no further)
  for (let i = 0; i < 60 && below(); i++) if (!(await app.scroll("id:time-pane", 200).then(() => true, () => false))) break;
}

/** Scrolls the Time pane back up until `query` shows. */
export const reachUp = (app: App, query: string) => scrollTo(app, "id:time-pane", query, -300);
/** A run that copies `n` objects through itself, then writes a state of three keys in `rounds` rounds, one request after
 * another: bytes that go round for nothing, and a loop of which each round could go at once (46.1). */
export function copiesText(n: number, rounds: number, created: string): string {
  const t0 = Date.parse(created);
  const lines: string[] = [];
  let at = 20;
  const send = (kind: "GetObject" | "PutObject", key: string, tag: string, size: number, caller: string) => {
    const read = kind === "GetObject";
    const headers = { "user-agent": "Boto3/1.45.0 md/Botocore#1.45.0 lang/python#3.13", "x-sonde-caller": caller, "x-sonde-pid": "5" };
    lines.push(
      JSON.stringify({
        id: lines.length + 1, time: new Date(t0 + at).toISOString(), endpoint: "demo", kind, method: read ? "GET" : "PUT", url: `http://127.0.0.1:1/demo/${key}`, bucket: "demo", key, query: [], status: 200, latencyMs: 30, retries: 0, requestId: `C${lines.length}`, hostId: "h",
        requestHeaders: Object.entries(headers).map(([name, value]) => ({ name, value })), responseHeaders: [{ name: "ETag", value: `"${tag.padStart(32, "0")}"` }], requestBytes: read ? 0 : size, responseBytes: read ? size : 0, firstByteMs: 28,
      }),
    );
    at += 31;
  };
  for (let i = 0; i < n; i++) {
    send("GetObject", `in/${i}`, `a${i}`, 2_000_000, "copies.py:4 move");
    send("PutObject", `out/${i}`, `a${i}`, 2_000_000, "copies.py:5 move");
  }
  for (let r = 0; r < rounds; r++) for (let i = 0; i < 3; i++) send("PutObject", `state/${i}`, `b${r}${i}`, 40_000, "copies.py:9 keep");
  const head = JSON.stringify({ format: "sonde-run", version: 3, created, endpoint: "demo", url: "http://127.0.0.1:1/", region: "us-east-1", command: "python copies.py", cwd: "/home/me/job", programStart: created, programMs: at + 30, exitCode: 0 });
  return `${[head, ...lines].join("\n")}\n`;
}
