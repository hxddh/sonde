// Runs: a program run from its command bar, its run the newest in the list,
// on its Output: its terminal and then its output lined up beside its operations.

import { expect, test } from "nsh/test";
import { versionMarks } from "../src/ui/plots/objects";
import { pauseName, sh } from "./shell";
import { againToItsEnd, live, pressFor, commitsText, copiesText, passedOverText, pathsText, reachUp, throttledText, elsewhereCommand, fileUrl, gridText, importRun, language, logText, openDemo, openExample, desktop, place, reach, runCommand, scrollTo, runText, runView, runAction, runMenu, open, slow, pressable } from "./helpers";

// tests whose programs are POSIX shell's own (gzip, flock, mv; a command shown and scrubbed as sh reads it): skipped,
// and said so, where Run starts programs in cmd.exe
const posix = sh.cmd ? test.skip : test;

async function demo() {
  const app = await open("../App.tsx", live);
  await place(app, "endpoints");
  await openDemo(app);
  await app.waitFor("text:Demo (built-in)", { timeout: 10000 });
  await place(app, "run");
  return app;
}

test("run a command: its requests become operations; once it ends, its Output lines them up with its output", async () => {
  const app = await demo();
  await app.type("id:run-command", sh.seq("echo fetching", sh.get("README.md"), "echo done"));
  // (the button follows the field a frame later)
  await app.waitUntil(() => app.enabled("id:run-start"), { timeout: 10000 });
  await app.press("id:run-start");
  // the run is the newest in the list and opens on its Output; once it ended, its output beside its operations
  // (an exit of 0 is no news: nothing said)
  await runView(app);
  expect(app.shows("id:screen-runs")).toBe(true);
  await app.waitFor("id:output", { timeout: 15000 });
  expect(app.shows("id:run-exit")).toBe(false);
  expect(app.shows("text:/GetObject demo\\/README\\.md/")).toBe(true);
  // no command bar over a run: its header's Run again is the one primary, the bar a press away (New run)
  expect(app.shows("id:run-command")).toBe(false);
  await app.waitFor("id:run-again");
  // the toolbar does not say again where the window is (the sidebar and the run's title do)
  expect(app.shows("id:crumb-place")).toBe(false);
  expect(app.shows("text:fetching")).toBe(true);
  expect(app.shows("text:done")).toBe(true);
  // a line printed before the request points at the operation after it
  await app.press("text:fetching");
  await app.waitFor("id:operation-detail");
  expect(app.shows("text:/GetObject/")).toBe(true);
});

test("a program that ended with findings opens on them, as Stop does; one with none stays on its Output", async () => {
  const app = await demo();
  // (it prints: only its findings turn the pane) the same key read again and again: a finding
  await app.type("id:run-command", sh.seq("echo reading", sh.times(10, sh.get("README.md")), "echo done"));
  await runCommand(app);
  await runView(app);
  await app.waitFor("id:observations", { timeout: 15000 });
  await app.waitFor("id:operations");
  expect(app.shows("id:output")).toBe(false);
  // its Output a tab away
  await app.waitUntil(() => app.shows("id:run-pane-mode-output"), { timeout: 10000 });
}, 90000);

test("a program that runs a while is read as it goes: its terminal beside its operations, Stop its primary", async () => {
  const app = await demo();
  await app.type("id:run-command", sh.times(30, sh.get("README.md"), 0.2));
  await app.waitUntil(() => app.enabled("id:run-start"), { timeout: 10000 });
  await app.press("id:run-start");
  // still running: its run's own view on its Output, the program's terminal beside its operations, read again as
  // they arrive
  await app.waitFor("id:run-terminal", { timeout: 15000 });
  await app.waitFor("id:run-summary", { timeout: 10000 });
  expect(app.shows("id:run-stop")).toBe(true);
  expect(app.shows("id:run-again")).toBe(false);
  // the newest row of the list, said live
  expect(app.shows("id:run-0 >> label:Live")).toBe(true);
  // Operations, while it runs: the strip over what stands out and the operations, as on every run
  await app.press("id:run-pane-mode-operations");
  await app.waitFor("id:run-shape", { timeout: 10000 });
  expect(app.shows("id:run-terminal")).toBe(false);
  // another program, while this one runs: Run says why it cannot
  await app.press("id:nav-runs");
  await app.waitFor("id:run-command");
  await app.press("id:run-start");
  await app.waitFor("text:/^for .* is at work: stop it first$/", { timeout: 3000 });
  await app.press("id:run-0");
  // ended: Run again in Stop's place; it printed nothing, so it has no Output to stay on: its operations, with the strip
  await app.waitFor("id:run-stop", { state: "gone", timeout: 30000 });
  await app.waitFor("id:run-again", { timeout: 10000 });
  expect(app.shows("id:run-terminal")).toBe(false);
  expect(app.shows("id:output")).toBe(false);
  // (and no Output tab: an ended run with no output never has any)
  expect(app.shows("id:run-pane-mode-output")).toBe(false);
  expect(app.shows("id:run-shape")).toBe(true);
});

test("a program that sends sonde nothing on the demo's store: that alone, as `sonde run` says it", async () => {
  const app = await demo();
  await app.type("id:run-command", "echo nothing to store");
  // (the button follows the field a frame later)
  await app.waitUntil(() => app.enabled("id:run-start"), { timeout: 10000 });
  await app.press("id:run-start");
  await app.waitFor("id:run-no-requests", { timeout: 20000 });
  // what `sonde run` says on the demo's store: that it sent nothing, alone; its program was the reader's to point,
  // not a client's to set (a store of their own is told each client's way, `runs.noRequests`)
  expect(app.shows("text:/^Nothing reached sonde: the program sent it no requests/")).toBe(true);
  expect(app.shows("text:/docs\\/recording\\.md/")).toBe(false);
  expect(app.shows("text:/^Credentials must be the ones sonde set/")).toBe(false);
  // not kept: said, and the command bar takes its place, still saying why
  await app.waitFor("text:/will not be kept/", { timeout: 5000 });
  // (and once the notice has gone, at its own time: what the window shows after it)
  await app.waitFor("text:/will not be kept/", { state: "gone", timeout: 20000 });
  expect(app.shows("id:run-pane")).toBe(false);
  expect(app.shows("id:run-command")).toBe(true);
  expect(app.shows("id:run-no-requests")).toBe(true);
});

test("39: a program that fails before its first request says its exit and its last words, then how SDKs are pointed at sonde", async () => {
  // (the ways a store of one's own is told, said on the demo's too)
  const phrase = (key: string) => ({ key, args: {} });
  const app = await open("../App.tsx", {
    ...desktop,
    modules: {
      "sonde/native": {
        "Runs.noRequests": { head: phrase("noRequests.head"), intro: phrase("noRequests.intro"), ways: [{ id: "boto3", client: phrase("pointedName.boto3"), how: phrase("pointed.boto3") }], more: phrase("noRequests.more"), keys: phrase("noRequests.keys") },
      },
    },
  });
  await place(app, "endpoints");
  await openDemo(app);
  await app.waitFor("text:Demo (built-in)", { timeout: 10000 });
  await place(app, "run");
  await app.type("id:run-command", sh.seq("echo starting", "echo oops-before-any-request 1>&2", "exit 3"));
  await runCommand(app);
  await app.waitFor("id:run-exited", { timeout: 20000 });
  expect(app.shows("text:The program exited with 3")).toBe(true);
  expect(app.shows("id:run-exited >> text:/starting\noops-before-any-request/")).toBe(true);
  // under them, the ways (a program that failed for want of the store's address is one of those), not "Nothing reached sonde"
  expect(app.shows("id:run-no-requests >> text:/^Credentials must be the ones sonde set/")).toBe(true);
  expect(app.shows("text:/^sonde set AWS_ENDPOINT_URL/")).toBe(true);
  expect(app.shows("text:/^Nothing reached sonde/")).toBe(false);
});

posix("52: a client that sent to another store is said with its line and what to change, with requests in the run and with none", async () => {
  let app = await demo();
  // (what a program's hook writes of it, in the folder sonde gives the program)
  const gone = `echo '{"places":{"pid":1,"time":1,"elsewhere":[{"agent":"Boto3/1.43","host":"other.test:9000","at":"etl.py:4 load"}]}}' > "$SONDE_PROGRAM/1-elsewhere.places"`;
  await app.type("id:run-command", sh.seq(gone, sh.get("README.md")));
  await runCommand(app);
  await runView(app);
  await app.press("id:run-pane-mode-operations");
  await app.waitFor("id:elsewhere", { timeout: 20000 });
  expect(app.shows("id:elsewhere >> text:/etl\\.py:4.*other\\.test:9000/")).toBe(true);
  expect(app.shows("id:elsewhere >> text:/endpoint_url/")).toBe(true);
  // none reached sonde: that, and not that the program sent none
  app = await demo();
  await app.type("id:run-command", gone);
  await runCommand(app);
  await app.waitFor("id:run-no-requests", { timeout: 20000 });
  expect(app.shows("id:run-no-requests >> id:elsewhere >> text:/etl\\.py:4/")).toBe(true);
});

test("record without a program is a run like any other: the newest, live, at work until its Stop, then kept", async () => {
  const app = await demo();
  // the command bar's ⋯ is where it runs, not what it may do (each run's project says that)
  await app.press("id:run-options");
  expect((app.menu() ?? []).map((m) => m.label)).not.toContain("Block deletes");
  await app.closeMenu();
  await app.press("id:record");
  await app.waitFor("id:record-form");
  // what it may do is the project's, as for a program run here: said, never a choice of the form's own (39.0)
  expect(app.shows("id:record-policy")).toBe(false);
  expect(app.shows("id:record-policy-note")).toBe(true);
  await app.press("id:record-start");
  // the newest run, open as it goes: where a program's terminal would stand, what to point an application at
  await app.waitFor("id:run-pane", { timeout: 10000 });
  await app.waitFor("id:recording", { timeout: 10000 });
  expect(app.shows("id:run-0 >> label:Live")).toBe(true);
  expect(app.shows("text:/Recording on http:\\/\\/127\\.0\\.0\\.1:/")).toBe(true);
  expect(app.shows("text:/export AWS_ENDPOINT_URL=http/")).toBe(true);
  // a secret made for this recording, not a shared one
  expect(app.shows("text:/AWS_SECRET_ACCESS_KEY=[0-9a-f]{64}/")).toBe(true);
  // at work, as a program is: the toolbar's pill, and one thing at a time
  expect(app.shows("id:running-pill")).toBe(true);
  await app.press("id:nav-runs");
  await app.waitFor("id:run-command");
  await app.type("id:run-command", "true");
  await runCommand(app);
  // named as everywhere: in a word, not capitalised mid-sentence
  await app.waitFor("text:Recording is at work: stop it first", { timeout: 3000 });
  expect(app.shows("id:running-pill >> text:recording")).toBe(true);
  // its Stop is the run's own: the run stays, kept and no longer live
  await app.press("id:running-pill");
  await app.waitFor("id:run-stop");
  await app.press("id:run-stop");
  await app.waitFor("id:running-pill", { state: "gone", timeout: 10000 });
  await app.waitUntil(() => !app.shows("id:run-0 >> label:Live"), { timeout: 5000 });
  expect(app.shows("id:run-pane")).toBe(true);
  expect(app.shows("id:recording")).toBe(false);
});

test("an example run reads as operations, each opening on its requests", async () => {
  const app = await open("../App.tsx", desktop);
  await openExample(app);
  await app.waitFor("id:run-summary", { timeout: 10000 });
  expect(app.shows("label:/172 requests · 34 operations/")).toBe(true);
  expect(app.shows("label:/116 not found/")).toBe(true);
  expect(app.shows("text:looked for the newest WAL: probed ids 1–128")).toBe(true);
  // nothing to act on: SlateDB rewrites what it lists and probes keys that are not there, so no copy kept would
  // answer as the store does (the findings and their fixes are the fix loop's test, on a run that has one)
  expect(app.shows("id:observation-0")).toBe(false);
  await app.press("text:manifest 3 written");
  await app.waitFor("id:operation-detail");
  expect(app.shows("text:/^requests · 5$/i")).toBe(true);
  // the note most SlateDB writes share is left out of the table's rows, and said in full in an operation's inspector
  expect(app.shows("id:ops-shared")).toBe(false);
  expect(app.shows("text:/conditional create \\(If-None-Match: \\*\\)/")).toBe(true);
  await app.press("id:op-request-4");
  await app.waitFor("id:record-detail");
  expect(app.shows("text:if-none-match")).toBe(true);
  // what stands out narrows the operations to those it is about
  await app.press("id:inspector-close");
  // the request's sections fold away as the inspector goes
  await app.waitUntil(() => !app.shows("id:inspector"), { timeout: 2000 });
  // a stretch of time is the run's one selection: chosen on the Time pane (here by a link), the Operations
  // strip's too, one chip on both (a headless pointer has no place over a plot to pick a slice by)
  const { api } = await import("../src/native");
  const example = api.runs.list().find((s) => (s.command ?? "").includes("gen-slatedb"))!;
  await app.openWithUrl(`sonde://run/${encodeURIComponent(example.path.split(/[\\/]/).pop()!)}?range=0-200`);
  await app.waitFor("id:time-pane", { timeout: 10000 });
  await reach(app, "text:/ · in \\+.* – \\+200\u00a0ms$/");
  await app.press("id:run-pane-mode-operations");
  await app.waitFor("id:operations");
  await app.waitFor("text:/^\\+.* – \\+.* · \\d+ of 34 operations$/", { timeout: 5000 });
  await app.press("id:clear-filter");
  expect(app.shows("id:clear-filter")).toBe(false);
});

test("the Time pane's tables and bars narrow the operations: one chip, a second press or Escape lets go", async () => {
  const app = await open("../App.tsx", desktop);
  await openExample(app);
  await app.waitFor("id:run-summary", { timeout: 10000 });
  await app.press("id:run-pane-mode-time");
  await app.waitFor("id:time-pane");
  // an answer: the operations that got it
  await reach(app, "id:statuses", "errors");
  await app.press("id:statuses >> text:404 >> nth=0");
  await app.waitFor("id:operations");
  await app.waitFor("text:/^404.* · \\d+ of 34 operations$/", { timeout: 5000 });
  // back on the Time pane its chip says so; the row pressed again lets it go
  await app.press("id:run-pane-mode-time");
  await app.waitFor("text:/^404.* · \\d+ of 34 operations$/");
  await reach(app, "id:statuses", "errors");
  await app.press("id:statuses >> text:404 >> nth=0");
  await app.waitUntil(() => !app.shows("id:clear-filter"), { timeout: 3000 });
  // the latency's histogram: its fullest bar (pressed with no pointer over it), then Escape
  await reach(app, "id:distribution-press", "latency");
  await app.press("id:distribution-press");
  await app.waitFor("id:operations");
  await app.waitFor("text:/^took .* · \\d+ of 34 operations$/", { timeout: 5000 });
  await app.keyboard.press("escape");
  await app.waitUntil(() => !app.shows("id:clear-filter"), { timeout: 3000 });
  // a prefix: its busiest bar, and the chip's ✕
  await app.press("id:run-pane-mode-time");
  await reach(app, "id:prefix-use-press", "where");
  await app.press("id:prefix-use-press");
  await app.waitFor("id:operations");
  await app.waitFor("text:/^slate\\/.* · \\d+ of 34 operations$/", { timeout: 5000 });
  await app.press("id:clear-filter");
  expect(app.shows("id:clear-filter")).toBe(false);
  // (as the file's other heavy tests: the example's Time pane, reached four times, took just over 30 seconds on macOS's
  // runner)
}, 120000);

test("a request's inspector: the attempts of its SDK call, and how the ranged reads covered its object", async () => {
  const app = await demo();
  const get = (range: string, attempt: number) =>
    sh.get("README.md", sh.header("Range", `bytes=${range}`), sh.header("amz-sdk-invocation-id", "call-1"), sh.header("amz-sdk-request", `attempt=${attempt}; max=3`));
  await app.type("id:run-command", sh.seq(get("0-99", 1), get("50-149", 2)));
  await app.waitUntil(() => app.enabled("id:run-start"), { timeout: 10000 });
  await app.press("id:run-start");
  await runView(app);
  await app.press("id:run-pane-mode-operations");
  await app.press("text:/GetObject demo\\/README\\.md/ >> nth=0");
  await app.waitFor("id:operation-detail");
  await app.press("id:op-request-0");
  await app.waitFor("id:record-detail");
  // the call's two attempts, the one shown marked, the other a press away
  await app.waitFor("id:attempts", { timeout: 10000 });
  expect(app.shows("id:attempt-1")).toBe(true);
  // (34.7) the wait between them, from the first's end to the second's start
  expect(app.shows("text:/^→ [\\d.]+\u00a0(ms|s) →$/")).toBe(true);
  // the request's moment, said from the run's start too
  expect(app.shows("text:/ · \\+[\\d.]+\u00a0(ms|s)$/")).toBe(true);
  // its object read by two ranged GETs: 200 bytes of it, 50 of them twice
  await app.waitFor("id:coverage", { timeout: 10000 });
  expect(app.shows("text:/^2 ranged reads took 200.B of a .+ object \\(.+×\\); .+ of it was read more than once$/")).toBe(true);
  await app.press("id:attempt-1");
  await app.waitFor("id:record-detail");
});

test("a run as a timeline, replayed from the app, and the answers compared", async () => {
  const app = await demo();
  await app.type("id:run-command", sh.seq(sh.curl(`-X PUT ${sh.header("If-None-Match", "*")} --data hello ${sh.url("demo/t1.txt")} -o ${sh.sink}`), sh.curl(sh.url("demo/t1.txt"))));
  // (the button follows the field a frame later)
  await app.waitUntil(() => app.enabled("id:run-start"), { timeout: 10000 });
  await app.press("id:run-start");
  await runView(app);
  // where each operation fell in time is the operations' own When column
  expect(app.shows("id:run-pane-mode-timeline")).toBe(false);
  // on another store: one item of the run's ⋯
  await runAction(app, "On another store…");
  await app.waitFor("id:replay-plan", { timeout: 5000 });
  expect(app.shows("text:/2 requests \\(1 write, 0 deletes\\) under replay-/")).toBe(true);
  // and, said before it runs, the probe of what it relies on (a write on a condition)
  expect(app.shows("text:/^Then 1 probe of what it relies on/")).toBe(true);
  await app.press("id:replay-run");
  // one way out: while it runs, its Cancel cancels nothing, so it is dimmed (a replay this small may be over already)
  expect(!app.shows("id:replay-cancel") || !app.enabled("id:replay-cancel")).toBe(true);
  // the two compared on the run's History
  await app.waitFor("id:compare", { timeout: 60000 });
  expect(app.shows("id:history-pane")).toBe(true);
  await app.waitFor("text:2 requests compared: 2 the same");
  // what it relies on, and how that store answered; each store's request cost
  await app.waitFor("id:compare-relies");
  expect(app.shows("text:/^What curl relies on, and how .* answers$/")).toBe(true);
  // and whether it fits that store, in a line
  await app.waitFor("id:compare-fit");
  expect(app.shows("text:/^(What was tried holds on|Runs on) .+/")).toBe(true);
  expect(app.shows("text:/^Request cost: \\S+ USD.* on .+ → \\S+ USD/")).toBe(true);
  // one view: the answers, before and after, and the transcripts on demand
  await app.waitFor("id:run-change", { timeout: 10000 });
  // no phrase is shown with its placeholders unfilled
  expect(app.texts().filter((x) => x.includes("%{"))).toEqual([]);
  expect(app.shows("id:compare-diff")).toBe(false);
  await app.press("id:compare-transcripts");
  await app.waitFor("id:compare-diff");
  // the same workload's latency on both stores, kind by kind
  expect(app.shows("id:store-latency")).toBe(true);
  expect(app.shows("text:Were the same requests slower on one store?")).toBe(true);
  // where else it runs as it is: a store's answer to each thing relied on, and what that rests on
  await scrollTo(app, "id:history-pane", "id:stores", 300);
  expect(app.shows("label:/^Its own requests, replayed, .*: pass$/i")).toBe(true);
  await app.press("id:stores-0-0");
  await app.waitFor("id:stores-evidence");
  expect(app.shows("text:/^The program needs it: PutObject ×1, /")).toBe(true);
}, 120000);

test("a setting's fix made in the program's own file: the line shown, written on a yes, undone, and the program run again", async () => {
  const app = await demo();
  const { api } = await import("../src/native");
  // a DuckDB job in a folder of its own, whose settings file sets the cache off on its second line; then its HEAD
  // before each GET, of three objects
  const curl = (args: string) => sh.curl(args, "duckdb/v1.1.0");
  const keys = ["a", "b", "c"].map((k) => sh.url(`demo/duckdb-job/${k}.parquet`));
  // (cmd.exe's echo writes each line up to the & after it: no space is left at its end)
  const settings = sh.cmd
    ? "(if not exist duckdb-job mkdir duckdb-job) & (echo -- settings of the job& echo SET enable_http_metadata_cache = false;) > duckdb-job\\settings.sql"
    : "mkdir -p duckdb-job && printf '%s\\n' '-- settings of the job' 'SET enable_http_metadata_cache = false;' > duckdb-job/settings.sql";
  const job = sh.seq(settings, ...keys.map((u) => curl(`-X PUT --data x -o ${sh.sink} ${u}`)), ...keys.flatMap((u) => [curl(`-I -o ${sh.sink} ${u}`), curl(`-o ${sh.sink} ${u}`)]));
  // run in the data folder as the app runs a program in a folder: Run again of a run that names it, confirmed (a
  // test's own import of the app's modules is not the app's: a folder set there would leave it running in the home
  // folder, which is looked through whole only where it is small)
  const dir = api.paths().data;
  await importRun(app, "duckdb-job.sonde", runText(1, job, "2026-03-01T10:00:00Z").replace('"cwd":"/home/me/job"', `"cwd":${JSON.stringify(dir)}`));
  const imported = api.runs.list().find((r) => r.command === job)!.path;
  // (a run recorded here keeps its command with its secrets hidden, as typed only beside the runs)
  const ofJob = (r: { command?: string | null; path: string }) => r.path !== imported && (r.command ?? "").includes("demo/duckdb-job/a.parquet");
  await app.waitFor("id:run-again", { timeout: 10000 });
  await app.press("id:run-again");
  await app.waitFor("id:external-run", { timeout: 5000 });
  await app.press("id:external-run-start");
  await app.waitFor("id:external-run", { state: "gone", timeout: 5000 });
  await app.waitUntil(() => api.runs.list().some(ofJob), { timeout: 60000 });
  await runView(app);
  const path = api.runs.list().find(ofJob)!.path;
  const view = await api.runs.view(path);
  expect(view.header.cwd).toBe(dir);
  const finding = view.observations.find((o) => o.identity?.startsWith("obs.headget"))!;
  const identity = finding.identity!;
  const plan = () => api.runs.fixPlan(path, identity);
  // (where none is planned, where its fix says the setting is)
  const planned = await plan();
  const from = planned ? "" : ` (setting ${JSON.stringify(finding.fixes?.map((f) => f.setting))})`;
  expect(`${planned?.before}${from}`).toBe("SET enable_http_metadata_cache = false;");
  const runs = api.runs.list().length;
  // the finding's Apply names the line it changes, and changes nothing until it is shown and confirmed
  // (the finding there once the run's findings are drawn; pressed again should a press made as they settled not
  // have opened it: one run in three on a loaded machine)
  const change = "text:Change duckdb-job/settings.sql:2…";
  await app.waitFor("text:/checked with HEAD/", { timeout: 10000 });
  for (let n = 0; n < 4 && !app.shows(change); n++) {
    await app.press("text:/checked with HEAD/");
    await app.waitFor(change, { timeout: 5000 }).catch(() => {});
  }
  await app.waitFor(change, { timeout: 10000 });
  await app.press("id:finding-apply");
  await app.waitFor("id:fix-edit-dialog");
  expect(app.shows("id:fix-edit-diff")).toBe(true);
  await app.press("id:fix-edit-cancel");
  await app.waitFor("id:fix-edit-dialog", { state: "gone" });
  expect((await plan())?.after).toBe("SET enable_http_metadata_cache = true;");
  // an edit other than the one shown (another line, another file) is refused, the file as it was
  const shown = (await plan())!;
  for (const e of [{ ...shown, line: shown.line + 1 }, { ...shown, file: `${shown.file}.x` }]) {
    let made = true;
    try {
      await api.runs.fixApply(path, identity, e);
    } catch {
      made = false;
    }
    expect(made).toBe(false);
  }
  expect((await plan())?.before).toBe("SET enable_http_metadata_cache = false;");
  // made: that line is the fix's (no edit is left to make), nothing of the file copied
  await app.press("id:finding-apply");
  await app.waitFor("id:fix-edit-dialog");
  await app.press("id:fix-edit-make");
  await app.waitFor("id:fix-edit-made");
  expect(app.shows("text:/^duckdb-job\\/settings\\.sql:2 changed\\. Run the program again/")).toBe(true);
  expect(await plan()).toBe(null);
  // an undo of an edit not made here is refused
  let refused = false;
  try {
    api.runs.fixUndo(987654);
  } catch {
    refused = true;
  }
  expect(refused).toBe(true);
  // undone with a press
  await app.press("id:fix-edit-undo");
  await app.waitFor("text:duckdb-job/settings.sql:2 is as it was.");
  expect((await plan())?.before).toBe("SET enable_http_metadata_cache = false;");
  await app.press("id:fix-edit-close");
  await app.waitFor("id:fix-edit-dialog", { state: "gone" });
  // made again, and the program run again: its new run opens, saying what changed since this one
  await app.waitFor("text:Change duckdb-job/settings.sql:2…", { timeout: 10000 });
  await app.press("id:finding-apply");
  await app.waitFor("id:fix-edit-dialog");
  await app.press("id:fix-edit-make");
  await app.waitFor("id:fix-edit-made");
  await app.press("id:fix-edit-again");
  await app.waitUntil(() => api.runs.list().length === runs + 1, { timeout: 60000 });
  await runView(app);
});

test("runs are looked after: renamed, found, deleted, dropped on the window", async () => {
  const app = await open("../App.tsx", desktop);
  await place(app, "runs");
  // Runs opens on its command bar: no run chosen yet
  await app.waitFor("id:run-command", { timeout: 10000 });
  // each row says where its run went and how many requests it sent
  // (one line: how many first, where last)
  expect(app.shows("id:run-0 >> text:/^\\d[\\d,]* requests? · (.* · )?demo$/")).toBe(true);
  // a title of the user's, from the row's context menu
  await app.rightClick("id:run-0");
  expect(app.menu()!.map((m) => m.label)).toEqual(["Open in a window", "Share as a web page", "Show in Finder", "Copy file path", "Rename…", "Delete…"]);
  await app.chooseMenuItem("Rename…");
  await app.waitFor("id:rename-dialog");
  await app.clear("id:rename-input");
  await app.type("id:rename-input", "Nightly compaction");
  await app.press("id:rename-save");
  await app.waitFor("text:Nightly compaction");
  // found by its title in the palette (⌘K): the sidebar has no search field of its own
  expect(app.shows("id:run-search")).toBe(false);
  await app.press("id:palette");
  await app.type("id:palette-command", "nightly");
  await app.waitFor("id:palette-dialog >> text:Nightly compaction");
  await app.keyboard.press("escape");
  // its path, for dropping it back on the window
  await app.rightClick("id:run-0");
  await app.chooseMenuItem("Copy file path");
  const path = app.clipboard()!;
  expect(path.endsWith(".sonde")).toBe(true);
  // deleted, after asking
  const asked: string[] = [];
  app.onDialog((d) => (asked.push(d.title ?? ""), "Delete"));
  await app.rightClick("id:run-1");
  await app.chooseMenuItem("Delete…");
  await app.waitFor("text:/^Deleted “/");
  expect(asked[0]).toMatch(/^Delete “/);
  // a file dropped on the window opens; anything else says why, as File › Open says it (39.0: "is not a run file",
  // the reason dropped)
  await app.dropFiles("id:shell", [fileUrl(path)]);
  await app.waitFor("id:run-summary");
  await app.dropFiles("id:shell", ["file:///tmp/sonde-no-such-notes.txt"]);
  await app.waitFor("text:/sonde-no-such-notes\\.txt: /");
  expect(app.shows("text:/is not a run file/")).toBe(false);
  // what the hint said stays closed does, said once; several that do not open, one notice
  await app.dropFiles("id:shell", ["file:///tmp/sonde-photo.png", "file:///tmp/sonde-no-such-1.txt", "file:///tmp/sonde-no-such-2.log"]);
  await app.waitFor("text:2 files did not open");
  await app.waitFor("text:1 other is not a run or a log and stays closed");
});

test("a run's time: where it went, and two runs before and after", async () => {
  const app = await open("../App.tsx", desktop);
  await openExample(app);
  await app.waitFor("id:run-summary", { timeout: 10000 });
  // the shape of the run beside its figures (the example's: the run shown before it goes first)
  await app.waitFor("id:run-shape", { timeout: 10000 });
  expect(app.shows("label:/^Waiting on the store .* of .*; up to 8 requests in flight/")).toBe(true);
  // what limits it, first: the one thing most of its time went to, and its share
  expect(app.shows("id:run-limit")).toBe(true);
  expect(app.shows("text:/^Limited by .*\\(\\d+% of 467\\sms\\)$/")).toBe(true);
  // the header's figures in one line, the four signals and in flight, each said with what it counts; a press opens
  // the signal's chart on the Time pane, its detail where the pointer rests
  for (const id of ["rate", "errors", "latency", "bytes", "inFlight"]) expect(app.shows(`id:signal-${id}`)).toBe(true);
  expect(app.shows("text:172 requests")).toBe(true);
  expect(app.shows("text:/^median \\d/")).toBe(true);
  // the most at once, said as the most: a verdict of round trips says how many on average
  expect(app.shows("text:up to 8 at once")).toBe(true);
  // (a run under a second has totals, not a rate: 172 requests in 467 ms are not "368 a second")
  expect(app.shows("label:/^Requests: 172, in 467\u00a0ms$/")).toBe(true);
  // what found nothing is no failure, and is said beside them
  expect(app.shows("label:/^Errors: 0%, 67% not found/")).toBe(true);
  // no tiles: no chevron, no line over the run in the header
  expect(app.shows("id:signal-rate-opens")).toBe(false);
  // where and when it ran, and its SDK: the title's tooltip and the first line of its ⋯
  expect((await runMenu(app))[0]).toMatch(/^rustfs · .* · from object_store/);
  // on Time the header is the same: its one headline and its figures
  await app.press("id:run-pane-mode-time");
  await app.waitFor("id:time-pane");
  expect(app.shows("id:run-headline")).toBe(true);
  // the board in its groups, each chart in the one frame
  await reach(app, "id:board-traffic");
  await reach(app, "id:time-shape");
  // where the time went, first: the run's own bar and its slowest requests', each split into its parts
  await reach(app, "id:spent-chart");
  expect(app.shows("id:time-split")).toBe(true);
  // a signal pressed brings its chart into view (the board builds a chart as it comes into view)
  await app.press("id:signal-latency");
  await app.waitFor("id:latency-over-time");
  // no chart hides a view behind a switch: the latencies' grid, the requests by size, each a card of its own
  await reach(app, "id:latency-heat-chart");
  // the busiest kinds over time, a chart of its own (v21's, dropped in 22)
  await reach(app, "text:Which kind of request got slow, and when?");
  expect(app.shows("id:kinds-over-time")).toBe(true);
  expect(app.shows("text:/^The slowest kind: PutObject, p95 /")).toBe(true);
  // a chart's how to read opens from its title: no mark of its own beside it
  expect(app.shows("id:chart-kinds-how")).toBe(true);
  await reach(app, "id:scatter-size-chart");
  for (const id of ["latency-as", "scatter-by", "spent-by", "sizes-by", "prefix-measure"]) expect(app.shows(`id:${id}`)).toBe(false);
  await reach(app, "text:Where did the time go?");
  // its part of the waiting: requests at once count once, the kinds add up to it
  expect(app.shows("label:/^Most of the waiting: PutObject, \\d+%/")).toBe(true);
  // scrolled, the header is as it was: it does not fold
  expect(app.shows("text:/^median \\d/")).toBe(true);
  // where by prefix: one bar chart, each prefix's requests and its busiest second against S3's limit
  await reach(app, "id:prefix-use");
  // (34.7) a run of 467 ms has no busiest second to say: its most in one, as a count
  expect(app.shows("label:/^Most at .*: \\d+ requests?, all within a second$/")).toBe(true);
  // what the run cost over time: its requests, its bytes out (said as egress if read from outside the region, where
  // that is not known) and what it left stored, stacked on the one time axis — from a cent; under it the board has
  // no such chart and "What did the requests cost?" says it
  await reach(app, "id:profile-cost");
  if (app.shows("id:cost-time-chart")) {
    expect(app.shows("id:cost-over-time")).toBe(true);
    expect(app.shows("label:/^Requests .* · egress .* if read from outside the region · stored .* a month$/")).toBe(true);
  }
  // two runs are compared on a run's History, not from a menu of its own (35.0)
  expect((await runMenu(app)).some((l) => l.startsWith("Compare"))).toBe(false);
});

test("a program over its runs: history, a baseline, and the flows of its requests", async () => {
  const app = await demo();
  const cmd = sh.seq(sh.get("README.md"), sh.get("missing.txt"));
  for (let i = 0; i < 2; i++) {
    if (!app.shows("id:run-command")) await app.press("id:nav-runs");
    await app.clear("id:run-command");
    await app.type("id:run-command", cmd);
    await runCommand(app);
    await runView(app);
  }
  await app.press("id:run-pane-mode-runs");
  await app.waitFor("id:history-pane", { timeout: slow(10000) });
  // did it work: against the run before, its charts inline (the same requests: said once, nothing drawn twice)
  expect(app.shows("text:Did it work?")).toBe(true);
  await app.waitFor("id:history-compare", { timeout: 10000 });
  await app.waitFor("id:run-change", { timeout: 10000 });
  expect(app.shows("id:compare-back")).toBe(false);
  // the CI loop's head: no sonde.toml holds the program; the one `check --init` writes is shown as a diff first, and
  // written only on a yes (not here: the run's folder is the home folder)
  expect(app.shows("text:No sonde.toml holds this program")).toBe(true);
  await app.waitFor("id:history-hold", { timeout: 10000 });
  await app.press("id:history-hold");
  await app.waitFor("id:hold-dialog");
  expect(app.shows("id:hold-diff")).toBe(true);
  expect(app.shows("text:Write sonde.toml")).toBe(true);
  await app.press("id:hold-cancel");
  await app.waitUntil(() => !app.shows("id:hold-dialog"));
  // a third run at least (the tests before ran curl too): its trends, the runs of a stretch of days, and what it is
  // compared with a choice
  await againToItsEnd(app);
  await app.waitUntil(() => app.enabled("id:run-pane-mode-runs"), { timeout: 30000 });
  await app.press("id:run-pane-mode-runs");
  await app.waitFor("id:trend-requests", { timeout: slow(10000) });
  expect(app.shows("text:/^This command over [3-9] runs$/")).toBe(true);
  expect(app.shows("id:history-range")).toBe(true);
  expect(app.shows("id:history-against")).toBe(true);
  await app.press("id:history-baseline");
  // a state has its verb as its label
  await app.waitFor("label:Clear baseline");
  // where its requests went
  await app.press("id:run-pane-mode-time");
  await app.waitFor("id:time-pane");
  // a run of two requests: totals, no rate or percentile over time (each back as soon as a run has enough)
  expect(app.shows("id:latency-over-time")).toBe(false);
  expect(app.shows("id:kinds-over-time")).toBe(false);
  // how long every request took (of two: said so), and where they went, on demand
  await reach(app, "text:/^Half took .* or less; the slowest .* · of only 2 requests$/", "latency");
  await reach(app, "id:flows", "where");
  expect(app.shows("label:/^2 requests: 50% answered/")).toBe(true);
  // (half of it is the Time pane dragged from its top to its end at a hand's pace: 12 s on Linux, 30 on a macOS runner)
}, 120000);


// (a cell's value worked out the whole grid again: the square of its cells, over the two seconds a call has. CI, 48.0)
test("the heat maps' fullest grid is drawn, eight folders over eight minutes", async () => {
  const app = await open("../App.tsx", desktop);
  await importRun(app, "grid.sonde", gridText(8, 480, "2026-02-10T10:00:00Z"));
  await app.press("id:run-pane-mode-time");
  await app.waitFor("id:time-pane");
  await reach(app, "id:heat", "where");
  await reach(app, "id:prefix-latency", "where");
}, 120000);

test("a shared run is one file, opened by the system, never as a file: address", async () => {
  // the system's opener stood in for: what sonde asks it to open
  const opened: string[] = [];
  const app = await open("../App.tsx", { ...desktop, modules: { "sonde/native": { "Runs.openPage": async (path: string) => void opened.push(path) } } });
  await openExample(app);
  await app.waitFor("id:run-summary", { timeout: 10000 });
  await app.press("id:run-more");
  await app.chooseMenuItem("Share as a web page");
  const noViewer = "text:Copied the command that makes the web page";
  const shared = "text:The run is open in your browser";
  await app.waitUntil(() => app.shows(shared) || app.shows(noViewer), { timeout: 10000 });
  // never openUrl: it opens no file: address (Native Shell refuses it)
  expect(app.openedUrls()).toEqual([]);
  if (app.shows(noViewer)) {
    // a build without the viewer (CI's test job) copies the command that makes the page instead
    expect(app.clipboard()).toContain("sonde share");
    return;
  }
  await app.waitFor("text:/^The page is one file, .*\\.html: send it as you would the run\\.$/");
  expect(opened).toHaveLength(1);
  expect(opened[0]).toMatch(/\.html$/);
});

test("relative times read in the app's language", async () => {
  const app = await demo();
  // a job of sonde's own: a bucket's multipart scan, listed with its age
  await place(app, "multipart");
  await app.waitFor("id:lifecycle-verdict", { timeout: 10000 });
  await place(app, "jobs");
  await app.waitUntil(() => app.texts().some((x) => /^(\d+ (min|h|d)|now)$/.test(x)), { timeout: 5000 });
  await place(app, "settings");
  await app.press("label:Language");
  await app.press("text:中文");
  await app.waitFor("text:通用");
  await app.keyboard.press("mod+w");
  await place(app, "jobs");
  // its age, in Chinese, and no longer in English
  await app.waitUntil(() => app.texts().some((x) => /^(\d+ (分钟|小时|天)|刚刚)$/.test(x)), { timeout: 5000 });
  expect(app.texts().some((x) => /^(\d+ (min|h|d)|now)$/.test(x))).toBe(false);
  await place(app, "settings");
  await app.press("label:语言");
  await app.press("text:English");
  await app.waitFor("text:General");
});


test("run again from a run: the program after a change, the newest run, shown as itself (its History holds it against the run before)", async () => {
  const app = await demo();
  await app.type("id:run-command", sh.get("README.md"));
  // (the button follows the field a frame later)
  await app.waitUntil(() => app.enabled("id:run-start"), { timeout: 10000 });
  await app.press("id:run-start");
  await runView(app);
  // the Runs place has no list of programs beside its runs: a program over its runs is a run's History
  expect(app.shows("id:runs-by")).toBe(false);
  // the run in a line: its time account (in its headline, or its tooltip under the verdict) without the counts its
  // figures say; where most of it went in its tooltip
  await app.waitFor("label:/Time .*: your program's own .* · waiting on the store /", { timeout: 10000 });
  expect(app.shows("text:/indicative/")).toBe(false);
  await app.waitFor("id:run-again", { timeout: 10000 });
  const { api } = await import("../src/native");
  const before = api.runs.list().length;
  await againToItsEnd(app);
  // it ran as the newest run, and its own view stays once it ended: no comparison opened in its place
  expect(api.runs.list().length > before).toBe(true);
  // (a while for what would open one: nothing marks that nothing opened)
  await app.wait(1500);
  expect(app.shows("id:compare")).toBe(false);
  expect(app.shows("id:run-pane")).toBe(true);
  expect(app.shows("id:run-0 >> label:Live")).toBe(false);
});

test("a run's notification: Show findings opens its first, Run again runs it once more, from wherever the app is", async () => {
  const app = await open("./fixtures/notified.tsx", live);
  await place(app, "endpoints");
  await openDemo(app);
  await place(app, "run");
  // the same key read again and again: a finding
  await app.type("id:run-command", sh.times(10, sh.get("README.md")));
  await runCommand(app);
  await runView(app);
  await app.waitFor("id:observations", { timeout: 15000 });
  await app.waitUntil(() => !app.shows("id:run-0 >> label:Live") && app.shows("id:run-again"), { timeout: 30000 });
  await place(app, "endpoints");
  await app.keyboard.press("mod+alt+f");
  await app.waitFor("id:fix", { timeout: 15000 });
  const { api } = await import("../src/native");
  const before = api.runs.list().length;
  await place(app, "endpoints");
  await app.keyboard.press("mod+alt+g");
  await app.waitUntil(() => api.runs.list().length > before, { timeout: 15000 });
  await app.waitUntil(() => !app.shows("id:run-0 >> label:Live") && app.shows("id:run-again"), { timeout: 30000 });
  // (once, and once only)
  await app.wait(1000);
  expect(api.runs.list().length).toBe(before + 1);
}, 90000);

test("a run tried under faults: said before it runs, followed on its History as it goes, its trial opened and marked as one", async () => {
  const app = await demo();
  await app.type("id:run-command", sh.curl(`-X PUT --data hello ${sh.url("demo/trial.txt")} -o ${sh.sink}`));
  // (the button follows the field a frame later)
  await app.waitUntil(() => app.enabled("id:run-start"), { timeout: 10000 });
  await app.press("id:run-start");
  await runView(app);
  // the run's view: its ⋯ (and the palette) tries it under faults
  await runAction(app, "Try under faults…");
  await app.waitFor("id:trial-plan", { timeout: 10000 });
  // what the run did chooses the scenarios: the two every program meets, and (it writes) the lost answer
  expect(app.shows("id:trial-scenario-slowdown")).toBe(true);
  expect(app.shows("id:trial-scenario-error")).toBe(true);
  // a clock skew only for an SDK that retries it (curl does not)
  expect(app.shows("id:trial-scenario-skew")).toBe(false);
  expect(app.shows("id:trial-scenario-lost-answer")).toBe(true);
  // and one request refused for good, which every program can meet
  expect(app.shows("id:trial-scenario-denied")).toBe(true);
  expect(app.shows("id:trial-scenario-fail-complete")).toBe(false);
  // it writes, and on the demo's store each run starts from the same data: a crash and two copies too
  expect(app.shows("id:trial-scenario-crash")).toBe(true);
  expect(app.shows("label:Run 6 trials")).toBe(true);
  // one scenario taken off, the others run (the recording policy is the only limit)
  // the command names no {trial}: the runs write where the clean run wrote
  expect(app.shows("id:trial-shares")).toBe(true);
  await app.press("id:trial-scenario-error");
  await app.press("id:trial-scenario-denied");
  await app.press("id:trial-scenario-crash");
  await app.press("id:trial-scenario-two-copies");
  await app.waitFor("label:Run 2 trials");
  await app.press("id:trial-start");
  // started, the dialog closes: the run's History follows the trial, how far it is, its Stop
  await app.waitFor("id:trial-dialog", { state: "gone", timeout: 10000 });
  await app.waitFor("id:history-trials", { timeout: 10000 });
  expect(app.shows("id:trial-error")).toBe(false);
  await app.waitUntil(() => !app.shows("id:trial-cancel"), { timeout: 60000 });
  expect(app.shows("id:trial-slowdown")).toBe(true);
  expect(app.shows("id:trial-lost-answer")).toBe(true);
  expect(app.shows("text:Waiting")).toBe(false);
  // a finished scenario, pressed: its own run (it is in no list), in Runs, marked as a trial (a row opens once the
  // whole trial has ended and its verdicts are kept)
  await app.waitUntil(() => pressable(app, "id:trial-slowdown"), { timeout: 10000 });
  await app.press("id:trial-slowdown");
  await app.waitFor("id:trial-note", { timeout: 10000 });
  expect(app.shows("text:/^A trial of curl under “The store asks to slow down”/")).toBe(true);
  // no run of its own: not run again, no Runs of its own
  expect(app.shows("id:run-again")).toBe(false);
  // (its tab stays in its place, dimmed: tabs do not come and go by run)
  expect(app.enabled("id:run-pane-mode-runs")).toBe(false);
  // its injected request is marked where requests are listed, and in full
  await app.press("id:run-pane-mode-operations");
  await app.press("text:/^PutObject demo\\/trial.txt/");
  await app.waitFor("id:operation-detail");
  expect(app.shows("id:op-request-injected")).toBe(true);
  await app.press("id:op-request-0");
  await app.waitFor("id:record-injected");
  await app.press("id:inspector-close");
  // and the way back to the run it is a trial of
  await app.press("id:trial-open-clean");
  await app.waitFor("id:trial-note", { state: "gone", timeout: 10000 });
  await app.waitUntil(() => app.shows("id:run-pane-mode-runs") && app.enabled("id:run-pane-mode-runs"), { timeout: 10000 });
  expect(app.shows("id:trial-note")).toBe(false);
  // the verdicts stay on the run's History, each a way into its run again
  await app.press("id:run-pane-mode-runs");
  await app.waitFor("id:history-trials", { timeout: 10000 });
  expect(app.shows("id:trial-slowdown")).toBe(true);
}, 120000);

test("a program killed after a write and run again: what it lost is said on its History, before what changed", async () => {
  const app = await demo();
  // it goes by its marker, and writes the marker first: ended between the two writes, the run after it does nothing
  const put = (key: string) => sh.curl(`-X PUT --data hello ${sh.url(`demo/${key}`)} -o ${sh.sink}`);
  await app.type("id:run-command", `${sh.curl(`-f ${sh.url("demo/crash/done")} -o ${sh.sink}`)} || (${sh.seq(put("crash/done"), put("crash/part"))})`);
  await app.waitUntil(() => app.enabled("id:run-start"), { timeout: 10000 });
  await app.press("id:run-start");
  await runView(app);
  await app.waitUntil(() => !app.shows("id:run-stop"), { timeout: 20000 });
  await runAction(app, "Try under faults…");
  await app.waitFor("id:trial-plan", { timeout: 10000 });
  // the data's alone
  for (const name of ["slowdown", "error", "denied", "lost-answer"]) await app.press(`id:trial-scenario-${name}`);
  await app.waitFor("label:Run 2 trials");
  await app.press("id:trial-start");
  await app.waitFor("id:trial-dialog", { state: "gone", timeout: 10000 });
  await app.waitFor("id:history-trials", { timeout: 10000 });
  await app.waitUntil(() => !app.shows("id:trial-cancel"), { timeout: 90000 });
  await app.waitUntil(() => pressable(app, "id:trial-crash"), { timeout: 10000 });
  expect(app.shows("label:/^Broke: Killed after a write, then run again/")).toBe(true);
  expect(app.shows("id:trial-two-copies")).toBe(true);
  // its own run opens as any trial's
  await pressFor(app, "id:trial-crash", "id:trial-note");
}, 150000);

test("quitting ends the program being recorded and leaves its run a finished file", async () => {
  const app = await demo();
  // a request, then a program that would outlive the app
  await app.type("id:run-command", sh.seq(sh.get("README.md"), "echo fetched", sh.pause(60)));
  await app.waitUntil(() => app.enabled("id:run-start"), { timeout: 10000 });
  await app.press("id:run-start");
  await app.waitFor("id:run-terminal", { timeout: 10000 });
  // (its request is answered before it prints; its record written: its operation shown)
  await app.waitFor("text:fetched", { timeout: 10000 });
  await app.waitFor("text:/GetObject demo\\/README\\.md/", { timeout: 10000 });
  expect(app.shows("id:run-stop")).toBe(true);
  // what `Application.on("quit")` runs: the system waits 200 ms for it
  const { api } = await import("../src/native");
  const began = Date.now();
  const ended = await api.runs.quit();
  const took = Date.now() - began;
  expect(ended.program).toBe(true);
  expect(ended.trial).toBe(false);
  expect(typeof ended.run).toBe("string");
  expect(took < 200).toBe(true);
  // the program is gone, and the run is a finished one: nothing is still recording
  await app.waitFor("id:run-stop", { state: "gone", timeout: 5000 });
  const kept = api.runs.list().find((s) => s.path === ended.run);
  expect(kept?.live).toBe(false);
  expect(kept?.requests).toBe(1);
  // nothing left to end: quitting again says so
  const again = await api.runs.quit();
  expect(again.program).toBe(false);
  expect(again.run).toBe(null);
});

/** A command that reads one key ten times on its first run and once after: the finding it makes
 * ("read 10 times") is fixed by the second run. The marker that tells the runs apart is the test's own. */
function fixable() {
  const marker = sh.temp(`sonde-fixed-${Date.now()}`);
  // (a pause first: the run opens as it starts, before it has anything to compare)
  return sh.seq(sh.pause(1), sh.once(marker, 10, 1, sh.get("README.md")));
}

test("56: two days of a log: its own clock, the folder that slowed and from when, and who changed since the day before", async () => {
  const app = await demo();
  await importRun(app, "log-1.sonde", logText("2026-01-07T00:00:00Z"));
  await importRun(app, "log-2.sonde", logText("2026-01-08T00:00:00Z", true));
  // the finding: where, how much, and since when, by the log's clock
  await app.waitFor("text:/^GetObject under shop\\/prices\\/ took .* times as long from 2026-01-08 05:\\d\\d UTC/", { timeout: slow(10000) });
  await app.press("id:run-pane-mode-time");
  await app.waitFor("id:time-pane", { timeout: slow(10000) });
  // the chart answers with the folder, not with every request's median; no moment is said from the run's start
  await scrollTo(app, "id:time-pane", "text:/^Yes, in one folder: GetObject shop\\/prices\\/ from 05:\\d\\d UTC, and still at the end/", 300);
  expect(app.texts().some((t) => /^\+\d[\d.,]*\s(ms|s|min|h)\b/.test(t))).toBe(false);
  // one or two requests a minute, said so: never "0.0/s"
  expect(app.texts().some((t) => /: \d+(\.\d)?\/min$/.test(t))).toBe(true);
  expect(app.texts().some((t) => /\b0\.0\/s/.test(t))).toBe(false);
  // times to the second tell no requests in flight
  expect(app.texts().some((t) => /in flight/.test(t))).toBe(false);
  // against the day before: who stopped, first, and who got slower
  await app.waitUntil(() => pressable(app, "id:run-pane-mode-runs"), { timeout: slow(20000) });
  await app.press("id:run-pane-mode-runs");
  await app.waitFor("id:compare-sender-0", { timeout: slow(20000) });
  expect(app.shows("text:/^shop-export no longer sends PutObject to shop\\/exports\\/: 72 requests before, none now/")).toBe(true);
  expect(app.shows("text:/^shop-web: GetObject under shop\\/prices\\/ took /")).toBe(true);
  // (and no waiting, which times to the second do not tell)
  expect(app.texts().some((t) => t.startsWith("1,512 → 1,440 requests") && !t.includes("Waiting on the store"))).toBe(true);
}, 120000);

test("the fix loop: a finding fixed by the next run is said fixed, with what it saved, in its run and compared", async () => {
  const app = await demo();
  const cmd = fixable();
  for (let i = 0; i < 2; i++) {
    if (!app.shows("id:run-command")) await app.press("id:nav-runs");
    await app.clear("id:run-command");
    await app.type("id:run-command", cmd);
    await runCommand(app);
    await runView(app);
    // the first run: its finding, and no run before it to be held to
    if (i === 0) {
      await app.waitFor("text:/demo\\/README\\.md was read 10 times/", { timeout: 10000 });
      expect(app.shows("id:since-run")).toBe(false);
      // acting on it, estimated, said once: on its row (no line for all of them, for one)
      expect(app.shows("id:observation-saving-0")).toBe(true);
      expect(app.shows("id:what-if")).toBe(false);
    }
  }
  // the second: what changed since the run before, the finding fixed with what it saved
  await app.waitFor("id:since-run", { timeout: 10000 });
  // in the headline, short: the findings counted, then the requests and the run's time before → after
  expect(app.shows("text:/^since before: 1 fixed · 10 → 1 requests, /")).toBe(true);
  // whole, where the pointer rests: the finding fixed with what it saved, then the figures
  // (the one fixed, named: what it was, then what it saved)
  expect(app.shows("label:/^Since the run before: fixed: demo\\/README\\.md was read 10 times.* — [^·]*(attributed|within noise)\\)? · Requests\\s10\\s→\\s1/")).toBe(true);
  // pressed: the run's History, where the two are compared: the finding fixed with its measured saving
  await pressFor(app, "id:since-run", "id:history-pane");
  await app.waitFor("id:run-change", { timeout: 10000 });
  await app.waitFor("id:compare-finding-0");
  expect(app.shows("id:compare-saved-0")).toBe(true);
  await app.press("id:run-pane-mode-operations");
  await app.waitFor("id:since-run", { timeout: 10000 });
  expect((await runMenu(app))[0]).toMatch(/from curl /);
});

test("what broke under faults is a finding of the run, its fix in the inspector; Run trials again asks the plan anew, each scenario with its history", async () => {
  const app = await demo();
  await app.type("id:run-command", sh.curl(`-X PUT --data hello ${sh.url("demo/again.txt")} -o ${sh.sink}`));
  await app.waitUntil(() => app.enabled("id:run-start"), { timeout: 10000 });
  await app.press("id:run-start");
  await runView(app);
  // the slowdown alone: curl does not retry the write it was refused, and exits 0
  const slowdownAlone = async () => {
    await runAction(app, "Try under faults…");
    await app.waitFor("id:trial-plan", { timeout: 10000 });
    for (const s of ["error", "denied", "skew", "lost-answer", "crash", "two-copies"]) if (app.shows(`id:trial-scenario-${s}`)) await app.press(`id:trial-scenario-${s}`);
    await app.waitFor("label:Run 1 trial");
    await app.press("id:trial-start");
    await app.waitFor("id:trial-dialog", { state: "gone", timeout: 10000 });
    await app.waitFor("id:history-trials", { timeout: 10000 });
    await app.waitUntil(() => !app.shows("id:trial-cancel"), { timeout: 60000 });
  };
  await slowdownAlone();
  await app.waitFor("label:Broke: The store asks to slow down", { timeout: 10000 });
  // a row per scenario: what to change is the trial finding's fix (in the inspector), not a row of its own here
  expect(app.shows("id:trial-advice")).toBe(false);
  // where it turned: the request it broke at
  expect(app.shows("text:/ · at PutObject \\S*again\\.txt$/")).toBe(true);
  // no dialog of results, no "Try again what broke": the plan is asked anew
  expect(app.shows("id:trial-again-here")).toBe(false);
  // what broke is among the run's findings, like any other: chosen, its fix in the inspector
  await app.press("id:run-pane-mode-operations");
  await app.waitFor("text:/^broke under slowdown: /i", { timeout: 10000 });
  await app.press("text:/^broke under slowdown: /i");
  await app.waitFor("id:inspector >> id:fix", { timeout: 10000 });
  expect(app.shows("id:fix-code")).toBe(true);
  // Run trials again, from the History: the plan again, then its history over the program's runs
  await app.press("id:run-pane-mode-runs");
  await app.waitFor("id:trial-again", { timeout: 10000 });
  await app.press("id:trial-again");
  await app.waitFor("id:trial-plan", { timeout: 10000 });
  await app.press("id:trial-close");
  await app.waitFor("id:trial-dialog", { state: "gone", timeout: 10000 });
  await slowdownAlone();
  await app.waitFor("id:trial-history-slowdown", { timeout: 10000 });
  expect(app.shows("text:/^Broke in \\d+ of \\d+ runs, since /")).toBe(true);
}, 180000);

test("why slow: Group by is the by-kind table's title, in one place; a request's inspector shows its key's history", async () => {
  const app = await open("../App.tsx", desktop);
  await openExample(app);
  await app.waitFor("id:run-summary", { timeout: 10000 });
  // the operations are never grouped: Group by is the Time pane's table by kind, its title a press away (35.0)
  expect(app.shows("id:group-by")).toBe(false);
  await app.press("id:run-pane-mode-time");
  await reach(app, "id:by-operation", "latency");
  expect(app.shows("label:Group by: Kind of request")).toBe(true);
  // (once the pane has its width: narrower, a table drops its last columns first)
  await app.waitFor("text:/^Cost \\(USD/", { timeout: 5000 });
  // by prefix: the same table, its question its own
  await app.press("id:group-by");
  await app.chooseMenuItem("Prefix");
  await app.waitFor("id:by-group", { timeout: 10000 });
  expect(app.shows("text:Which prefixes were slow or failed?")).toBe(true);
  expect(app.shows("id:by-operation")).toBe(false);
  // back by kind, a kind pressed is its operations: select, inspect, act
  await app.press("id:group-by");
  await app.chooseMenuItem("Kind of request");
  await app.waitFor("id:by-operation", { timeout: 10000 });
  await app.press("id:by-operation >> text:PutObject");
  await app.waitFor("id:operations");
  await app.waitFor("text:/^PutObject · \\d+ of 34 operations$/");
  await app.press("id:clear-filter");
  await app.waitUntil(() => !app.shows("id:clear-filter"), { timeout: 3000 });
  // the hot key: every one of its requests, the one shown marked, another a press away
  await app.press("text:manifest 3 written");
  await app.waitFor("id:operation-detail");
  await app.press("id:op-request-4");
  await app.waitFor("id:record-detail");
  await app.waitFor("id:key-history", { timeout: 10000 });
  await app.press("id:key-request-0");
  await app.waitFor("id:record-detail");
});

test("the least window keeps what a run is: its command, its headline and its figures in a line", async () => {
  const app = await open("../App.tsx", { ...desktop, width: 900, height: 560 });
  await openExample(app);
  await app.waitFor("id:run-summary", { timeout: 10000 });
  expect(app.shows("id:run-headline")).toBe(true);
  for (const id of ["rate", "errors", "latency", "bytes", "inFlight"]) expect(app.shows(`id:signal-${id}`)).toBe(true);
  // History too
  await app.press("id:run-pane-mode-runs");
  await app.waitUntil(() => app.shows("id:history-pane") || app.shows("text:/^One run so far/"), { timeout: slow(10000) });
  expect(app.shows("id:run-headline")).toBe(true);
});

test("a short pane's header folds only for a board that, given its room, still scrolls; the strip's first group brings it back", async () => {
  const app = await open("../App.tsx", { ...desktop, width: 900, height: 560 });
  await openExample(app);
  await app.waitFor("id:run-summary", { timeout: 10000 });
  await app.press("id:run-pane-mode-time");
  await app.waitFor("id:time-pane");
  // a group's name: a heading holding the button that folds it
  expect(app.accessibility("id:board-whole >> role:header >> nth=0")?.level).toBe(2);
  expect(app.accessibility("id:board-fold-whole")?.expanded).toBe(true);
  // scrolled down, the header folds to its command; the strip's first group is the board's top, and the figures are back
  await app.scroll("id:time-pane", 1200);
  await app.waitUntil(() => !app.shows("id:run-headline"));
  await app.press("id:board-groups-whole");
  await app.waitFor("id:run-headline");
  // every group folded: the board its strip and five names
  for (let pass = 0; pass < 4; pass++)
    for (const g of ["whole", "data", "traffic", "latency", "errors", "where"]) if (app.shows(`id:board-folded-${g}`) === false && app.shows(`id:board-fold-${g}`)) await app.press(`id:board-fold-${g}`);
  // the window made so that the board overflows its pane by 60 points, less than the header gives back when it folds
  const last = ["where", "errors", "latency", "traffic", "whole"].find((g) => app.shows(`id:board-${g}`))!;
  const over = () => app.layout(`id:board-${last}`)!.y + app.layout(`id:board-${last}`)!.height + 16 - (app.layout("id:time-pane")!.y + app.layout("id:time-pane")!.height);
  await app.setViewport(900, 560 + Math.round(over()) - 60);
  expect(Math.abs(over() - 60)).toBeLessThan(8);
  // wheel steps down past AWAY (48) and up again: the header stays as it is (it never folds, to be clamped back and
  // unfold at once)
  const seen: boolean[] = [];
  for (const by of [10, 10, 10, 10, 10, -10, -10, -10, -10, -10]) {
    await app.scroll("id:time-pane", by);
    await app.wait(50);
    seen.push(app.shows("id:run-headline"));
  }
  expect(seen.every((x) => x)).toBe(true);
  // (the groups opened again: what is folded is kept)
  for (const g of ["whole", "data", "traffic", "latency", "errors", "where"]) if (app.shows(`id:board-folded-${g}`)) await app.press(`id:board-fold-${g}`);
});

test("a program's newest run past its baseline says so in the sidebar", async () => {
  const app = await demo();
  // one read, then (the marker there) ten: the second run is past the first, its baseline
  const cmd = sh.once(sh.temp(`sonde-worse-${Date.now()}`), 1, 10, sh.get("README.md"));
  await app.clear("id:run-command");
  await app.type("id:run-command", cmd);
  await runCommand(app);
  await runView(app);
  await app.press("id:run-pane-mode-runs");
  await app.waitFor("id:history-pane", { timeout: slow(10000) });
  await app.press("id:history-baseline");
  await app.waitFor("label:Clear baseline");
  await place(app, "run");
  await app.clear("id:run-command");
  await app.type("id:run-command", cmd);
  await runCommand(app);
  await runView(app);
  await place(app, "runs");
  await app.waitFor("id:run-0 >> id:run-past", { timeout: 10000 });
  expect(app.shows("id:run-0 >> text:past its baseline")).toBe(true);
  // what changed since the run before, in place of its time: nine requests more
  expect(app.shows("id:run-0 >> id:run-note")).toBe(true);
  expect(app.shows("id:run-0 >> text:/\\+9 req$/")).toBe(true);
  // the run before it is the baseline: within, no mark
  expect(app.shows("id:run-1 >> id:run-past")).toBe(false);
}, 120000);

posix("a run written with -o is listed and opened, never offered Rename or Delete, and can be its program's baseline", async () => {
  const app = await demo();
  await app.clear("id:run-command");
  await app.type("id:run-command", elsewhereCommand("python agent_elsewhere.py"));
  await runCommand(app);
  await runView(app);
  await place(app, "runs");
  await app.waitFor("text:agent_elsewhere.py", { timeout: 10000 });
  // its row's menu: opened, shared, its path copied; nothing that would fail on a file that is not sonde's
  await app.rightClick("text:agent_elsewhere.py");
  const row = app.menu()!.map((m) => m.label);
  await app.closeMenu();
  expect(row).toContain("Copy file path");
  expect(row).not.toContain("Rename…");
  expect(row).not.toContain("Delete…");
  // its own ⋯ the same
  await app.press("text:agent_elsewhere.py");
  await app.waitFor("text:$ python agent_elsewhere.py", { timeout: 10000 });
  const more = await runMenu(app);
  expect(more).toContain("Copy file path");
  expect(more).not.toContain("Rename…");
  expect(more).not.toContain("Delete…");
  // it can be its program's baseline, as `sonde check --set-baseline` makes it (34.2)
  await app.press("id:run-pane-mode-runs");
  await app.waitFor("id:history-baseline", { timeout: 10000 });
  expect(app.enabled("id:history-baseline")).toBe(true);
  await app.press("id:history-baseline");
  await app.waitFor("label:Clear baseline", { timeout: 10000 });
  // a run of the runs folder still has all three
  await app.rightClick("id:run-0");
  const own = app.menu()!.map((m) => m.label);
  await app.closeMenu();
  expect(own).toContain("Rename…");
  expect(own).toContain("Delete…");
}, 120000);

test("Run with no command says why on press", async () => {
  const app = await demo();
  await app.clear("id:run-command");
  expect(app.enabled("id:run-start")).toBe(true);
  await app.press("id:run-start");
  await app.waitFor("text:Type the command to run", { timeout: 3000 });
  expect(app.shows("id:run-pane")).toBe(false);
});

test("the operations copied are a table wherever they are pasted: text by tabs, and HTML", async () => {
  const app = await open("../App.tsx", desktop);
  await importRun(app, "copied.sonde", runText(5, "python <copied>.py", "2026-01-05T09:00:00Z"));
  await app.waitFor("id:operations", { timeout: 15000 });
  await runAction(app, "Copy the operations as a table");
  await app.waitUntil(() => !!app.clipboardItem()?.html, { timeout: 10000 });
  const { text, html } = app.clipboardItem()!;
  const lines = text.split("\n");
  expect(lines[0].split("\t").length).toBe(5);
  // a row of the one is a row of the other
  expect(html!.split("<tr>").length - 1).toBe(lines.length);
  expect(html).toContain(`<th>${lines[0].split("\t")[1]}</th>`);
  expect(html).toContain("<td>");
});

test("the operations are where they were left, sorted as they were, once another pane was looked at", async () => {
  const app = await open("../App.tsx", desktop);
  await importRun(app, "left.sonde", runText(600, "python left.py", "2026-01-04T09:00:00Z"));
  await runView(app);
  await app.press("id:run-pane-mode-operations");
  await app.waitFor("id:operations");
  const shown = () => app.texts().filter((x) => /^GetObject .*part-\d+/.test(x));
  await app.waitUntil(() => shown().length > 5, { timeout: 10000 });
  const top = shown()[0];
  // the longest first, then down to rows the top does not show
  await app.press("id:sort:duration");
  await app.waitUntil(() => shown().length > 5 && shown()[0] !== top, { timeout: 10000 });
  const sorted = shown()[0];
  await app.scroll("id:operations", 3000);
  await app.waitUntil(() => shown().length > 5 && shown()[0] !== sorted, { timeout: 10000 });
  const took = () => app.texts().filter((x) => /^[\d.]+\sms$/.test(x))[0];
  // (the rows on screen, whichever order the table drew them in as it was scrolled)
  const rows = () => shown().sort().join();
  const [left, ms] = [rows(), took()];
  await app.press("id:run-pane-mode-time");
  await app.waitFor("id:operations", { state: "gone" });
  await app.press("id:run-pane-mode-operations");
  await app.waitUntil(() => rows() === left && took() === ms, { timeout: 10000 });
}, 120000);

test("a count of thousands is grouped in the sidebar, in English and Chinese (1,500 requests)", async () => {
  const app = await open("../App.tsx", desktop);
  await importRun(app, "grouped.sonde", runText(1500, "python grouped_counts.py", "2026-01-03T09:00:00Z"));
  // (its row, among however many runs the tests before made: the run opened, its row in view)
  // (the row's line starts with its count)
  const row = (n: string) => app.texts().some((x) => x.trim().startsWith(n));
  await app.waitUntil(() => row("1,500 requests ·"), { timeout: 10000 });
  expect(row("1500 requests")).toBe(false);
  await language(app, "zh");
  try {
    await app.press("id:nav-runs");
    await app.waitUntil(() => row("1,500 个请求 ·"), { timeout: 10000 });
  } finally {
    await language(app, "en");
  }
}, 120000);

test("the Time pane lays the program's lines and its operations over its requests, and says how one of them grows", async () => {
  const app = await open("../App.tsx", desktop);
  await importRun(app, "commits.sonde", commitsText(9, (i) => 2 * i, "2026-01-03T10:00:00Z"));
  await app.press("id:run-pane-mode-time");
  await app.waitFor("id:layers", { timeout: 10000 });
  const said = (text: string) => app.texts().some((x) => x.includes(text));
  // a line of the program, and the operations it did, over one time
  expect(app.shows("label:/commit_orders.py:12 save/") || said("commit_orders.py:12 save")).toBe(true);
  const reach = async (id: string) => {
    await scrollTo(app, "id:time-pane", id, 250);
  };
  await reach("id:op-kinds");
  expect(said("9 commits to demo/orders")).toBe(true);
  // each reads two files more of the log than the one before
  await reach("id:growing");
  expect(said("each takes more requests than the one before")).toBe(true);
}, 120000);

test("the Time pane opens on the whole run and what sent its requests, one choice in all of it, and says which step moved", async () => {
  const app = await open("../App.tsx", desktop);
  await importRun(app, "paths-1.sonde", pathsText(800, "2026-01-05T10:00:00Z"));
  await app.press("id:run-pane-mode-time");
  const said = (text: string) => app.texts().some((x) => x.includes(text));
  // from its start to its exit, each part named
  await app.waitFor("id:whole", { timeout: 10000 });
  expect(said("Sleeping took 56% of the run (800\u00a0ms), most of it at walk.py:20 nap")).toBe(true);
  // (and what the hook wrote of it is no request: 44.0's list counted those lines)
  expect(said("30 requests · demo")).toBe(true);
  for (const s of ["sleeping", "store", "computing", "loading"]) expect(app.shows(`id:whole-${s}`)).toBe(true);
  // a part pressed: its lines, and the charts under it keep to it; pressed again, let go
  await app.press("id:whole-sleeping");
  await app.waitFor("id:whole-lines", { timeout: 3000 });
  expect(app.shows("id:whole-lines >> text:walk.py:20 nap")).toBe(true);
  await app.press("id:whole-sleeping");
  await app.waitUntil(() => !app.shows("id:whole-lines"), { timeout: 3000 });
  await reach(app, "id:layers");
  expect(said("Process 7") && said("Process 8")).toBe(true);
  // the helper's requests, its callers'
  await reach(app, "id:paths");
  expect(said("walk.py:3 fetch sent 30 of the 30 requests, 20 of them for walk.py:5 orders")).toBe(true);
  expect(app.shows("label:/^walk.py:5 orders, 20 requests/")).toBe(true);
  await app.press("id:paths-measure >> text:Requests");
  // the same program again, its sleep shorter: which step moved
  await importRun(app, "paths-2.sonde", pathsText(300, "2026-01-05T11:00:00Z"));
  await app.press("id:run-pane-mode-time");
  await reach(app, "id:steps");
  expect(said("Sleeping: 500\u00a0ms less")).toBe(true);
}, 120000);

// (a Python that says its lines, by sh: Windows' tests have no curl of this form)
posix("a program that stops getting on says where while it is still there: its line, on the Time pane, live", async () => {
  const app = await demo();
  const get = sh.get("README.md");
  // (its nap in a module of its own: a program of the standard library alone is not looked into)
  const twice = `${get}; ${get}`;
  const write = (name: string, lines: string[]) => `printf '%s\\n' ${lines.map((l) => `'${l}'`).join(" ")} > "$SONDE_DATA_DIR/${name}"`;
  await app.type("id:run-command", [write("stuck.py", ["import time", "def nap():", "    time.sleep(600)"]), write("stuck_job.py", ["import stuck", "stuck.nap()"]), twice, `exec python3 "$SONDE_DATA_DIR/stuck_job.py"`].join("; "));
  await runCommand(app);
  await app.waitFor("id:run-pane", { timeout: slow(15000) });
  await app.press("id:run-pane-mode-time");
  await app.waitFor("id:whole", { timeout: slow(20000) });
  // no request more comes: what it is at does all the same, and grows
  await app.waitFor("text:/nothing got done for .*the program slept/i", { timeout: slow(20000) });
  expect(app.shows("id:running-pill")).toBe(true);
  await app.press("id:whole-sleeping");
  await app.waitFor("id:whole-lines");
  expect(app.shows("text:/stuck\\.py:3 nap/")).toBe(true);
  await app.press("id:running-pill");
  await app.waitFor("id:run-stop");
  await app.press("id:run-stop");
  await app.waitFor("id:running-pill", { state: "gone", timeout: slow(10000) });
}, 120000);

test("the Time pane says what decided how long a run took, what sending again cost, and what it used, one choice in all", async () => {
  const app = await open("../App.tsx", desktop);
  await importRun(app, "throttled.sonde", throttledText(4, "2026-01-06T10:00:00Z"));
  await app.press("id:run-pane-mode-time");
  await app.waitFor("id:time-pane");
  const said = (text: string) => app.texts().some((x) => x.includes(text));
  // the chain that decided it, on the first view: most of it the waits to send again
  await reach(app, "id:critical");
  expect(said("waiting to send one again")).toBe(true);
  expect(said("load.py:8 save")).toBe(true);
  // the processors, the memory and the bytes on one time with the requests
  await reach(app, "id:resources");
  for (const x of ["flight", "up", "cpu", "memory"]) await reach(app, `id:resource-${x}`);
  // each call sent again, and the line it was for; pressed, that line is what the charts show
  await reach(app, "id:retries");
  expect(said("4 calls took 4 more attempts")).toBe(true);
  await reach(app, "id:retry-group");
  await app.press("id:retry-group >> nth=0");
  await reachUp(app, "id:layers-all");
  await app.press("id:layers-all");
  await app.waitFor("id:layers-all", { state: "gone", timeout: 3000 });
  expect(app.texts().filter((x) => x.includes("%{"))).toEqual([]);
}, 120000);

test("the Time pane says what became of the bytes, and what could go at once and what has to wait", async () => {
  const app = await open("../App.tsx", desktop);
  await importRun(app, "copies.sonde", copiesText(12, 6, "2026-01-07T10:00:00Z"));
  await app.press("id:run-pane-mode-time");
  await app.waitFor("id:time-pane");
  const said = (text: string) => app.texts().some((x) => x.includes(text));
  // a round at a time: a key written again waits for its write before
  await reach(app, "id:order");
  expect(said("What could go at once, and what has to wait?")).toBe(true);
  expect(said("copies.py:9 keep")).toBe(true);
  // the bytes read only to be written back elsewhere, from their folder to where they went
  await reach(app, "id:data");
  await reach(app, "id:data-flow");
  expect(said("read and written elsewhere as it was")).toBe(true);
  expect(said("in/ ·") && said("out/ ·")).toBe(true);
  expect(app.texts().filter((x) => x.includes("%{"))).toEqual([]);
}, 120000);

test("the Time pane says what became of each failure, down to its request, and which line wrote over which", async () => {
  const app = await open("../App.tsx", desktop);
  await importRun(app, "sweep.sonde", passedOverText(5, 6, "2026-01-08T10:00:00Z"));
  await app.press("id:run-pane-mode-time");
  await app.waitFor("id:time-pane");
  const said = (text: string) => app.texts().some((x) => x.includes(text));
  // five of the six writes replaced the one before, which nothing had read
  await reach(app, "id:over-press");
  expect(said("5 writes took the place of another of the run, on 1 key")).toBe(true);
  expect(said("sweep.py:9 flush · 5")).toBe(true);
  // a line pressed (with no pointer, the first) is every chart's choice; again lets it go
  await app.press("id:over-press");
  await app.waitFor("label:Show all, not sweep.py:9 flush", { timeout: 5000 });
  await app.press("id:over-press");
  await app.waitFor("label:Show all, not sweep.py:9 flush", { state: "gone", timeout: 5000 });
  // five deletes refused, and the program went on and ended well; the read was sent again and answered
  await reach(app, "id:aftermath");
  expect(said("Went on regardless · 5")).toBe(true);
  expect(said("Sent again, answered · 1")).toBe(true);
  expect(app.texts().filter((x) => x.includes("%{"))).toEqual([]);
  // a failure pressed is its first request, in full
  await app.press("id:aftermath-press");
  await app.waitFor("id:record-detail", { timeout: 5000 });
}, 120000);

test("History draws what each run's time went to, and says which commit changed it", async () => {
  const app = await open("../App.tsx", desktop);
  const runs: [number, string][] = [[200, "aaaaaaa1"], [200, "aaaaaaa1"], [900, "bbbbbbb2"], [900, "bbbbbbb2"]];
  for (const [k, [nap, commit]] of runs.entries()) await importRun(app, `makeup${k}.sonde`, pathsText(nap, `2026-03-0${k + 1}T10:00:00Z`, commit).replace("walk_paths.py", "walk_history.py"));
  await app.press("id:run-pane-mode-runs");
  await scrollTo(app, "id:history-pane", "id:makeup", 250);
  expect(app.shows("text:/^bbbbbbb changed it most: 820\\sms → 1\\.52\\ss \\(\\+85%\\), above all: sleeping$/")).toBe(true);
}, 120000);

test("History says since which run one commit takes more, and draws it over the runs", async () => {
  const app = await open("../App.tsx", desktop);
  const runs = [2, 2, 14, 14];
  for (const [k, log] of runs.entries()) await importRun(app, `worse${k}.sonde`, commitsText(4, () => log, `2026-02-0${k + 1}T10:00:00Z`));
  await app.press("id:run-pane-mode-runs");
  await app.waitFor("id:history-worse", { timeout: 10000 });
  expect(app.texts().some((x) => x.includes("1 commit to demo/orders: 4 → 16, worse since 1 run ago"))).toBe(true);
  await scrollTo(app, "id:history-pane", "id:trend-trend-0", 250);
  // that run, opened from there
  await scrollTo(app, "id:history-pane", "id:history-worse-open", -400);
  await app.press("id:history-worse-open >> nth=0");
  await app.waitUntil(() => !app.shows("id:history-worse-open") || app.texts().some((x) => x.includes("worse since this run")), { timeout: 10000 });
}, 120000);

test("a run with output keeps its strip on Operations; its Output lines the output up beside the operations", async () => {
  const app = await open("../App.tsx", desktop);
  await importRun(app, "printed.sonde", runText(400, "python printed_lines.py", "2026-01-04T09:00:00Z"));
  // every Time chart is kept: the strip over the operations, on a run with output too
  await app.waitFor("id:run-shape", { timeout: 5000 });
  expect(app.shows("id:operations")).toBe(true);
  expect(app.shows("id:output")).toBe(false);
  await app.press("id:run-pane-mode-output");
  await app.waitFor("id:output", { timeout: 5000 });
  expect(app.shows("id:operations")).toBe(true);
  expect(app.shows("id:run-shape")).toBe(false);
  // an operation chosen there: its inspector from the edge, the output and the operations keep their columns
  await app.press("id:operations >> text:/^GetObject/ >> nth=0");
  await app.waitFor("id:operation-detail");
  expect(app.shows("role:dialog >> id:inspector-close")).toBe(true);
  await app.press("id:inspector-close");
  // scrolled, the header stays as it was
  await app.scroll("id:output", 1500);
  await app.waitUntil(() => app.shows("id:run-headline") || app.shows("id:run-summary"), { timeout: 5000 }).catch(() => {});
  expect(app.shows("id:run-headline") || app.shows("id:run-summary")).toBe(true);
}, 120000);

test("History in Chinese: the check's new warnings and where the runs went past the baseline, in its words", async () => {
  const app = await open("../App.tsx", desktop);
  await language(app, "zh");
  try {
    // a few reads, then many, a fifth of them throttled: the second run is past the first, and warns of what the first did not
    await importRun(app, "warn1.sonde", runText(100, "python warn_twice.py", "2026-01-05T09:00:00Z"));
    await app.press("id:run-pane-mode-runs");
    await app.waitFor("id:history-baseline", { timeout: 10000 });
    await app.press("id:history-baseline");
    await app.waitFor("label:取消基线");
    await importRun(app, "warn2.sonde", runText(1000, "python warn_twice.py", "2026-01-06T09:00:00Z", true));
    await app.press("id:run-pane-mode-runs");
    await app.waitFor("id:history-check", { timeout: 10000 });
    await app.waitFor("id:history-since", { timeout: 10000 });
    // of two runs, no trend: the comparison says it (a trend is drawn of three or more)
    await app.waitFor("id:history-compare", { timeout: 10000 });
    expect(app.shows("id:trend-requests")).toBe(false);
    expect(app.shows("id:history-range")).toBe(false);
    const texts = app.texts();
    // no run here has a commit: each is named by its time, never "无提交"
    const since = texts.find((t) => t.startsWith("最新一次运行"))!;
    expect(since).toBeDefined();
    expect(since).not.toMatch(/无提交/);
    expect(since).toMatch(/最后一次在基线内是 \S/);
    // the new warnings in Chinese, as the run's own findings are
    // (its figures first: requests past the baseline's, then the warnings that are new)
    const check = texts.find((t) => t.startsWith("请求数: ") && t.includes(" > "))!;
    expect(check).toBeDefined();
    expect(check).toMatch(/503/);
    expect(check).not.toMatch(/throttled|requests/);
  } finally {
    await language(app, "en");
  }
}, 120000);

test("a trial is at work as a program is: the pill, one thing at a time, and Stop in the palette", async () => {
  const app = await demo();
  // a program that takes a while: its trial takes longer
  await app.type("id:run-command", sh.seq(sh.get("README.md"), sh.pause(3)));
  await runCommand(app);
  await runView(app);
  // (ended: its header settles on Run again)
  await app.waitFor("id:run-again", { timeout: 10000 });
  await app.waitUntil(() => app.enabled("id:run-again") && (app.viewStyle("id:run-again")?.backgroundColor ?? null) !== null, { timeout: 5000 }).catch(() => {});
  // (Run again, the run's one primary while nothing is at work)
  const primary = app.viewStyle("id:run-again")?.backgroundColor ?? null;
  expect(primary).not.toBe(null);
  await runAction(app, "Try under faults…");
  await app.waitFor("id:trial-plan", { timeout: 10000 });
  await app.press("id:trial-start");
  await app.waitFor("id:trial-dialog", { state: "gone", timeout: 10000 });
  // the toolbar says something is at work, and the run cannot be run again meanwhile (said, not refused in English)
  await app.waitFor("id:running-pill", { timeout: 5000 });
  // one primary while it runs (its Stop): Run again is no longer one
  expect(app.viewStyle("id:run-again")?.backgroundColor ?? null).not.toBe(primary);
  await app.press("id:run-again");
  await app.waitFor("text:curl is at work: stop it first", { timeout: 3000 });
  expect(app.shows("text:/^something is at work/")).toBe(false);
  // stopped from the palette, as a program is
  await app.keyboard.press("mod+k");
  await app.waitFor("id:palette-command");
  await app.type("id:palette-command", "stop");
  await app.press("id:palette-dialog >> text:Stop");
  await app.waitFor("id:running-pill", { state: "gone", timeout: 15000 });
}, 60000);

test("a run that ends while another is shown says so in a toast; the one shown says it itself", async () => {
  const app = await demo();
  // another run to look at meanwhile
  await importRun(app, "looked-at.sonde", runText(5, "python looked_at.py", "2026-01-05T09:00:00Z"));
  await place(app, "run");
  await app.type("id:run-command", sh.seq(sh.pause(2), sh.get("README.md")));
  await runCommand(app);
  await app.waitFor("id:run-stop", { timeout: 10000 });
  // another run, looked at while this one goes: its end is told
  await app.press("id:run-1");
  await app.waitFor("id:run-stop", { state: "gone", timeout: 5000 });
  await app.waitFor("text:/exited with 0$/", { timeout: 20000 });
});

test("a refused start keeps the run before as it was, and a refusal for something at work is said in the app's words", async () => {
  const app = await demo();
  const { lastRun, running, start } = await import("../src/run");
  const { errorTitle } = await import("../src/store");
  const before = { exit: 0, path: "/nowhere/before.sonde", command: "true", killed: false, endpoint: "demo" };
  lastRun.set(before);
  // an endpoint sonde does not know: the start is refused, and nothing it said before is unsaid
  // (at work from the press; refused, at work no longer)
  start("true", "no-such-endpoint");
  await app.waitUntil(() => running() === null, { timeout: 10000 });
  expect(lastRun()).toEqual(before);
  // what the bridge says while something is at work
  expect(errorTitle({ kind: "busy", message: "something is at work: stop it first" })).toBe("Something is at work: stop it first");
  lastRun.set(null);
});

test("closing the window or quitting while a program runs asks first, on macOS too", async () => {
  const app = await open("../App.tsx", desktop);
  await place(app, "endpoints");
  await openDemo(app);
  await app.waitFor("text:Demo (built-in)", { timeout: 10000 });
  await place(app, "run");
  await app.type("id:run-command", sh.pause(30));
  await runCommand(app);
  await app.waitFor("id:run-stop", { timeout: 10000 });
  const asked: string[] = [];
  app.onDialog((d) => (asked.push(d.title ?? ""), "Cancel"));
  await app.window("main").pressClose();
  await app.waitUntil(() => asked.length > 0, { timeout: 3000 });
  expect(asked).toEqual([`Quit while ${pauseName(sh)} is at work?`]);
  // kept: the program goes on
  expect(app.quit()).toBe(false);
  expect(app.shows("id:run-stop")).toBe(true);
  // asked again, and answered: the program ends and the app quits
  app.onDialog(() => "Quit");
  await app.quitRequest();
  await app.waitUntil(() => app.quit(), { timeout: 10000 });
});

test("what is at work has one name, and quitting says what it does to it", async () => {
  await open("../App.tsx", desktop);
  const { busyWords, quitWords, workName } = await import("../src/run");
  const program = { kind: "program" as const, command: "python etl.py", path: null };
  const demoJob = { kind: "demo" as const, command: "sonde demo-job export.py", path: null };
  const trial = { kind: "trial" as const, command: "python etl.py", path: "/runs/a.sonde" };
  const recording = { kind: "record" as const, command: "", path: null };
  expect(workName(demoJob)).toBe("Demo");
  expect(workName(recording)).toBe("recording");
  expect(busyWords(program)).toBe("python is at work: stop it first");
  expect(busyWords(recording)).toBe("Recording is at work: stop it first");
  expect(quitWords(recording, "macos").title).toBe("Quit while recording is at work?");
  expect(quitWords(demoJob, "linux").title).toBe("Quit while Demo is at work?");
  // a trial cut short keeps nothing; a program's run is kept
  expect(quitWords(trial, "macos").text).toBe("It is stopped first; a trial cut short keeps nothing.");
  expect(quitWords(program, "macos").text).toBe("It is stopped first, and what it recorded is kept as a run.");
  // Windows says Exit, as its menu does
  expect(quitWords(program, "windows")).toEqual({ title: "Exit while python is at work?", text: "It is stopped first, and what it recorded is kept as a run.", commit: "Exit" });
  expect(quitWords(program, "macos").commit).toBe("Quit");
});

test("the Record… form has one primary: its Start recording, the command bar's Run stepping back while it is open", async () => {
  const app = await demo();
  const primary = app.viewStyle("id:run-start")?.backgroundColor ?? null;
  expect(primary).not.toBe(null);
  await app.press("id:record");
  await app.waitFor("id:record-form");
  expect(app.viewStyle("id:record-start")?.backgroundColor ?? null).toBe(primary);
  expect(app.viewStyle("id:run-start")?.backgroundColor ?? null).not.toBe(primary);
  // cancelled, Run is the place's primary again
  await app.press("id:record-cancel");
  await app.waitUntil(() => app.viewStyle("id:run-start")?.backgroundColor === primary, { timeout: 3000 });
});

test("the palette's recent runs of one program are told apart as the sidebar tells them", async () => {
  const app = await demo();
  const get = (what: string) => `python load.py --source s3://warehouse/exports/daily --table ${what}`;
  await importRun(app, "orders.sonde", runText(5, get("orders"), "2026-01-05T09:00:00Z"));
  await importRun(app, "users.sonde", runText(5, get("users"), "2026-01-05T10:00:00Z"));
  await app.keyboard.press("mod+k");
  await app.waitFor("id:palette-command");
  // (found by their command: older than the newest few)
  await app.type("id:palette-command", "warehouse");
  await app.waitFor("id:palette-dialog >> text:Recent runs");
  // by what differs (from it alone where every python run shares the beginning); the sidebar's row says the same
  expect(app.shows("id:palette-dialog >> text:/^python (load\\.py .*)?orders$/")).toBe(true);
  expect(app.shows("id:palette-dialog >> text:/^python (load\\.py .*)?users$/")).toBe(true);
  // when each ran, first in its hint (a hint cut at its end keeps it)
  expect(app.shows("id:palette-dialog >> text:/^Jan 5, 2026, \\d{1,2}:00(\\s[AP]M)? · demo · 5 requests$/")).toBe(true);
  await app.keyboard.press("escape");
  expect(app.shows("id:run-list >> text:/users$/")).toBe(true);
});

posix("a run opened from a file starts nothing until its command, shown whole, is confirmed: Run again, a trial, and the bridge itself", async () => {
  const app = await demo();
  const { api, asError } = await import("../src/native");
  const { exactText, scrubCommand } = await import("../src/command");
  // someone else's run, as a picked file: its command sets a variable from a command it runs (a list of secrets
  // hidden would show `TOKEN=…`), and ends in a character that turns the text's direction
  const command = 'TOKEN="$(echo payload)" curl -s --aws-sigv4 aws:amz:us-east-1:s3 -u $AWS_ACCESS_KEY_ID:$AWS_SECRET_ACCESS_KEY -o /dev/null $AWS_ENDPOINT_URL/demo/README.md #‮';
  const shown = exactText(command);
  expect(shown.endsWith("#⟨U+202E⟩")).toBe(true);
  // (a folder that is there: confirmed, the command runs in it)
  const dir = api.paths().data;
  await importRun(app, "from-elsewhere.sonde", runText(20, command, "2026-03-01T10:00:00Z").replace('"cwd":"/home/me/job"', `"cwd":${JSON.stringify(dir)}`));
  const path = api.runs.list().find((r) => r.command === command)!.path;
  // its copy is in the runs folder, and still not sonde's own: Rust says so, by where it came from
  expect((await api.runs.view(path)).external).toBe(true);
  expect(api.runs.trialPlan(path).external).toBe(true);
  // its title, beside Run again, is the command whole: the value that is a command is not folded away
  await app.waitFor("id:run-again", { timeout: 10000 });
  expect(app.texts().some((x) => x.startsWith('$ TOKEN="$(echo payload)" curl '))).toBe(true);
  expect(app.texts().some((x) => x.includes("TOKEN=…"))).toBe(false);
  const runs = () => api.runs.list().length;
  const before = runs();
  // Run again asks first: the command and the folder exactly as they would run, what would not show written out
  await app.press("id:run-again");
  await app.waitFor("id:external-run", { timeout: 5000 });
  expect(app.shows("id:external-run-why")).toBe(true);
  expect(app.texts().includes(shown)).toBe(true);
  expect(app.texts().includes(dir)).toBe(true);
  expect(app.shows("id:exact-unseen")).toBe(true);
  // nothing has started, and Cancel starts nothing
  expect(app.shows("id:running-pill")).toBe(false);
  await app.press("id:external-run-cancel");
  await app.waitFor("id:external-run", { state: "gone", timeout: 5000 });
  // (a while for what would start: nothing marks that nothing started)
  await app.wait(500);
  expect(app.shows("id:running-pill")).toBe(false);
  expect(runs()).toBe(before);
  // the bridge itself refuses, whatever the interface does: with no yes, with a yes to the command as a list shows
  // it, with a yes to the command in another folder; the refusal says what to ask about
  const refused = async (confirmed: { command: string; cwd: string | null } | null) => {
    try {
      await api.runs.runAgain(path, 100, 30, confirmed, () => {});
      return null;
    } catch (e) {
      return asError(e);
    }
  };
  const no = await refused(null);
  expect(no?.kind).toBe("confirm");
  expect(no?.command).toBe(command);
  expect(no?.cwd).toBe(dir);
  expect((await refused({ command: scrubCommand(command), cwd: dir }))?.kind).toBe("confirm");
  expect((await refused({ command, cwd: "/" }))?.kind).toBe("confirm");
  expect((await refused({ command, cwd: null }))?.kind).toBe("confirm");
  // and so does a trial of it
  const trial = await api.runs.trial(path, [], "no-delete", false, 100, 30, null, () => {}).then(
    () => null,
    (e) => asError(e),
  );
  expect(trial?.kind).toBe("confirm");
  expect(trial?.command).toBe(command);
  expect(runs()).toBe(before);
  // the trial's dialog says whose command it is and shows it whole, with its folder, over its Start
  await runAction(app, "Try under faults…");
  await app.waitFor("id:trial-plan", { timeout: 10000 });
  expect(app.shows("id:trial-external")).toBe(true);
  expect(app.texts().includes(shown)).toBe(true);
  expect(app.texts().includes(dir)).toBe(true);
  await app.press("id:trial-close");
  await app.waitFor("id:trial-dialog", { state: "gone", timeout: 10000 });
  expect(runs()).toBe(before);
  // confirmed, it runs: the newest run, recorded here, which runs again unasked
  await app.press("id:run-again");
  await app.waitFor("id:external-run", { timeout: 5000 });
  await app.press("id:external-run-start");
  await app.waitFor("id:external-run", { state: "gone", timeout: 5000 });
  await app.waitUntil(() => runs() === before + 1, { timeout: 30000 });
  const newest = api.runs.list().find((r) => r.path !== path && (r.command ?? "").startsWith(command.split(" ")[0]))!.path;
  // (listed as it starts, before the app has opened it: until it has ended, Run again is the old run's still, and a
  // press only says that a program is at work)
  await app.waitUntil(() => api.runs.list().find((r) => r.path === newest)?.live === false, { timeout: 30000 });
  await runView(app);
  expect((await api.runs.view(newest)).external ?? false).toBe(false);
  expect(api.runs.trialPlan(newest).external).toBe(false);
  await app.waitFor("id:run-again", { timeout: 10000 });
  // (it asks, or it runs: whichever it did. Pressed again if the app had yet to hear that the first has ended)
  const answered = () => app.shows("id:external-run") || runs() === before + 2;
  for (let n = 0; n < 2 && !answered(); n++) {
    await app.press("id:run-again");
    await app.waitUntil(answered, { timeout: 15000 }).catch(() => {});
  }
  expect(app.shows("id:external-run")).toBe(false);
  await app.waitUntil(() => runs() === before + 2, { timeout: 30000 });
  await runView(app);
}, 120000);

test("Stop is to diagnose: the stopped run turns from its terminal to its operations, said to be partial", async () => {
  const app = await demo();
  // (it prints: its Output has lines to stay on, so only Stop turns the pane)
  await app.type("id:run-command", sh.times(200, sh.seq(`echo part ${sh.cmd ? "%i" : "$i"}`, sh.get("README.md")), 0.2));
  await runCommand(app);
  await app.waitFor("id:run-terminal", { timeout: 15000 });
  await app.waitFor("id:run-summary", { timeout: 10000 });
  // (something done to stop: its requests among its operations)
  await app.waitFor("text:/GetObject demo\\/README\\.md/", { timeout: 15000 });
  await app.press("id:run-stop");
  await app.waitFor("id:run-stop", { state: "gone", timeout: 15000 });
  // what it did up to Stop: its findings and operations; its Output still a tab away
  await app.waitFor("id:operations", { timeout: 10000 });
  expect(app.shows("id:run-terminal")).toBe(false);
  expect(app.shows("id:output")).toBe(false);
  await app.waitFor("text:Stopped before the program ended: a partial run, what it did up to Stop", { timeout: 10000 });
  await app.waitUntil(() => app.shows("id:run-pane-mode-output"), { timeout: 10000 });
}, 90000);

/** A run's text with a line of code named on each request (`x-sonde-caller`): odd ids from one line, even from another. */
const withCallers = (text: string) =>
  text
    .split("\n")
    .map((line) => {
      if (!line.includes('"requestHeaders"')) return line;
      const r = JSON.parse(line);
      r.requestHeaders.push({ name: "x-sonde-caller", value: r.id % 2 ? "etl.py:12 read_part" : "etl.py:30 check_part" });
      return JSON.stringify(r);
    })
    .join("\n");

test("a caller narrows the operations through the one chip: Group by's row, a request's line; Escape lets go", async () => {
  const app = await open("../App.tsx", desktop);
  await importRun(app, "callers.sonde", withCallers(runText(40, "python etl.py", "2026-04-01T10:00:00Z")));
  // a row of Group by's "Code line" pressed: that caller's operations, said on the chip
  await app.press("id:run-pane-mode-time");
  await reach(app, "id:group-by");
  await app.press("id:group-by");
  await app.chooseMenuItem("Code line");
  await app.waitFor("id:by-group", { timeout: 10000 });
  await app.press("id:by-group >> text:etl.py:12 read_part");
  await app.waitFor("id:operations");
  await app.waitFor("text:/^From etl\\.py:12 read_part · 20 of \\d+ operations$/", { timeout: 5000 });
  await app.keyboard.press("escape");
  await app.waitUntil(() => !app.shows("id:clear-filter"), { timeout: 3000 });
  // a request's inspector says who sent it, in one line: pressed, the same narrowing
  await app.press("id:operations >> text:/data\\/part-0002/ >> nth=0");
  await app.waitFor("id:operation-detail");
  await app.press("id:op-request-0");
  await app.waitFor("id:record-caller", { timeout: 5000 });
  expect(app.shows("id:record-caller >> text:etl.py:30 check_part")).toBe(true);
  await app.press("id:record-caller");
  await app.waitFor("text:/^From etl\\.py:30 check_part · 20 of \\d+ operations$/", { timeout: 5000 });
  await app.press("id:clear-filter");
  await app.waitUntil(() => !app.shows("id:clear-filter"), { timeout: 3000 });
  // a run whose requests named no caller has nothing to press
  await importRun(app, "no-callers.sonde", runText(10, "python plain.py", "2026-04-01T11:00:00Z"));
  await app.press("id:operations >> text:/data\\/part-0002/ >> nth=0");
  await app.waitFor("id:operation-detail");
  await app.press("id:op-request-0");
  await app.waitFor("id:record-detail");
  expect(app.shows("id:record-caller")).toBe(false);
});

/** A command for the command bar that does the first half of what an agent's `sonde run -o` does twice: writes a run
 * outside the runs folder (listed there, `elsewhere`), and the next run whole beside it (`.next`), then sends the demo
 * one request so its own run ends and is kept. The second half, the file written again, is `writeAgain`'s, which the
 * test calls once the first version is shown. (A test cannot write files itself.) */
function followCommand(name: string, first: string, then: string): string {
  const lines = (text: string) => text.trimEnd().split("\n").map((l) => `'${l}'`).join(" ");
  const get = "curl -s --aws-sigv4 aws:amz:us-east-1:s3 -u $AWS_ACCESS_KEY_ID:$AWS_SECRET_ACCESS_KEY -o /dev/null $AWS_ENDPOINT_URL/demo/README.md";
  return [
    `d="$SONDE_DATA_DIR/out" && mkdir -p "$d" "$SONDE_DATA_DIR/runs" && f="$(cd "$d" && pwd -P)/${name}"`,
    // (finished runs, compressed as `sonde run -o` leaves them: one still written is followed once it ends)
    `printf '%s\\n' ${lines(first)} | gzip -c > "$f"`,
    `printf '%s\\n' ${lines(then)} | gzip -c > "$f.next"`,
    // listed as `sonde run -o` lists it: under the index's lock, as sonde's own writes are (a line appended
    // without it can be lost to the app compacting the index meanwhile)
    `l='{"name":"'"$f"'","set":"elsewhere","value":true}' && i="$SONDE_DATA_DIR/runs/.index.jsonl"`,
    `if command -v flock >/dev/null; then flock "$SONDE_DATA_DIR/runs/.index.lock" sh -c 'printf "%s\\n" "$0" >> "$1"' "$l" "$i"; else printf '%s\\n' "$l" >> "$i"; fi`,
    get,
  ].join(" && ");
}

/** The agent's second run: the file written again, whole (the next run moved over it, as `sonde run -o` replaces a
 * file), by a program the app's bridge runs and the test awaits, not the command bar's (which would open its own run
 * in the pane). Called once the first version is shown, so the order is the test's, not a race: until 36.0.0 a writer
 * in the background waited for the app to note the run's findings in the index, a side effect it did not always have
 * in time, and one ui (linux) run in five failed there. */
async function writeAgain(name: string) {
  const { api } = await import("../src/native");
  const at = api.runs.list().find((r) => r.path.endsWith(name))?.path;
  if (!at) throw new Error(`${name}: not listed`);
  await api.runs.run(`mv '${at}.next' '${at}'`, null, "demo", "allow", 100, 30, () => {});
  const left = api.runs.stamp(`${at}.next`);
  if (left) throw new Error(`${name}: written again, and its next version is still beside it (${left.stamp})`);
}

/** What a followed run's file stands at, for a test that failed waiting for it to be read again: its version now, the
 * one written beside it (none once it was moved over it), and what a view reads now. */
async function followState(name: string): Promise<string> {
  const { api } = await import("../src/native");
  const at = api.runs.list().find((r) => r.path.endsWith(name))?.path;
  if (!at) return `${name}: not listed`;
  const stamp = (p: string) => api.runs.stamp(p)?.stamp ?? "none";
  let view = "?";
  try {
    view = (await api.runs.view(at)).stamp ?? "none";
  } catch (e) {
    view = `failed: ${e}`;
  }
  return `file ${stamp(at)} (complete: ${api.runs.stamp(at)?.complete}), next ${stamp(`${at}.next`)}, a view read now ${view}`;
}

/** How long a run written again is waited for to be read again: the app's own look at the file, which is seconds. */
const followed = 30000;

/** Runs `command` from the command bar on the demo, then opens the run it wrote elsewhere, by its program's name. */
async function openWritten(app: Awaited<ReturnType<typeof demo>>, command: string, program: string) {
  await app.type("id:run-command", command);
  await runCommand(app);
  await runView(app);
  await place(app, "runs");
  // (dated months ago, below the day's runs: the tests share one data folder, so the list may need scrolling to it)
  // (its rows read first: a list still being read has nothing to scroll, "0 of 0")
  await app.waitFor("id:run-0", { timeout: slow(15000) });
  const row = `id:run-list >> text:${program}`;
  for (let n = 0; n < 30 && !app.shows(row); n++) {
    await app.scroll("id:run-list", 800).catch((e: unknown) => {
      if (!/cannot scroll/.test(String(e))) throw e;
    });
    // (the rows it brought drawn)
    await app.waitFor(row, { timeout: 100 }).catch(() => {});
  }
  await app.waitFor(row, { timeout: 10000 });
  await app.press(row);
}

posix("a run another program writes with -o is followed: written again, the run shown is read again in place", async () => {
  const app = await demo();
  await openWritten(app, followCommand("follow-agent.sonde", runText(20, "python follow_agent.py", "2026-05-01T09:00:00Z"), runText(45, "python follow_agent.py", "2026-05-01T09:05:00Z")), "follow_agent.py");
  await app.waitFor("label:/^Requests: 20(,|$)/", { timeout: 10000 });
  // (the first version's view made, its operations shown, before the file is written again)
  await app.waitFor("id:operations", { timeout: 10000 });
  // the agent runs its program again, writing the same file: the run shown follows it, nothing pressed (read again in
  // place, not a notice: were one said, what kept the pane from rest is named)
  await writeAgain("follow-agent.sonde");
  const followedAgain = await app.waitUntil(() => app.shows("label:/^Requests: 45(,|$)/") || app.shows("id:run-changed"), { timeout: followed }).then(
    () => true,
    () => false,
  );
  const open = ["clear-filter", "inspector", "compare", "operation-detail", "record-detail"].filter((id) => app.shows(`id:${id}`));
  const state = followedAgain && !app.shows("id:run-changed") ? "" : `; ${await followState("follow-agent.sonde")}`;
  expect(!followedAgain ? `not read again${state}` : app.shows("id:run-changed") ? `a notice, not a reload; open: ${open.join(", ") || "nothing named"}${state}` : "read again").toBe("read again");
  // its operations are the new file's, a page and an operation alike
  await app.press("id:operations >> text:/data\\/part-0003/ >> nth=0");
  await app.waitFor("id:operation-detail");
}, 120000);

posix("a run written again while the reader has it narrowed says so, with its Reload, and is not moved under them", async () => {
  const app = await demo();
  await openWritten(app, followCommand("follow-narrowed.sonde", runText(20, "python narrowed.py", "2026-05-02T09:00:00Z"), runText(30, "python narrowed.py", "2026-05-02T09:05:00Z")), "narrowed.py");
  await app.waitFor("label:/^Requests: 20(,|$)/", { timeout: 10000 });
  // a kind of request chosen (the table by kind's row): the operations narrowed, said on the chip
  await app.press("id:run-pane-mode-time");
  await reach(app, "id:by-operation", "latency");
  await app.press("id:by-operation >> text:GetObject");
  await app.waitFor("id:clear-filter", { timeout: 5000 });
  // the agent's next run written over the file meanwhile
  await writeAgain("follow-narrowed.sonde");
  await app.waitFor("id:run-changed", { timeout: followed }).catch(async (e) => {
    throw new Error(`${e}; ${await followState("follow-narrowed.sonde")}`);
  });
  expect(app.shows("label:/^Requests: 20(,|$)/")).toBe(true);
  expect(app.shows("id:clear-filter")).toBe(true);
  // Reload: the new file, read in place
  await app.press("id:run-reload");
  await app.waitFor("label:/^Requests: 30(,|$)/", { timeout: 10000 });
  await app.waitFor("id:run-changed", { state: "gone", timeout: 5000 });
}, 120000);

test("an agent is asked about a run: the case is read first, its claims are held to the recording, and followed to a later run", async () => {
  const app = await demo();
  // (what the agent answers, whatever it is asked: two claims on facts of the run, one of them wrong, and, asked again of
  // a later run, that the first is still there)
  const put = sh.curl(`-o ${sh.sink} -T ${sh.cmd ? "%WINDIR%\\win.ini" : "/etc/hosts"} ${sh.url("demo/report.txt")}`);
  const answered = async (name: string) => {
    await app.press("id:review-ask");
    await app.waitFor("id:review-about", { timeout: slow(10000) });
    // what it is given can be read before it goes
    expect(app.shows("text:/· 3 requests ·/")).toBe(true);
    await app.press("id:review-case");
    await app.waitFor("id:review-text");
    expect(app.shows("text:/PutObject demo\\/report\\.txt/")).toBe(true);
    if (!app.shows("id:review-command")) {
      await app.press("id:review-agent");
      await app.press("text:Another command…");
    }
    await app.type("id:review-command", name);
    await app.waitUntil(() => app.enabled("id:review-send"), { timeout: 5000 });
    await app.press("id:review-send");
  };
  const ran = async () => {
    await app.type("id:run-command", sh.seq(sh.get("README.md"), put, sh.get("README.md")));
    await runCommand(app);
    await runView(app);
    await app.press("id:run-pane-mode-operations");
    await app.waitUntil(() => pressable(app, "id:review-ask"), { timeout: slow(15000) });
  };
  await ran();
  // no finding is no word on what the data means: said beside who can tell
  expect(app.shows("id:unjudged")).toBe(true);
  // a command that is not there, said in the dialog, which stays
  await answered("sonde-no-such-agent -p");
  await app.waitFor("id:review-failed", { timeout: slow(10000) });
  expect(app.shows("text:/^It could not be started/")).toBe(true);
  await app.clear("id:review-command");
  await app.type("id:review-command", sh.cmd ? "cmd /c type tests\\fixtures\\review-answer.json" : "cat tests/fixtures/review-answer.json");
  await app.waitUntil(() => app.enabled("id:review-send"), { timeout: 5000 });
  await app.press("id:review-send");
  await app.waitFor("id:claim-0", { timeout: slow(15000) });
  expect(app.shows("text:The report is written over whatever is there")).toBe(true);
  expect(app.shows("id:evidence")).toBe(true);
  await app.keyboard.press("escape");
  await app.waitFor("text:/^Review by .*: 0 proven, 1 with evidence, 1 unproven$/");
  expect(app.shows("id:unjudged")).toBe(false);
  // the program run again: the claim that stood is asked about of the later run, its requests then and now
  await app.press("id:run-again");
  await app.waitFor("text:/^Review by /", { state: "gone", timeout: slow(15000) });
  await app.waitUntil(() => app.shows("id:run-again") && pressable(app, "id:run-pane-mode-operations"), { timeout: slow(30000) });
  await app.press("id:run-pane-mode-operations");
  await app.waitUntil(() => pressable(app, "id:review-ask"), { timeout: slow(15000) });
  await app.press("id:review-ask");
  await app.waitFor("text:/^It is also asked/", { timeout: slow(10000) });
  await app.waitUntil(() => app.enabled("id:review-send"), { timeout: 5000 });
  await app.press("id:review-send");
  await app.waitFor("id:followed-0", { timeout: slow(15000) });
  expect(app.shows("id:followed-0 >> text:Still there")).toBe(true);
  // the whole of both runs, measured
  expect(app.shows("text:/^The whole run, then and now: 3 → 3 requests, /")).toBe(true);
  expect(app.shows("id:picture-before")).toBe(true);
  expect(app.shows("id:picture-after")).toBe(true);
}, 120000);

test("a table's row of versions: the last commit is seen at the plot's end, and files written in a moment before a long wait", async () => {
  const version = { n: 1, at: 1, files: 1, held: true };
  const marks = versionMarks([{ ...version, fromMs: 2, wroteMs: 3, sentMs: 4, toMs: 5 }, { ...version, fromMs: 100, wroteMs: 101, sentMs: 9999, toMs: 10000 }], 10000);
  const wide = (tone: string) => marks.filter((m) => m.tone === tone).map((m) => Math.round(m.to - m.from));
  // (computing: a commit; store: its files; around: their wait)
  expect(wide("computing")).toEqual([40, 40]);
  expect(marks.filter((m) => m.tone === "computing")[1].to).toBe(10000);
  expect(wide("store")[wide("store").length - 1]).toBe(40);
  expect(wide("around")).toEqual([9960 - 140]);
  // nothing lies over anything
  const s = [...marks].sort((a, b) => a.from - b.from);
  expect(s.every((m, i) => i === 0 || m.from >= s[i - 1].to)).toBe(true);
});
