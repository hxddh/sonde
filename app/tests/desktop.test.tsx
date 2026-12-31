// The desktop form, headless (`platform: "macos"`, a window-sized viewport).

import { expect, test } from "nsh/test";
import { openDemo, openExample, desktop, live, goneOrBusy, place, open, slow } from "./helpers";
import type { Signals } from "../src/types";
import { materialOf } from "../src/ui/material";
// the commands program.rs's scrub_command is held to, as the app shows them
import scrubCorpus from "../../tests/scrub-corpus.json";
import enWords from "../locales/en.json";
import zhWords from "../locales/zh.json";

test("a first launch welcomes; its demo runs, opens on its diagnosis's fix in the inspector, and the fix applied says what it saved", async () => {
  const app = await open("../App.tsx", live);
  expect(app.shows("id:welcome")).toBe(true);
  // (on Windows the real cursor moves on a focus change and can cancel a simulated press: pressed again only while
  // the welcome is still there and its button is not at work)
  // (Welcome gone, or its demo button gone or at work: goneOrBusy never throws for a view that unmounts between looks)
  const took = () => !app.shows("id:welcome") || goneOrBusy(app, "id:welcome-demo");
  for (let n = 0; n < 4 && !took(); n++) {
    await app.press("id:welcome-demo");
    await app.waitUntil(took, { timeout: 4000 }).catch(() => {});
  }
  // its run opens as it starts, at work as any program is (no empty command bar while it plays)
  // (the job, under a second on a fast machine, may have ended before its pill is looked for: its run open is the same)
  // (a first launch on a cold macOS or Windows runner starts the demo's store and its job slower: slow())
  await app.waitUntil(() => app.shows("id:running-pill") || app.shows("id:run-pane"), { timeout: slow(10000) });
  await app.waitFor("id:run-pane", { timeout: slow(10000) });
  expect(app.shows("id:run-command")).toBe(false);
  // one press: the job ran, and its run is open on its first diagnosis — in the inspector, the line that sent it and
  // the fix for the program's own SDK alone (no SDK to choose: one fix shown), Apply the screen's one primary
  await app.waitFor("id:screen-runs", { timeout: 20000 });
  await app.waitFor("id:inspector >> id:fix", { timeout: 20000 });
  await app.waitFor("id:fix-callers >> text:/^export\\.py:\\d+ read_reports/");
  expect(app.shows("id:fix-code")).toBe(true);
  expect(app.shows("id:finding-advice")).toBe(false);
  expect(app.shows("id:clear-filter")).toBe(true);
  // the run's headline, said whole, says where its time went
  // (its figures kept with their units: "350 ms" never parted at a line's end)
  // (or, where the program's own span was not measured, the time from its first request to its last)
  expect(app.shows("label:/(Time|First request to last) [\\d.]+\\u00a0m?s: your program's own /")).toBe(true);
  // the fix applied and the job run again: the finding fixed, its requests saved beside the time attributed to them
  // (or the time measured, or within the runs' noise)
  await app.press("id:finding-apply");
  // gone elsewhere while it plays: its end does not pull the user back. (A step waits up to 2 s for an app that draws
  // all the time, as one at work does, since Native Shell 0.9: the job, under a second, may have ended within the
  // press, and its end is then not elsewhere: run.test.tsx's "a run that ends while another is shown" holds the same
  // with a program that runs longer)
  const playing = app.shows("id:running-pill");
  await app.press("id:nav-store");
  await app.waitFor("id:screen-runs", { state: "gone" });
  await app.waitFor("id:running-pill", { state: "gone", timeout: 30000 });
  // (its end told, elsewhere, by its toast: what would pull the user back has been)
  if (playing) await app.waitFor("text:/^Demo exited with /", { timeout: 15000 });
  expect(app.shows("id:screen-runs")).toBe(false);
  await app.press("id:nav-runs");
  // (in the headline: short, and whole where the pointer rests)
  await app.waitFor("text:/^since before: 1 fixed · /", { timeout: 20000 });
  expect(app.shows("label:/^Since the run before: fixed: .* — (.* attributed\\)|.* less|.* more|within noise)/")).toBe(true);
  // the sidebar's row says it too, in place of its time
  expect(app.shows("id:run-0 >> id:run-note")).toBe(true);
  // (no finding left: its operations all shown, none narrowed away, no fix in an inspector)
  expect(app.shows("text:Nothing here yet")).toBe(false);
  expect(app.shows("id:fix")).toBe(false);
  expect(app.shows("id:sidebar")).toBe(true);
  await app.press("id:toggle-sidebar");
  expect(app.shows("id:sidebar")).toBe(false);
  await app.press("id:toggle-sidebar");
  expect(app.shows("id:sidebar")).toBe(true);
});

test("the demo opens from the palette, its one door after the welcome", async () => {
  const app = await open("../App.tsx", desktop);
  await place(app, "endpoints");
  await openDemo(app);
  await app.waitFor("text:Demo (built-in)", { timeout: 10000 });
  // tested from its ⋯: its result under it, and a dot for how it went
  await app.press("id:endpoint-more-demo");
  await app.chooseMenuItem("Test connection");
  await app.waitFor("id:test-result", { timeout: 10000 });
  expect(app.texts().some((t) => t.startsWith("Reachable in"))).toBe(true);
  expect(app.shows("id:endpoint-demo >> label:/^Reachable in/")).toBe(true);
  // no button of its own for it
  expect(app.shows("id:test-demo")).toBe(false);
  // with an endpoint, Runs opens on its command bar
  await place(app, "run");
  await app.waitFor("id:run-new");
});

test("the toolbar's endpoint opens with a press anywhere on it, chooses, and manages", async () => {
  const app = await open("../App.tsx", desktop);
  // (the demo chosen by the first test)
  await app.waitFor("id:endpoint-picker >> text:Demo (built-in)", { timeout: 10000 });
  // a press on its name, not only its chevron, opens the list
  await app.press("id:endpoint-picker >> text:Demo (built-in)");
  await app.waitFor("id:manage-endpoints");
  await app.press("id:manage-endpoints");
  await app.waitFor("id:screen-settings-area", { timeout: 10000 });
});

test("Store: browse the demo bucket and show object details", async () => {
  const app = await open("../App.tsx", desktop);
  await place(app, "endpoints");
  await openDemo(app);
  await place(app, "browse");
  await app.waitFor("id:bucket-demo", { timeout: 10000 });
  await app.press("id:bucket-demo");
  await app.waitFor("id:screen-browse");
  await app.waitFor("text:README.md", { timeout: 10000 });
  // (a press as the bucket's listing settles may be undone by it: pressed again until its detail shows)
  for (let n = 0; n < 4 && !app.shows("id:object-detail"); n++) {
    await app.press("text:README.md");
    await app.waitFor("id:object-detail", { timeout: 2000 }).catch(() => {});
  }
  await app.waitFor("id:object-detail");
  await app.waitFor("text:Single-part upload (MD5 of the body)", { timeout: 10000 });
  // the response headers: the one section that opens
  expect(app.shows("text:x-amz-request-id")).toBe(false);
  await app.press("text:Response headers");
  await app.waitFor("text:x-amz-request-id");
});

test("a column the window had no room for comes back at the width it was dragged to", async () => {
  const app = await open("../App.tsx", desktop);
  await place(app, "endpoints");
  await openDemo(app);
  await place(app, "browse");
  await app.waitFor("id:bucket-demo", { timeout: 10000 });
  await app.press("id:bucket-demo");
  await app.waitFor("text:README.md", { timeout: 10000 });
  // a column's width: from the edge of the one before it to its own
  const wide = () => app.layout("id:resize:parts")!.x - app.layout("id:resize:class")!.x;
  await app.waitUntil(() => app.shows("id:resize:parts"));
  const was = wide();
  // (narrower: a wider one would reach past the table's edge, out of sight)
  await app.drag("id:resize:parts", { x: -20, y: 0 });
  await app.waitUntil(() => wide() <= was - 15);
  const dragged = wide();
  // narrow: the last-ranked columns go, whole
  await app.setViewport(560, 600);
  await app.waitUntil(() => !app.shows("id:resize:parts"));
  // wide again: back, as the user left it, not at its own width
  await app.setViewport(desktop.width, desktop.height);
  await app.waitUntil(() => app.shows("id:resize:parts"));
  await app.wait(200);
  expect(wide()).toBe(dragged);
});

test("the menus are the command surface: every shortcut the palette shows is a menu item with that shortcut, the place's commands in its menu", async () => {
  const { appMenus, CLOSE, FIND, placeMenu } = await import("../src/ui/shell");
  const { actions } = await import("../src/ui/palette");
  const { shownCommands } = await import("../src/store");
  type Item = { label?: string; shortcut?: string; disabled?: boolean; submenu?: Item[]; type?: string; role?: string };
  const flat = (items: Item[]): Item[] => items.flatMap((i) => [i, ...(i.submenu ? flat(i.submenu) : [])]);
  // what a place offers on screen (a run's commands, Browse's ⌘F filter), as offerCommands puts it in the palette
  let ran = "";
  shownCommands.set([
    {
      group: () => "This run",
      list: () => [
        { id: "a", label: "Try under faults…", icon: "flask-conical", shortcut: "mod+shift+t", run: () => (ran = "a") },
        { id: "b", label: "Share as a web page", icon: "share-2", separated: true, run: () => (ran = "b") },
        { id: "c", label: "Filter", icon: "search", shortcut: "mod+f", run: () => (ran = "c") },
      ],
    },
  ]);
  const items = flat(appMenus(() => {}) as Item[]);
  const keyed = actions([]).filter((a) => a.shortcut);
  expect(keyed.length).toBeGreaterThan(4);
  for (const a of keyed) expect({ shortcut: a.shortcut, inMenu: items.some((i) => i.shortcut === a.shortcut) }).toEqual({ shortcut: a.shortcut, inMenu: true });
  // the place's commands, in its menu by their words (a separator before the one that asks for it); its ⌘F is Find's
  const place = placeMenu().submenu as Item[];
  expect(place.map((i) => i.label ?? i.type)).toEqual(["Try under faults…", "separator", "Share as a web page"]);
  const find = items.find((i) => i.shortcut === FIND)!;
  expect(find.label).toBe("Find…");
  (find as unknown as { onSelect: () => void }).onSelect();
  expect(ran).toBe("c");
  // Close Window (⌘W / Ctrl+W) and Help (the documentation, an issue) on every platform
  expect(items.find((i) => i.shortcut === CLOSE)?.label).toBe("Close Window");
  expect(items.some((i) => i.label === "Help" && i.submenu?.some((x) => x.label === "sonde Documentation"))).toBe(true);
  shownCommands.set([]);
  // nothing on screen: the place's menu stays, its one item saying why it is empty
  expect((placeMenu().submenu as Item[]).map((i) => i.disabled)).toEqual([true]);
  // and Find has nothing to find (no run open): off, not a third way to the palette; File has no Search (39.0: the
  // toolbar's field and ⌘K are its ways)
  const none = flat(appMenus(() => {}) as Item[]);
  expect(none.find((i) => i.shortcut === FIND)?.disabled).toBe(true);
  expect(none.some((i) => i.shortcut === "mod+k" || i.label === "Search")).toBe(false);
});

test("39: a run whose every request failed is headed by why, as the CLI says it, not by what limits it", async () => {
  const { failedSaid, verdictOf } = await import("../src/ui/runview");
  // (41.0: Rust says it, `limit.kind` `failed` with why; the app no longer picks it out of the phrases)
  const limit = (phrases: { key: string; args?: Record<string, string> }[], why?: string) => ({ kind: why ? "failed" : "program", why, share: 0.98, ms: 66, wallMs: 67, parts: {}, basis: "derived", text: "", phrases }) as never;
  const view = (l: unknown) => ({ limit: l, summary: { requests: 2, errors: 2, misses: 0, seconds: 0.067, programMs: 67 }, time: null, profile: { meanInFlight: 0.02 } }) as never;
  const program = { key: "limit.program", args: { pct: "98", time: "66 ms" } };
  // the store never reached
  expect(verdictOf(view(limit([{ key: "unreachable", args: { url: "http://127.0.0.1:9/", why: "connection refused" } }], "unreachable")))).toBe("sonde could not reach http://127.0.0.1:9/: connection refused");
  // the keys sonde signed with refused
  expect(verdictOf(view(limit([{ key: "limit.keysRefused", args: { code: "InvalidAccessKeyId", endpoint: "badkey" } }], "keysRefused")))).toMatch(/^Every request failed \(InvalidAccessKeyId\): the store refused the keys sonde signed with for badkey/);
  // sonde's own refusal, with its reason
  expect(failedSaid({ limit: limit([{ key: "limit.refused", args: { why: "it is not signed" } }], "refused") })).toBe("Every request failed: sonde refused it: it is not signed");
  // every request failed with no code to name
  expect(verdictOf(view(limit([{ key: "limit.allFailed.none" }], "allFailed")))).toBe("Every request failed");
  // a request that went through: what limits it, as before; its phrases are not read for a failure
  expect(verdictOf(view(limit([program])))).toMatch(/^Limited by your program's own work/);
  expect(failedSaid({ limit: limit([program, { key: "limit.allFailed", args: { code: "x" } }]) })).toBe(null);
  // failed time that limits a run some of whose requests went through: what limits it, not why all failed
  expect(failedSaid({ limit: { ...(limit([program]) as object), kind: "failed" } as never })).toBe(null);
});

test("41: a run whose every request failed is not compared with the run before, and its head says so", async () => {
  const { sinceShort, sinceSaid } = await import("../src/ui/runview");
  const s = { program: "python etl.py", findings: [], allFailed: true } as never;
  expect(sinceShort(s)).toBe("not compared: every request failed");
  expect(sinceSaid(s)).toMatch(/^Not compared with the run before: every request failed/);
  // a first run: nothing said
  expect(sinceShort({ program: "python etl.py", findings: [] } as never)).toBe(null);
});

test("39: the last lines a program printed, its terminal's escapes left out", async () => {
  const { lastLines } = await import("../src/screens/Run");
  expect(lastLines("starting\r\n\u001b[31moops\u001b[0m\r\n\u001b]0;title\u0007\r\n")).toBe("starting\noops");
  expect(lastLines(Array.from({ length: 30 }, (_, i) => `line ${i}`).join("\n"), 3)).toBe("line 27\nline 28\nline 29");
});

test("⌘W closes the window with the keyboard (Settings), and a run's commands are the palette's", async () => {
  const app = await open("../App.tsx", desktop);
  await app.keyboard.press("mod+,");
  await app.waitFor("id:screen-settings-area");
  await app.keyboard.press("mod+w");
  await app.waitFor("id:screen-settings-area", { state: "gone" });
  // a run's commands, besides its ⋯: in the palette under the run (and so in its menu), Show in Finder among them
  await openExample(app);
  await app.waitFor("id:run-pane", { timeout: 10000 });
  await app.keyboard.press("mod+k");
  await app.type("id:palette-command", "finder");
  await app.waitFor("id:palette-dialog >> text:Show in Finder");
  await app.keyboard.press("escape");
  // a column of figures ends its title where its figures end: no room kept after it for the sort mark
  for (const key of ["duration"]) {
    const cell = app.layout(`id:operations >> id:title-${key}`)!;
    const title = app.layout(`id:operations >> id:title-text-${key}`)!;
    expect(Math.abs(cell.x + cell.width - (title.x + title.width))).toBeLessThanOrEqual(1);
  }
});

test("a new run is found three ways: ⌘N, File › New run, and the sidebar's Runs pressed in Runs; it says Runs once", async () => {
  const { appMenus } = await import("../src/ui/shell");
  const file = appMenus(() => {})[0].submenu;
  expect(file.some((i) => "label" in i && i.label === "New run" && i.shortcut === "mod+n")).toBe(true);
  const app = await open("../App.tsx", desktop);
  await openExample(app);
  await app.waitFor("id:run-pane", { timeout: 10000 });
  // the place's name is its row: no heading of its list, no + beside it, no search field (⌘K finds a run)
  expect(app.shows("id:new-run")).toBe(false);
  expect(app.shows("id:run-search")).toBe(false);
  expect(app.shows("text:Search runs")).toBe(false);
  await app.keyboard.press("mod+n");
  await app.waitFor("id:run-command");
  expect(app.shows("id:run-pane")).toBe(false);
  // (from another place too)
  await app.press("id:run-0");
  await app.waitFor("id:run-pane");
  await app.press("id:nav-store");
  await app.waitUntil(() => !app.shows("id:run-pane"), { timeout: 2000 });
  await app.keyboard.press("mod+n");
  await app.waitFor("id:run-command");
  await app.press("id:run-0");
  await app.waitFor("id:run-pane");
  await app.press("id:nav-runs");
  await app.waitFor("id:run-command");
});

test("the palette goes anywhere, ⌘K opens and closes it, and it opens again on an empty field", async () => {
  const app = await open("../App.tsx", desktop);
  await app.press("id:palette");
  await app.waitFor("id:palette-command");
  await app.type("id:palette-command", "uploads");
  await app.press("text:Buckets › Incomplete uploads");
  await app.waitFor("id:screen-multipart");
  expect(app.shows("id:palette-command")).toBe(false);
  // ⌘K is the menu's: it opens the palette, and closes it
  await app.keyboard.press("mod+k");
  await app.waitFor("id:palette-command");
  await app.type("id:palette-command", "zzzz");
  await app.waitFor("id:palette-dialog >> text:Recent runs", { state: "gone" });
  await app.keyboard.press("mod+k");
  await app.waitFor("id:palette-command", { state: "gone" });
  // what was typed went with it
  await app.keyboard.press("mod+k");
  await app.waitFor("id:palette-dialog >> text:Recent runs");
  // one door each: the demo is an endpoint (no "Start the demo" of its own), a place's tab is its row
  expect(app.shows("id:palette-dialog >> text:Start the demo")).toBe(false);
  await app.keyboard.press("escape");
  await app.waitFor("id:palette-command", { state: "gone" });
});

test("Check for updates in the palette opens Settings on the tab that has it", async () => {
  const app = await open("../App.tsx", desktop);
  await place(app, "endpoints");
  await app.waitFor("id:screen-settings-area");
  expect(app.shows("id:updates")).toBe(false);
  await app.press("id:palette");
  await app.waitFor("id:palette-command");
  await app.type("id:palette-command", "updates");
  await app.press("id:palette-dialog >> text:Check for updates");
  await app.waitFor("id:updates", { timeout: 5000 });
});

for (const os of ["macos", "windows", "linux"] as const)
  test(`Settings' pages on ${os}: a bar along the top on a Mac, a list down the left on Windows and Linux`, async () => {
    const app = await open("../App.tsx", { ...desktop, platform: os });
    await place(app, "endpoints");
    await app.waitFor("id:add-endpoint");
    const tabs = app.layout("id:settings-tabs")!;
    if (os === "macos") expect(tabs.width).toBeGreaterThan(tabs.height);
    else {
      expect(tabs.height).toBeGreaterThan(tabs.width);
      // the page beside the list, not under it
      expect(app.layout("id:add-endpoint")!.x).toBeGreaterThan(tabs.x + tabs.width);
      // a tab list to a screen reader, as the Mac's bar is: the page shown its selected tab
      expect(app.accessibility("id:settings-tabs")?.role).toBe("tablist");
      expect(app.accessibility("id:tab-endpoints")?.role).toBe("tab");
      expect(app.accessibility("id:tab-endpoints")?.selected).toBe(true);
    }
    await app.press("id:tab-settings");
    await app.waitFor("id:updates");
  });

test("updates: asking is the user's move; a development run is up to date", async () => {
  const app = await open("../App.tsx", desktop);
  await place(app, "settings");
  await app.waitFor("id:updates");
  // what runs: the app's own name and version (nsh.json's, read with appInfo), and that this is no release
  await app.waitFor("text:/^sonde \\d+\\.\\d+\\.\\d+ \\(development run\\) · Native Shell /");
  await app.press("id:updates-check");
  await app.waitFor("text:sonde is up to date.", { timeout: 5000 });
});

test("updates: a shell-only update is no new sonde; a recording or a job puts installing on quit first", async () => {
  const { foundWords, installFirst } = await import("../src/ui/updates");
  expect(foundWords({ version: "25.1.0" })).toBe("sonde 25.1.0 is out.");
  // checkForUpdate's `shell`: this sonde is already that version, only the app around it is behind
  expect(foundWords({ version: "25.1.0", shell: true })).not.toMatch(/25\.1\.0/);
  expect(foundWords({ version: "25.1.0", shell: true })).toBe("An update to the app around sonde is out: sonde itself is up to date.");
  expect(installFirst(true)).toBe("quit");
  expect(installFirst(false)).toBe("restart");
});

test("a run file opens from Runs: a picked .sonde, and a refusal for anything else", async () => {
  const app = await open("../App.tsx", desktop);
  await app.press("id:nav-runs");
  const encode = (s: string) => new TextEncoder().encode(s);
  app.onPick((p) => (p.filters[0]?.extensions.includes("sonde") ? [{ name: "elsewhere.sonde", data: encode(RUN) }] : null));
  await app.keyboard.press("mod+o");
  await app.waitFor("id:run-pane", { timeout: 10000 });
  // the run is read off the interface's thread: its header comes when the reading ends
  await app.waitFor("text:$ python gen_delta.py s3://lake/delta", { timeout: 10000 });
  app.onPick(() => [{ name: "notes.sonde", data: encode("hello") }]);
  // (⌘O its one key: no button in the sidebar's head for it)
  expect(app.shows("id:open-file")).toBe(false);
  await app.keyboard.press("mod+o");
  await app.waitFor("text:/notes.sonde: not a sonde run/", { timeout: 5000 });
});

const RUN = "{\"format\":\"sonde-run\",\"version\":2,\"created\":\"2026-11-07T01:09:10.816413840Z\",\"endpoint\":\"rustfs\",\"url\":\"http://127.0.0.1:9100/\",\"region\":\"us-east-1\",\"command\":\"python gen_delta.py s3://lake/delta\"}\n{\"id\":1,\"time\":\"2026-11-07T01:09:10.924307634Z\",\"endpoint\":\"adhoc\",\"kind\":\"GetObject\",\"method\":\"GET\",\"url\":\"http://127.0.0.1:9100/lake/delta/_delta_log/_last_checkpoint\",\"bucket\":\"lake\",\"key\":\"delta/_delta_log/_last_checkpoint\",\"query\":[],\"status\":404,\"latencyMs\":2.124287,\"retries\":0,\"requestId\":\"2fc6cbee-0ce0-4d54-8f25-cdcda4d2df69\",\"hostId\":null,\"requestHeaders\":[{\"name\":\"host\",\"value\":\"127.0.0.1:42459\"},{\"name\":\"x-amz-date\",\"value\":\"20261107T010910Z\"},{\"name\":\"x-amz-content-sha256\",\"value\":\"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\"},{\"name\":\"authorization\",\"value\":\"AWS4-HMAC-SHA256 Credential=\u00abredacted\u00bb/20261107/us-east-1/s3/aws4_request, SignedHeaders=host;x-amz-content-sha256;x-amz-date, Signature=\u00abredacted\u00bb\"},{\"name\":\"accept\",\"value\":\"*/*\"},{\"name\":\"user-agent\",\"value\":\"object_store/0.13.2\"}],\"responseHeaders\":[{\"name\":\"content-type\",\"value\":\"application/xml\"},{\"name\":\"x-request-id\",\"value\":\"2fc6cbee-0ce0-4d54-8f25-cdcda4d2df69\"},{\"name\":\"x-amz-request-id\",\"value\":\"2fc6cbee-0ce0-4d54-8f25-cdcda4d2df69\"},{\"name\":\"content-length\",\"value\":\"127\"},{\"name\":\"date\",\"value\":\"Sat, 07 Nov 2026 01:09:10 GMT\"}],\"requestBytes\":0,\"responseBytes\":127,\"errorBody\":\"<?xml version=\\\"1.0\\\" encoding=\\\"UTF-8\\\"?><Error><Code>NoSuchKey</Code><Message>The specified key does not exist.</Message></Error>\",\"transportError\":null,\"region\":\"us-east-1\",\"job\":null}\n";

test("a second launch hands over its files: relative ones from where it was started, links and options left out", async () => {
  const { launchFiles } = await import("../src/store");
  // (its sonde:// links reach the app through UrlScheme, as every link does)
  expect(launchFiles(["--verbose", "run.sonde", "/tmp/b.sonde", "sonde://run/x.sonde"], "/home/me/etl")).toEqual(["/home/me/etl/run.sonde", "/tmp/b.sonde"]);
  expect(launchFiles(["run.sonde", "D:\\logs\\b.sonde"], "C:\\Users\\me\\")).toEqual(["C:\\Users\\me\\run.sonde", "D:\\logs\\b.sonde"]);
  expect(launchFiles(["file:///home/me/a%20b.sonde"], "/")).toEqual(["/home/me/a b.sonde"]);
  expect(launchFiles([], "/home/me")).toEqual([]);
  // a second launch says its file twice (its arguments, the file the system opened it with): handed over once
  const { once } = await import("../src/store");
  expect(once(["/tmp/a.sonde", "/tmp/a.sonde", "/tmp/b.sonde"], 1000)).toEqual(["/tmp/a.sonde", "/tmp/b.sonde"]);
  expect(once(["/tmp/a.sonde", "/tmp/c.sonde"], 1500)).toEqual(["/tmp/c.sonde"]);
  // later, the same file is opened again as asked
  expect(once(["/tmp/a.sonde"], 4000)).toEqual(["/tmp/a.sonde"]);
});

test("a dropped file's URL becomes its path on every platform", async () => {
  const { pathOf } = await import("../src/store");
  expect(pathOf("file:///home/me/a%20b.sonde")).toBe("/home/me/a b.sonde");
  expect(pathOf("file://localhost/home/me/x.sonde")).toBe("/home/me/x.sonde");
  expect(pathOf("file:///C:/Users/me/x.sonde")).toBe("C:/Users/me/x.sonde");
  expect(pathOf("file://C:/Users/me/x.sonde")).toBe("C:/Users/me/x.sonde");
  expect(pathOf("file://server/share/x.sonde")).toBe("\\\\server\\share\\x.sonde");
  expect(pathOf("file:///tmp/100%.sonde")).toBe("/tmp/100%.sonde");
  expect(pathOf("file:///tmp/a%20b%.sonde")).toBe("/tmp/a b%.sonde");
});

test("a command keeps its secrets out and its Windows paths whole; sonde's own runs read as its words", async () => {
  // (the bridge: Rust's scrub, the one there is)
  await import("../src/native");
  const { commandLine, programOf, ranCommand, scrubCommand } = await import("../src/ui/runview");
  // every command of the corpus program.rs is held to (tests/scrub-corpus.json), shown as the app shows it: its `out`,
  // or (`app`) with a line break or a tab written out
  for (const c of scrubCorpus.cases as { in: string; out?: string; app?: string; rust?: string }[]) {
    expect({ in: c.in, out: scrubCommand(c.in) }).toEqual({ in: c.in, out: c.out ?? c.app });
  }
  expect(scrubCorpus.cases.length).toBeGreaterThan(50);
  // quotes in quotes thousands deep are read no deeper than a few: no stack exhausted
  expect(scrubCommand(`'"'`.repeat(10000)).length).toBe(30000);
  expect(programOf("C:\\Python\\python.exe C:\\work\\etl.py")).not.toBeNull();
  expect(scrubCommand("C:\\Python\\python.exe C:\\work\\etl.py")).toBe("C:\\Python\\python.exe C:\\work\\etl.py");
  expect(ranCommand("python x.py")).toBe(true);
  expect(ranCommand("logs of s3://demo/logs/")).toBe(false);
  expect(ranCommand("replay of a.sonde")).toBe(false);
  expect(ranCommand("imported from CloudTrail")).toBe(false);
  expect(ranCommand("  ")).toBe(false);
  expect(commandLine("logs of s3://demo/logs/")).toBe("logs of s3://demo/logs/");
  expect(commandLine("python x.py")).toBe("$ python x.py");
  // the demo's job is the Demo, wherever a program's name would be
  expect(programOf("sonde demo-job export.py")).toBe("Demo");
});

test("a command is never shown with what it runs hidden: a value made by a command stays, and what would not show is written out", async () => {
  const { commandLine, exactText, scrubCommand } = await import("../src/command");
  // (a secret's value hidden, a value the shell runs a command to make kept whole as the command: tests/scrub-corpus.json)
  // what is about to run is shown exactly: nothing hidden, and every character that would not show as itself (a
  // line break, a terminal escape, one that turns the text's direction, one of no width, a space that is no space,
  // half a pair) as its code point
  expect(exactText("AWS_SECRET_ACCESS_KEY=abc python x.py")).toBe("AWS_SECRET_ACCESS_KEY=abc python x.py");
  expect(exactText("a\nb\tc\x1b[2Kd‮e​f g\r")).toBe("a⟨U+000A⟩b⟨U+0009⟩c⟨U+001B⟩[2Kd⟨U+202E⟩e⟨U+200B⟩f⟨U+00A0⟩g⟨U+000D⟩");
  expect(exactText("数据 naïve 🙂 \ud83d x")).toBe("数据 naïve 🙂 ⟨U+D83D⟩ x");
  expect(exactText("\u{e0041}")).toBe("⟨U+E0041⟩");
  // and so is a list's line: a second command on a line of its own does not read as output under the first
  expect(scrubCommand("python a.py\nrm -rf ~")).toBe("python a.py⟨U+000A⟩rm -rf ~");
  expect(commandLine("python a.py ‮yp.b nohtyp")).toBe("$ python a.py ⟨U+202E⟩yp.b nohtyp");
});

test("since the run before, the findings each state counts read as words", async () => {
  const { findingsSaid } = await import("../src/ui/fixloop");
  const f = (state: "fixed" | "less" | "more" | "new", identity: string) => ({ identity, state, level: "warn" as const, text: `finding ${identity}`, phrases: [], predicted: {} as never });
  expect(findingsSaid([f("less", "a")])).toBe("1 finding smaller");
  expect(findingsSaid([f("more", "a"), f("more", "b")])).toBe("2 findings larger");
  expect(findingsSaid([f("fixed", "a"), f("fixed", "b"), f("new", "c"), f("new", "d")])).toBe("2 fixed · 2 new");
  // the one fixed is named by its words
  expect(findingsSaid([f("fixed", "a"), f("less", "b")])).toBe("fixed: finding a · 1 finding smaller");
});

test("a month of a program reads as money, not per 1,000 runs", async () => {
  const { money } = await import("../src/format");
  const { cost } = await import("../src/ui/plots");
  expect(money(0.004, "USD")).toBe("0.0040 USD");
  expect(cost(0.004, "USD")).not.toBe("<0.01 USD");
});

test("money under a millionth is written out, never in exponent form (2.6e-7 USD)", async () => {
  const { money, costParts, costColumn } = await import("../src/format");
  // a tiny prefix's month: two significant figures, however many zeros before them
  expect(money(2.6e-7, "USD")).toBe("0.00000026 USD");
  expect(money(0.0099, "USD")).toBe("0.0099 USD");
  expect(money(0.42, "USD")).toBe("0.42 USD");
  // a run's few requests, per 1,000 runs, and a column of them
  expect(costParts(2.6e-10, "USD").figure).toBe("0.00000026");
  expect(costColumn([2.6e-10, 0.0004], "USD").figures).toEqual(["0.00000026", "0.40"]);
  expect(costColumn([2.6e-7, 2], "USD").figures).toEqual(["0.00000026", "2.00"]);
  for (const s of [money(1e-12, "USD"), costParts(1e-15, "USD").figure, ...costColumn([1e-15, 0.001], "USD").figures]) expect(s).not.toMatch(/e/);
});

test("every count in the app's words is grouped (1,500 requests); ids, exit codes and versions are not", async () => {
  const { language, t } = await import("../src/i18n");
  const { say } = await import("../src/phrases");
  expect(t("runs.requestsN", { n: 1500 })).toBe("1,500 requests");
  expect(t("run.bandRequests", { n: 87139 })).toBe("87,139 requests");
  expect(t("runs.requestsN", { n: 999 })).toBe("999 requests");
  // a figure written by the caller stays as written
  expect(t("runs.requestsN", { n: "1,500" })).toBe("1,500 requests");
  // what is no count: a chain's number, a program's exit, a version
  expect(t("chains.row", { i: 1234, n: 1500 })).toBe("Chain 1234 · 1,500 requests");
  expect(t("run.exitNote", { code: 3221 })).toBe("The program exited with 3221");
  expect(t("updates.found", { version: "2026" })).toBe("sonde 2026 is out.");
  // Rust's phrases as before
  expect(say([{ key: "obs.hot", args: { n: "87139" } }], "x")).not.toMatch(/87139/);
  // and in Chinese
  language.set("zh");
  try {
    expect(t("runs.requestsN", { n: 1500 })).toBe("1,500 个请求");
  } finally {
    language.set("auto");
  }
});

test("why requests had no answer is said in the reader's language where sonde names the reason; any other as it came", async () => {
  const { language } = await import("../src/i18n");
  const { transportSaid } = await import("../src/signals");
  const { say } = await import("../src/phrases");
  const s = { errors: { transportCauses: [{ cause: "operation timed out", n: 3 }, { cause: "connection refused", n: 2 }, { cause: "no answer", n: 1 }, { cause: "a reason of its own", n: 1 }] } } as never;
  const unreachable = [{ key: "unreachable", args: { url: "http://h", why: "connection reset by peer" } }];
  expect(transportSaid(s)).toBe("operation timed out: 3 · connection refused: 2 · no answer: 1 · a reason of its own: 1");
  language.set("zh");
  try {
    expect(transportSaid(s)).toBe("超时：3 · 连接被拒绝：2 · 无应答：1 · a reason of its own：1");
    expect(say(unreachable, "x")).toContain("连接被重置");
  } finally {
    language.set("auto");
  }
});

test("an import's callers: as many as the profile kept, \"12+\" only when it kept the busiest of more", async () => {
  const { fromWhom } = await import("../src/ui/runview");
  const callers = (k: number) => Array.from({ length: k }, (_, i) => ({ place: `arn:aws:iam::1:user/u${i}`, requests: 1, waitedMs: 0, errors: 0, cost: 0 }));
  const view = (k: number, callersCut?: boolean) => ({ header: { endpoint: "demo", url: "", region: "", created: "", command: "imported from CloudTrail" }, sdk: null, profile: { callers: callers(k), callersCut } }) as never;
  expect(fromWhom(view(12))).toBe("from 12 callers");
  expect(fromWhom(view(12, false))).toBe("from 12 callers");
  expect(fromWhom(view(12, true))).toBe("from 12+ callers");
  expect(fromWhom(view(3))).toBe("from 3 callers");
});

test("a lane's cell shows the worst of the requests it holds, and says how many", async () => {
  const { laneCells } = await import("../src/ui/plots");
  // 96 slices of 10 ms: three short requests share the first cell of lane 0, the failure not the last of them
  const samples = [
    { tMs: 0, ms: 5, lane: 0, status: 200 },
    { tMs: 6, ms: 2, lane: 0, status: 500 },
    { tMs: 8, ms: 1, lane: 0, status: 200 },
    { tMs: 0, ms: 25, lane: 1, status: 404 },
  ];
  const cells = laneCells(samples, [0, 960], 96, 24);
  // one cell per slice and lane, in order of lane then slice
  expect(cells.length).toBe(4);
  expect(cells[0].lane).toBe(0);
  expect(cells[0].bin).toBe(0);
  expect(cells[0].n).toBe(3);
  // the failure wins, and is the request the cell stands for
  expect(cells[0].tone).toBe("fail");
  expect(cells[0].sample).toBe(1);
  // a long request is a run of cells, one request each
  expect(cells[3].lane).toBe(1);
  expect(cells[3].bin).toBe(2);
  expect(cells[3].n).toBe(1);
  expect(cells[3].tone).toBe("miss");
  // the same input gives the same cells: nothing is left to the order of drawing
  expect(JSON.stringify(laneCells(samples, [0, 960], 96, 24))).toBe(JSON.stringify(cells));
});

test("prefixes are named by what tells them apart: the shared start once, the end kept", async () => {
  const { prefixNames, tail } = await import("../src/ui/plots");
  // cut at the start, on a folder's edge: the end is what differs
  expect(tail("slate/db/compactions/", 18)).toBe("…/db/compactions/");
  expect(tail("slate/db/compacted/", 18)).toBe("…/db/compacted/");
  expect(tail("short/", 18)).toBe("short/");
  // what all share is said once; one that stands for the folders under it is marked
  const table = [
    { prefix: "lake/warehouse/db/events/data/dt=2026-11-01/" },
    { prefix: "lake/warehouse/db/events/data/", folders: 24 },
    { prefix: "lake/warehouse/db/events/metadata/" },
    { prefix: "other" },
  ];
  const n = prefixNames(table, 20);
  expect(n.common).toBe("lake/warehouse/db/events/");
  expect(n.name("lake/warehouse/db/events/data/dt=2026-11-01/")).toBe("data/dt=2026-11-01/");
  expect(n.name("lake/warehouse/db/events/data/")).toBe("data/…");
  expect(n.name("lake/warehouse/db/events/metadata/")).toBe("metadata/");
  // a prefix that is the others' parent keeps a name of its own
  const nested = prefixNames([{ prefix: "b/a/" }, { prefix: "b/a/x/" }], 20);
  expect(nested.name("b/a/")).toBe("a/");
  expect(nested.name("b/a/x/")).toBe("a/x/");
  // two never get one name
  const twins = prefixNames([{ prefix: "aaaaaaaaaaaaaaaaaaaaaaaa/same-ending/" }, { prefix: "bbbbbbbbbbbbbbbbbbbbbbbb/same-ending/" }], 16);
  expect(twins.name("aaaaaaaaaaaaaaaaaaaaaaaa/same-ending/")).not.toBe(twins.name("bbbbbbbbbbbbbbbbbbbbbbbb/same-ending/"));
});

test("a trial reads as figures (the faults and retries, the wait, the load), and what went wrong is said once, by its reasons", async () => {
  const { trialText, trialReasons } = await import("../src/ui/history");
  const base = { scenario: "slowdown", about: "", exit: 0, cleanExit: 0, attempts: 2, jitter: false, requests: 96, cleanRequests: 64, leftUploads: 0, wroteTwice: 0, droppedReads: 0, droppedWrites: 0 };
  expect(trialText({ ...base, standing: "survived", faults: 35, retried: 35, backoffMs: [101, 103, 105] })).toBe(nb("35 faults, all retried · after 101 ms to 105 ms, in step · 1.5× the requests"));
  expect(trialText({ ...base, standing: "broke", faults: 2, retried: 0, droppedWrites: 2, exit: 1, requests: 64 })).toBe("2 faults, 0 retried");
  // why: its finding's phrases in the reader's language (two make one sentence); none, nothing is said
  const why = { ...base, standing: "broke" as const, faults: 2, retried: 0, droppedWrites: 2 };
  expect(trialReasons(why)).toEqual([]);
  const said = [[{ key: "trial.why.writes", args: { n: "2", s: "s", it: "them", was: "were" } }, { key: "trial.why.exit0" }], []];
  expect(trialReasons({ ...why, finding: { why: said } })).toEqual(["gave up on 2 failed writes, and the program exited 0"]);
  const text = [trialText(why), ...trialReasons({ ...why, finding: { why: said } })].join(" · ");
  expect(text.match(/gave up on/g)?.length).toBe(1);
  // too few waits to tell jitter from step: neither is said
  const { jitter: _, ...unsaid } = base;
  expect(trialText({ ...unsaid, standing: "survived", faults: 2, retried: 2, backoffMs: [100, 150, 200], requests: 64 })).toBe(nb("2 faults, all retried · after 100 ms to 200 ms"));
  // faults no retry was owed for, writes the store made unheard, requests held back and what that did to the run's time
  expect(trialText({ ...unsaid, standing: "degraded", faults: 3, retried: 1, notRetryable: 2, lostWrites: 1, delayed: 40, wallMs: 4200, cleanWallMs: 900, requests: 64 })).toBe(
    nb("3 faults, 1 retried · 2 no retry was owed for · 40 requests held back · took 4.20 s (clean run: 900 ms)"),
  );
  // the SDK's retry mode, and retries sent sooner than the store's x-amz-retry-after asked
  expect(trialText({ ...unsaid, standing: "survived", faults: 2, retried: 2, retryMode: "standard", retryAfterMs: 500, retryAfterEarly: 1, requests: 64 })).toBe(
    nb("2 faults, all retried · standard retry mode · 1 sent again sooner than the 500 ms the store asked for"),
  );
});

test("a trial is followed scenario by scenario: waiting, running, done with its standing", async () => {
  const { trialSteps, foldTrial, trialDone, scenarioLabel } = await import("../src/trials");
  let steps = trialSteps([{ name: "slowdown", about: "503 SlowDown" }, { name: "lost-answer", about: "" }]);
  expect(steps.map((s) => s.state)).toEqual(["waiting", "waiting"]);
  steps = foldTrial(steps, { scenario: "slowdown", state: "running" });
  // the program's output and its recording change nothing in the list
  steps = foldTrial(steps, { data: "hello\n", scenario: "slowdown" });
  expect(steps.map((s) => s.state)).toEqual(["running", "waiting"]);
  const trial = { scenario: "slowdown", about: "", standing: "broke", exit: 1, cleanExit: 0, faults: 1, retried: 0, droppedReads: 0, droppedWrites: 1, attempts: 1, requests: 2, cleanRequests: 2, leftUploads: 0, wroteTwice: 0 } as import("../src/types").Trial;
  steps = foldTrial(steps, { scenario: "slowdown", state: "done", trial });
  // a late "running" does not take a verdict back; a scenario not chosen is left out
  steps = foldTrial(steps, { scenario: "slowdown", state: "running" });
  steps = foldTrial(steps, { scenario: "error", state: "running" });
  expect(steps.map((s) => s.state)).toEqual(["done", "waiting"]);
  expect(steps[0].trial?.standing).toBe("broke");
  expect(steps.length).toBe(2);
  expect(trialDone(steps)).toBe(1);
  // a project's own scenario keeps its name
  expect(scenarioLabel("lost-answer")).toBe("A write's answer is lost");
  expect(scenarioLabel("my-own")).toBe("my-own");
});

test("prefixes with a doubled or a leading slash keep their own names", async () => {
  const { prefixNames } = await import("../src/ui/plots");
  // what they share is cut off as written: an empty segment shifts nothing
  const doubled = prefixNames([{ prefix: "a//b/x/" }, { prefix: "a//b/y/" }], 20);
  expect(doubled.common).toBe("a//b/");
  expect(doubled.name("a//b/x/")).toBe("x/");
  expect(doubled.name("a//b/y/")).toBe("y/");
  const leading = prefixNames([{ prefix: "/a/b/" }, { prefix: "/a/c/" }], 20);
  expect(leading.common).toBe("/a/");
  expect(leading.name("/a/b/")).toBe("b/");
  expect(leading.name("/a/c/")).toBe("c/");
  // slashes alone are nothing shared
  expect(prefixNames([{ prefix: "/a/" }, { prefix: "/b/" }], 20).common).toBe("");
  // the rest of them is said in words, never as the raw "other"
  expect(leading.name("other")).toBe("Other prefixes");
});

test("every chart over one stretch of time names the same round moments", async () => {
  const { timeTicks, runSpan } = await import("../src/ui/plots");
  // 1, 2 or 5 of a power of ten apart, three or four of them
  expect(timeTicks([0, 467])).toEqual([0, 200, 400]);
  expect(timeTicks([0, 600])).toEqual([0, 200, 400, 600]);
  expect(timeTicks([0, 60000])).toEqual([0, 20000, 40000, 60000]);
  // a zoomed stretch: round moments of the run, not offsets of the stretch
  expect(timeTicks([230, 460])).toEqual([300, 400]);
  expect(timeTicks([5, 5])).toEqual([5]);
  // slices and wall time give one span: a chart of slices and a chart of moments agree
  expect(runSpan({ startMs: 0, binMs: 7.8, wallMs: 467 }, 60)).toEqual([0, 468]);
  expect(runSpan({ startMs: 0, binMs: 10, wallMs: 467 }, 40)).toEqual([0, 467]);
  // a stretch's own profile: on the run's axis, from where it starts
  expect(runSpan({ startMs: 1000, binMs: 10, wallMs: 467 }, 40)).toEqual([1000, 1467]);
});

test("a kind's latency over time weighs exactly the slowest 400 as themselves, whatever ties the spread has", async () => {
  const { kindRates } = await import("../src/ui/plots/answers");
  // 100,000 requests, half 1 ms and half 100 ms: kept, the slowest 400 (100 ms) and 3,600 spread evenly (half of each)
  const samples = [
    ...Array.from({ length: 400 }, (_, i) => ({ tMs: i % 2 ? 11 : 1, ms: 100, group: 0 })),
    ...Array.from({ length: 3600 }, (_, i) => ({ tMs: i % 4 < 2 ? 1 : 11, ms: i % 2 ? 100 : 1, group: 0 })),
  ];
  const p = { samples, startMs: 0, binMs: 10, rate: [{ ok: 50000, miss: 0, client: 0, server: 0 }, { ok: 50000, miss: 0, client: 0, server: 0 }], groups: [{ kind: "GetObject", missed: false }] } as never;
  const rows = kindRates(p)[0].rows;
  expect(rows.map((r) => r.p95)).toEqual([100, 100]);
  expect(rows.reduce((n, r) => n + r.n, 0)).toBe(100000);
});

test("the Time pane says one median: the run's own, of every request, in each sentence", async () => {
  const { latencySaid, heatLatencySaid } = await import("../src/ui/plots/answers");
  // two slices: [10, 10, 90] ms (median 10) and [20, 80, 80] ms (median 80); of all six, the median is 20 ms
  const slice = (tMs: number, p50Ms: number) => ({ tMs, ok: 3, miss: 0, client: 0, server: 0, p50Ms, p95Ms: 90, p99Ms: 90, throttled: 0 });
  const p = { startMs: 0, binMs: 10, rate: [slice(0, 10), slice(10, 80)], p50Ms: 20, p99Ms: 90, latencyHeat: [], samples: [] } as never;
  const said = latencySaid(p);
  expect(said).toMatch(/^Median 20\W*ms;/);
  expect(heatLatencySaid(p)).toMatch(/^Median 20\W*ms,/);
});

test("Chinese says a trial one way (试验, never 试运行, a dry run) and the clean run one way (正常运行)", () => {
  const zh = zhWords as Record<string, string>;
  const en = enWords as Record<string, string>;
  for (const [k, v] of Object.entries(zh)) {
    if (k !== "confirm.dryRun") expect({ k, dryRun: v.includes("试运行") }).toEqual({ k, dryRun: false });
    expect({ k, clean: v.includes("干净运行") }).toEqual({ k, clean: false });
    if (/\btrials?\b/i.test(en[k] ?? "") && /试/.test(v)) expect({ k, trial: v.includes("试验") }).toEqual({ k, trial: true });
  }
});

test("a scale of sizes is ticked at powers of 1024, or of 32 where it is narrow", async () => {
  const { sizeTicks } = await import("../src/ui/plots");
  const said = (d: [number, number]) => sizeTicks(d).map((v) => Math.round(10 ** v));
  expect(said([0, 7])).toEqual([1, 1024, 1024 ** 2]);
  expect(said([3.2, 6.5])).toEqual([32 * 1024, 1024 ** 2]);
});

test("a table that narrows drops its columns by rank, whole, and clips none", async () => {
  const { operationColumns, OP_NAME } = await import("../src/ui/runview");
  const all = { format: true, bar: true, notes: true };
  const sized = { bar: 150, notes: 320 };
  // not measured yet, and wide: every column, in rank order
  expect(operationColumns(0, all, sized).shown).toEqual(["status", "title", "duration", "requests", "time", "bar", "format", "notes"]);
  expect(operationColumns(1400, all, sized).shown).toEqual(["status", "title", "duration", "requests", "time", "bar", "format", "notes"]);
  // narrower: the notes go first, then the format, the bar, the time, the requests
  expect(operationColumns(900, all, sized).shown).toEqual(["status", "title", "duration", "requests", "time", "bar", "format"]);
  expect(operationColumns(700, all, sized).shown).toEqual(["status", "title", "duration", "requests", "time"]);
  expect(operationColumns(480, all, sized).shown).toEqual(["status", "title", "duration", "requests"]);
  // the outcome, the operation and how long it took always show
  expect(operationColumns(300, all, sized).shown).toEqual(["status", "title", "duration"]);
  // whatever shows, the operation keeps its room and the columns add up to the table: none is clipped
  for (const w of [460, 520, 640, 780, 900, 1100, 1400]) {
    const l = operationColumns(w, all, sized);
    const used = l.shown.filter((c) => c !== "title").reduce((n, c) => n + l.widths[c], 0);
    expect(l.title >= OP_NAME).toBe(true);
    expect(used + l.title + 2 <= w).toBe(true);
  }
  // a column that is not wanted is not a reason to drop the ones after it
  expect(operationColumns(1400, { format: false, bar: true, notes: true }, sized).shown).toEqual(["status", "title", "duration", "requests", "time", "bar", "notes"]);
});

test("tiles go in rows of equal count: four are two and two, never three and one; too narrow for two, a line each", async () => {
  const { tilesPerRow } = await import("../src/ui/kit");
  expect(tilesPerRow(700, 4, 144)).toBe(4);
  // room for three: two and two
  expect(tilesPerRow(500, 4, 144)).toBe(2);
  expect(tilesPerRow(320, 4, 144)).toBe(2);
  // no room for two as they read: a line each, so no label and no figure is cut
  expect(tilesPerRow(200, 4, 144)).toBe(1);
  expect(tilesPerRow(300, 4, 144)).toBe(2);
  expect(tilesPerRow(200, 1, 144)).toBe(1);
  // five: abreast; from 560 never one per row, the rows as even as they go; narrower, a line each
  expect(tilesPerRow(700, 5, 128)).toBe(5);
  expect(tilesPerRow(560, 5, 128)).toBe(3);
  expect(tilesPerRow(400, 5, 128)).toBe(1);
  // six: three and three, or two by three
  expect(tilesPerRow(500, 6, 144)).toBe(3);
  expect(tilesPerRow(320, 6, 144)).toBe(2);
  // not measured yet: all abreast
  expect(tilesPerRow(0, 4, 144)).toBe(4);
});

test("runs of one command are told apart by the argument that differs", async () => {
  const { tellApart } = await import("../src/ui/runview");
  const long = "-s --aws-sigv4 aws:amz:us-east-1:s3 -o /dev/null http://127.0.0.1:9000/demo/";
  // from what differs, at the edge of its part of the path: a column that cuts at its end cuts what they share
  expect(tellApart([`${long}README.md`, `${long}missing.txt`])).toEqual(["README.md", "missing.txt"]);
  // the same to the letter, or different from the start: left whole
  expect(tellApart(["load.py", "load.py"])).toEqual(["load.py", "load.py"]);
  expect(tellApart(["a.py --x", "b.py --y"])).toEqual(["a.py --x", "b.py --y"]);
});

test("the sidebar says a run's seconds only where the same command started twice in one minute", async () => {
  const { toldApart } = await import("../src/ui/runlist");
  const run = (path: string, created: string, args = "export.py") => ({ path, created, name: "python", args });
  // the same command an hour apart, and on another day: their minutes tell them apart
  const apart = toldApart([run("a", "2026-11-07T09:12:05Z"), run("b", "2026-11-07T10:12:05Z"), run("c", "2026-11-06T09:12:05Z")]);
  expect([...apart.values()].some((x) => x.twin)).toBe(false);
  // twice in one minute: those two say their seconds; another command in that minute does not
  const twice = toldApart([run("a", "2026-11-07T09:12:05Z"), run("b", "2026-11-07T09:12:48Z"), run("c", "2026-11-07T09:12:30Z", "load.py")]);
  expect(twice.get("a")?.twin).toBe(true);
  expect(twice.get("b")?.twin).toBe(true);
  expect(twice.get("c")?.twin).toBe(false);
});

test("a run's row says what changed since its program's run before, in a few words; with nothing, its time", async () => {
  const { changeNote } = await import("../src/ui/runlist");
  // its findings fewer or more (where both are known), then its requests
  expect(changeNote({ requests: 10, findings: 1 }, { requests: 20, findings: 2 })).toBe("fixed 1 · −10 req");
  expect(changeNote({ requests: 1200, findings: 2 }, { requests: 100, findings: 1 })).toBe("new 1 · +1,100 req");
  // a run not read yet: its requests alone; the same: nothing (its time is said); no run before: nothing
  expect(changeNote({ requests: 12 }, { requests: 10, findings: 1 })).toBe("+2 req");
  expect(changeNote({ requests: 10, findings: 0 }, { requests: 10, findings: 0 })).toBe("");
  expect(changeNote({ requests: 10 }, undefined)).toBe("");
});

test("a live table follows its end until the reader goes up, and again once they are back", async () => {
  const { followsEnd } = await import("../src/ui/runview");
  // the first rows arrive: it opens at its end
  expect(followsEnd(12, 0, 0)).toBe(true);
  // at the end (its view ended at the 12th row), more arrive: it goes on
  expect(followsEnd(40, 12, 12)).toBe(true);
  // the reader went up (the view ends at row 9 of 40): left there
  expect(followsEnd(55, 40, 9)).toBe(false);
  // back at the end: it follows again
  expect(followsEnd(70, 55, 55)).toBe(true);
  // nothing new: nothing to do
  expect(followsEnd(70, 70, 70)).toBe(false);
});

test("a refused save names the field it is about, so the field says why", async () => {
  const { refusedField } = await import("../src/screens/Endpoints");
  expect(refusedField('an endpoint with the id "prod" exists: choose another id')).toBe("id");
  expect(refusedField("endpoint id \"my store\": letters, digits, '-', '_' and '.' only")).toBe("id");
  expect(refusedField('endpoint prod: URL "s3.example": relative URL without a base')).toBe("url");
  expect(refusedField("endpoint prod: URL must be http or https")).toBe("url");
  expect(refusedField("a profile name is required")).toBe("profile");
  // anything else is said as a toast
  expect(refusedField("a role ARN is required")).toBe(null);
});

// the table the terminal is tested against too (crates/fmt/cases.json):
// the same size and length of time, the same figure, here in the app's words, where a figure and its unit never
// part at a line's end (a space that does not break, in every language: "346 ms" read as "346" and "ms" on macOS)
const nb = (text: string) => text.replace(/(\d) (?=(?:ms|s|min|h|B|KiB|MiB|GiB|TiB|PiB)\b)/g, "$1\u00a0");
test("one way to write a figure, in the app and in the terminal", async () => {
  const { bytes, duration } = await import("../src/format");
  expect(duration(346)).toBe("346\u00a0ms");
  const sizes: [number, string][] = [
    [0, "0 B"],
    [1, "1 B"],
    [512, "512 B"],
    [999, "999 B"],
    [1000, "1.0 KiB"],
    [1020, "1.0 KiB"],
    [1023, "1.0 KiB"],
    [1024, "1.0 KiB"],
    [1280, "1.3 KiB"],
    [1536, "1.5 KiB"],
    [10239, "10.0 KiB"],
    [10240, "10.0 KiB"],
    [10291, "10.0 KiB"],
    [102348, "99.9 KiB"],
    [102400, "100 KiB"],
    [1048064, "1.0 MiB"],
    [1048575, "1.0 MiB"],
    [1048576, "1.0 MiB"],
    [1572864, "1.5 MiB"],
    [104805171, "99.9 MiB"],
    [536870912, "512 MiB"],
    [1073741823, "1.0 GiB"],
    [1073741824, "1.0 GiB"],
    [1099511627776, "1.0 TiB"],
    [1125899906842624, "1.0 PiB"],
    [1152921504606847000, "1,024 PiB"],
  ];
  for (const [n, text] of sizes) expect(bytes(n)).toBe(nb(text));
  const times: [number, string][] = [
    [0, "0 ms"],
    [0.04, "0.0 ms"],
    [0.25, "0.3 ms"],
    [0.42, "0.4 ms"],
    [1, "1.0 ms"],
    [9.94, "9.9 ms"],
    [9.95, "10 ms"],
    [12.5, "13 ms"],
    [84, "84 ms"],
    [84.5, "85 ms"],
    [999.4, "999 ms"],
    [999.5, "1.00 s"],
    [1000, "1.00 s"],
    [2350, "2.35 s"],
    [2345, "2.35 s"],
    [9994, "9.99 s"],
    [9995, "10.0 s"],
    [41249, "41.2 s"],
    [59949, "59.9 s"],
    [59950, "1 min 00 s"],
    [60000, "1 min 00 s"],
    [146000, "2 min 26 s"],
    [185000, "3 min 05 s"],
    [3599499, "59 min 59 s"],
    [3599500, "1 h 00 min"],
    [5976000, "1 h 40 min"],
    [86400000, "24 h 00 min"],
    [-2350, "−2.35 s"],
    [-4, "−4.0 ms"],
    [-185000, "−3 min 05 s"],
  ];
  for (const [ms, text] of times) expect(duration(ms)).toBe(nb(text));
});

test("an operation of two hundred thousand requests says its span (no spread of every row into one call)", async () => {
  const { spanMs } = await import("../src/ui/runview");
  const rows = Array.from({ length: 200000 }, (_, i) => ({ time: new Date(Date.UTC(2026, 10, 7) + i).toISOString(), latencyMs: 5 }));
  expect(spanMs(rows)).toBe(199999 + 5);
});

test("a program's runs over time: the axis's two ends read apart (their seconds, where they are of one minute)", async () => {
  const { when } = await import("../src/ui/plots/runs");
  const { clock, day, hm } = await import("../src/format");
  const [a, b, c, d] = ["2026-11-07T09:12:05", "2026-11-07T09:12:48", "2026-11-07T14:05:00", "2026-11-06T14:05:00"];
  expect(when(a, b)).toBe(clock(a, "s"));
  expect(when(a, b)).not.toBe(when(b, a));
  expect(when(a, c)).toBe(hm(a));
  expect(when(c, d)).toBe(day(c));
});

test("runs listed together are told apart by their time of day, and by their date once they are of other days", async () => {
  const { date, hm, moments } = await import("../src/format");
  const [a, b, c] = ["2026-11-07T09:12:00", "2026-11-07T14:05:00", "2026-11-06T14:05:00"];
  expect(moments([a, b])(b)).toBe(hm(b));
  expect(moments([a, b, c])(b)).toBe(date(b));
  expect(moments([a, b, c])(b)).not.toBe(moments([a, b, c])(c));
});

test("a figure and a count beside it use the region's marks alike (English in Germany: 12.345 beside 2,35 s)", async () => {
  await open("../App.tsx", { ...desktop, locale: "en-DE" });
  const { bytes, count, duration, money, rate, separators } = await import("../src/format");
  // (the marks as the engine's Intl writes the region's: a headless engine without locale data writes en-US's)
  const { group: g, decimal: d } = separators();
  expect(count(12345)).toBe(`12${g}345`);
  expect(duration(2350)).toBe(`2${d}35\u00a0s`);
  expect(bytes(1536)).toBe(`1${d}5\u00a0KiB`);
  expect(money(1234.5, "EUR")).toBe(`1${g}234${d}50 EUR`);
  expect(rate(4.25)).toBe(`4${d}3`);
});

test("a shared page's next step: run again only for a program's run, and an identity quoted as TOML reads it", async () => {
  const { sharedNext } = await import("../src/ui/runview");
  // a program's run: record it again, and how to keep a finding
  const own = sharedNext("python3 etl.py", "obs.hot|b/k");
  expect(own.length).toBe(2);
  expect(own[0].includes("sonde run -- python3 etl.py")).toBe(true);
  expect(own[1].includes('"obs.hot|b/k" = "') && own[1].includes("[check.findings]")).toBe(true);
  // a file imported, a replay: recorded by no command, held to no expect (34.3 said "sonde run -- imported from …")
  for (const c of ["imported from S3 server access log", "replay of x.sonde", null]) expect(sharedNext(c, "obs.hot|b/k").length).toBe(0);
  // a pass of logs: no run again, but its next pass is checked, so a finding may be expected
  const logs = sharedNext("logs of s3://b/logs/", "obs.hot|b/k");
  expect(logs.length).toBe(1);
  expect(logs[0].includes("[check.findings]")).toBe(true);
  // an identity with a quote or a control character stays one TOML string
  expect(sharedNext("etl", 'obs.hot|b/"k\u001b')[1].includes('"obs.hot|b/\\"k\\u001b"')).toBe(true);
});

test("the folder uploads share, and a straggling part", async () => {
  const { sharedFolder } = await import("../src/ui/runview");
  const { stragglersOf } = await import("../src/ui/plots");
  expect(sharedFolder(["a/b/c/1", "a/b/d", "a/bx"])).toBe("a/");
  expect(sharedFolder(["x"])).toBe("");
  const part = (id: number, latencyMs: number) => ({ id, latencyMs, kind: "UploadPart", time: "2026-11-07T00:00:00Z", endpoint: "e", method: "PUT", target: "b/k", status: 200, retries: 0, requestId: null });
  const late = stragglersOf([part(1, 100), part(2, 110), part(3, 120), part(4, 400), part(5, 150)]);
  expect([...late.keys()]).toEqual([4]);
  // a few milliseconds over a median of one is no straggler
  expect(stragglersOf([part(1, 1), part(2, 1), part(3, 5)]).size).toBe(0);
});

test("one function writes a duration, and a scenario has words", async () => {
  const format = await import("../src/format");
  expect(format.duration(0.42)).toBe(nb("0.4 ms"));
  expect(format.duration(840)).toBe(nb("840 ms"));
  expect(format.duration(2350)).toBe(nb("2.35 s"));
  expect(format.duration(185000)).toBe(nb("3 min 05 s"));
  // the older names are gone
  expect("ms" in format).toBe(false);
  expect(format.factor(1.5)).toBe("1.5");
  expect(format.rate(4.25)).toBe("4.3");
  expect(format.rate(120.4)).toBe("120");
  // one writing of a date with its time: to the millisecond it is the same, the seconds after the minutes
  const at = "2026-11-07T00:22:25.074";
  const coarse = format.date(at);
  const fine = format.date(at, "ms");
  expect(coarse.includes("22")).toBe(true);
  expect(fine.replace(":25.074", "")).toBe(coarse);
  expect(fine.startsWith(format.day(at))).toBe(true);
  // one clock: a time to the minute, the second or the millisecond follows the reader's hour cycle (hm's)
  expect(format.clock(at, "m")).toBe(format.hm(at));
  expect(format.clock(at).replace(".074", "")).toBe(format.clock(at, "s"));
  expect(format.clock(at, "s").replace(":25", "")).toBe(format.hm(at));
  const { scenarioLabel } = await import("../src/ui/history");
  const { scenarioAbout } = await import("../src/trials");
  // how hard the two that can be pressed harder press, said where it is more than once
  expect(scenarioAbout("slowdown", "x")).toBe("503 SlowDown on each distinct request's first attempt");
  expect(scenarioAbout("slowdown", "x", false, 3)).toBe("503 SlowDown on each distinct request's first 3 attempts");
  expect(scenarioAbout("cut-body", "x", false, 3)).toBe("Each download's first answer stops half way through its body");
  expect(scenarioAbout("slowdown", "the project's own", true, 3)).toBe("the project's own");
  expect(scenarioLabel("slowdown")).toBe("The store asks to slow down");
  // one sonde has no words for keeps its own name
  expect(scenarioLabel("made-up")).toBe("made-up");
});

test("a run reads as four signals and in flight; what a log without times cannot say is said, never 0", async () => {
  const { signalTiles, brief, kindStats, sizeLabel, sizeRange, nearestLimit } = await import("../src/signals");
  // signals as Rust counts them: slices of requests (ok, server errors, retries), the most in flight in each
  type Bin = { ok: number; server: number; retried: number; flight: number };
  const bin = (ok: number, server = 0, retried = 0, flight = 0): Bin => ({ ok, server, retried, flight });
  const signalsOf = (bins: Bin[], wallMs: number, bytesUp: number, bytesDown: number, timed = true): Signals => {
    const sum = (xs: number[]) => xs.reduce((a, b) => a + b, 0);
    const binS = wallMs / bins.length / 1000;
    const per = (n: number) => (timed ? n / (wallMs / 1000) : null);
    const n = bins.map((b) => b.ok + b.server);
    const requests = sum(n);
    const zero = bins.map(() => 0);
    const up = bins.map((b) => (1024 * b.ok * (bytesUp ? 1 : 0)) / binS);
    const peak = Math.max(...bins.map((b) => b.flight));
    return {
      timed,
      wallMs,
      binMs: wallMs / bins.length,
      bins: bins.length,
      rate: { value: per(requests), unit: "1/s", series: n.map((x) => x / binS), requests },
      errors: { value: sum(bins.map((b) => b.server)) / requests, series: bins.map((b) => b.server), count: sum(bins.map((b) => b.server)), counts: { client: 0, server: sum(bins.map((b) => b.server)), transport: 0, injected: 0 }, client: zero, server: bins.map((b) => b.server), transport: zero, injected: zero, retries: bins.map((b) => b.retried), retriesTotal: sum(bins.map((b) => b.retried)) },
      latency: { value: timed ? 2 : null, series: bins.map(() => 2), p50Ms: timed ? 2 : null, p95Ms: timed ? 6 : null, p99Ms: timed ? 9 : null, p95: bins.map(() => 6), p99: bins.map(() => 9) },
      bytes: { value: per(bytesUp + bytesDown), series: up, upPerSec: per(bytesUp), downPerSec: per(bytesDown), up, down: zero, upBytes: bytesUp, downBytes: bytesDown },
      inFlight: { value: timed ? peak : null, series: bins.map((b) => b.flight), peak, peakAtMs: 0 },
      firstByte: null,
      sizes: { request: [], response: [], throughput: [], mibPerSec: null },
      statuses: [],
      cost: { amount: 0, currency: "USD", kinds: [] },
      prefixes: [],
    } as unknown as Signals;
  };
  const bins = [bin(30, 0, 0, 2), bin(9, 1, 2, 4)];
  const summary = { requests: 40, errors: 1, misses: 0, refused: 0, seconds: 2, bytesUp: 39936, bytesDown: 0, kinds: [] };
  const s = signalsOf(bins, 2000, 39936, 0);
  expect(s.rate.value).toBe(20);
  expect(s.inFlight.series).toEqual([2, 4]);
  const tiles = signalTiles(s);
  expect(tiles.map((x) => x.id)).toEqual(["rate", "errors", "latency", "bytes", "inFlight"]);
  expect(tiles[0].value).toBe("20/s");
  expect(tiles[0].detail).toBe(nb("40 requests in 2.00 s"));
  expect(tiles[1].value).toBe("3%");
  expect(tiles[1].detail).toBe("1 server · 2 retries");
  expect(tiles[1].tone).toBe("fail");
  // one failure, one colour: errors that are all the program's own (4xx) are in the client's tone, as on their charts
  const clientOnly = signalTiles({ ...s, errors: { ...s.errors, counts: { ...s.errors.counts, client: s.errors.count, server: 0 } } });
  expect(clientOnly[1].tone).toBe("client");
  expect(tiles[2].value).toBe(nb("2.0 ms"));
  expect(tiles[2].detail).toBe(nb("p95 6.0 ms · p99 9.0 ms"));
  expect(tiles[3].value).toBe(nb("19.5 KiB/s"));
  expect(tiles[3].detail).toBe(nb("↑ 19.5 KiB/s ↓ 0 B/s"));
  expect(tiles[4].value).toBe("4");
  // a CloudTrail file has no times: no rate, no latency, no pace of bytes, and nothing drawn over time
  const untimed = signalTiles(signalsOf(bins, 2000, 39936, 0, false));
  expect(untimed[0].value).toBe("Not timed");
  expect(untimed[0].detail).toBe("40 requests");
  expect(untimed[2].value).toBe("Not timed");
  expect(untimed[3].value).toBe(nb("39.0 KiB"));
  expect(untimed[3].detail).toBe(nb("↑ 39.0 KiB ↓ 0 B"));
  expect(untimed[4].value).toBe("Not timed");
  expect(untimed.every((x) => x.id === "errors" || x.series.length === 0)).toBe(true);
  // a run of a moment says totals, not rates, and draws no line: 9 requests in a third of a second
  expect(brief(s)).toBe(false);
  const moment = signalsOf([bin(5, 2), bin(2)], 334, 0, 3145728);
  expect(brief(moment)).toBe(true);
  const short = signalTiles(moment);
  expect(short[0].label).toBe("Requests");
  expect(short[0].value).toBe("9 requests");
  expect(short[0].detail).toBe(nb("in 334 ms"));
  expect(short[1].value).toBe("2 of 9");
  // a percentile of nine requests is one of them: said
  expect(short[2].detail).toBe(nb("p95 6.0 ms · of only 9"));
  expect(short[3].value).toBe(nb("3.0 MiB"));
  expect(short[3].detail).toBe(nb("↑ 0 B ↓ 3.0 MiB"));
  expect(short[4].detail).toBe("of 9 requests");
  expect(short.every((x) => x.series.length === 0)).toBe(true);
  // Rust's own flag (under a second) says totals too, and draws no line, however many requests it holds
  expect(brief({ ...s, short: true })).toBe(true);
  const quick = signalTiles({ ...s, short: true });
  expect(quick[0].label).toBe("Requests");
  expect(quick[0].value).toBe("40");
  expect(quick[1].value).toBe("3%");
  expect(quick.every((x) => x.series.length === 0)).toBe(true);
  // the run by kind: Rust's table
  const own = kindStats({ summary: { ...summary, kinds: [{ kind: "PutObject", count: 12, errors: 6, misses: 0, errorShare: 0.5, bytesUp: 0, bytesDown: 0, p50Ms: 1, p95Ms: 2, p99Ms: 3, maxMs: 4, few: true }] } });
  expect(own).toEqual([{ kind: "PutObject", count: 12, errorShare: 0.5, p50Ms: 1, p95Ms: 2, p99Ms: 3, few: true }]);
  // sizes by their bounds; a prefix by the nearer of its two limits
  expect(sizeLabel(0)).toBe("empty");
  expect(sizeLabel(1024)).toBe(nb("≤ 1.0 KiB"));
  expect(sizeRange(1024)).toBe(nb("512 B – 1.0 KiB"));
  expect(sizeRange(0)).toBe("empty");
  expect(nearestLimit({ readShare: 0.1, writeShare: 0.4 })).toEqual({ share: 0.4, kind: "writes" });
});

test("a stretch of time in a link: read from a query or a hash, as slices of the reader's own run", async () => {
  const { rangeOf, rangeParam, slicesOf } = await import("../src/range");
  expect(rangeOf("?range=120-480")).toEqual([120, 480]);
  expect(rangeOf("?path=%2Fa.sonde&range=0-1500")).toEqual([0, 1500]);
  expect(rangeOf("#range=10.5-20")).toEqual([10.5, 20]);
  // backwards, empty or not a range: nothing
  expect(rangeOf("?range=480-120")).toBe(null);
  expect(rangeOf("?range=5-5")).toBe(null);
  expect(rangeOf("?arrange=1-2")).toBe(null);
  expect(rangeOf("")).toBe(null);
  expect(rangeParam([120.4, 479.2])).toBe("range=120-480");
  // 100 ms slices, 20 of them: the first and the last slice the stretch covers
  expect(slicesOf([120, 480], 100, 20)).toEqual([1, 4]);
  // past the run's end: up to its last slice; less than two slices: no stretch
  expect(slicesOf([1500, 9000], 100, 20)).toEqual([15, 19]);
  expect(slicesOf([120, 180], 100, 20)).toBe(null);
});

test("a trial's load: so many times the clean run's where it sent more, the two counts where it sent fewer", async () => {
  const { trialText } = await import("../src/ui/history");
  const base = { scenario: "slowdown", about: "", standing: "broke", exit: 1, cleanExit: 0, faults: 1, retried: 0, droppedReads: 0, droppedWrites: 1, attempts: 1, leftUploads: 0, wroteTwice: 0 } as unknown as import("../src/types").Trial;
  expect(trialText({ ...base, requests: 1, cleanRequests: 7 })).toBe("1 fault, 0 retried · 1 of the clean run's 7 requests");
  expect(trialText({ ...base, requests: 14, cleanRequests: 7 })).toBe("1 fault, 0 retried · 2.0× the requests");
});

test("a scenario's verdicts over the program's runs read in a few words; the refused have a tone of their own", async () => {
  const { trialSince, STANDING } = await import("../src/ui/history");
  const { date, hm } = await import("../src/format");
  const base = { scenario: "slowdown", about: "", exit: 0, cleanExit: 0, attempts: 1, faults: 1, retried: 0, requests: 1, cleanRequests: 1, leftUploads: 0, wroteTwice: 0, droppedReads: 0, droppedWrites: 0 };
  const at = ["2026-11-10T09:00:00Z", "2026-11-11T09:00:00Z", "2026-11-12T09:00:00Z"];
  // one verdict has no history to tell
  expect(trialSince({ ...base, standing: "broke", history: [{ at: at[0], standing: "broke", run: "a" }] })).toBe(null);
  // broke, then survived: in how many of the runs, since when, and that it broke before
  const fixed = { ...base, standing: "survived" as const, history: [{ at: at[0], standing: "broke" as const, run: "a" }, { at: at[1], standing: "broke" as const, run: "b" }, { at: at[2], standing: "survived" as const, run: "c" }] };
  expect(trialSince(fixed)).toBe(`Survived in 1 of 3 runs, since ${date(at[2])}; broke before`);
  // the same all along: in how many, since when ("Broke in 3 of 3 runs, since 08:33" where that is today)
  expect(trialSince({ ...base, standing: "broke", history: [{ at: at[0], standing: "broke", run: "a" }, { at: at[1], standing: "broke", run: "b" }] })).toBe(`Broke in 2 of 2 runs, since ${date(at[0])}`);
  const today = new Date().toISOString();
  expect(trialSince({ ...base, standing: "broke", history: [{ at: today, standing: "broke", run: "a" }, { at: today, standing: "broke", run: "b" }] })).toBe(`Broke in 2 of 2 runs, since ${hm(today)}`);
  // a refusal by the policy is never a failure's red, nor a degraded run's amber
  expect(STANDING.refused).toBe("refused");
  expect(([STANDING.degraded, STANDING.broke] as string[]).includes(STANDING.refused)).toBe(false);
});

test("what looks pressable answers a press: a chart without the pointer, its how to read, a figure, New run, the sidebar's toggle", async () => {
  const app = await open("../App.tsx", desktop);
  await openExample(app);
  await app.waitFor("id:run-summary", { timeout: 10000 });
  // a figure of the header opens its chart, its detail where the pointer rests
  expect(app.enabled("id:signal-rate")).toBe(true);
  // the shape strip with no pointer over it (Return, or a press on no slice): its busiest slice narrows the operations
  await app.press("id:run-shape");
  await app.waitFor("id:clear-filter", { timeout: 5000 });
  await app.press("id:clear-filter");
  await app.waitUntil(() => !app.shows("id:clear-filter"), { timeout: 2000 });
  // an operation's requests over its time, pressed with no pointer: its first request
  await app.press("text:manifest 3 written");
  await app.waitFor("id:operation-detail");
  await app.press("id:waterfall");
  await app.waitFor("id:record-detail", { timeout: 5000 });
  await app.press("id:inspector-close");
  await app.waitUntil(() => !app.shows("id:inspector"), { timeout: 2000 });
  // a chart's how to read opens on a press of its title, and Escape closes it
  await app.press("id:signal-latency");
  await app.waitFor("id:time-pane");
  await app.waitFor("id:chart-distribution-how", { timeout: 5000 });
  expect(app.viewStyle("id:chart-distribution-how")?.effectiveOpacity ?? 0).toBe(1);
  await app.press("id:chart-distribution-how");
  await app.waitFor("id:chart-distribution-how-text", { timeout: 2000 });
  await app.keyboard.press("escape");
  await app.waitUntil(() => !app.shows("id:chart-distribution-how-text"), { timeout: 2000 });
  // the sidebar's Runs, pressed in Runs, lets the run go: the command bar
  await app.press("id:nav-runs");
  await app.waitUntil(() => !app.shows("id:run-pane"), { timeout: 2000 });
  await app.waitFor("id:run-command");
  // the sidebar's toggle always toggles, with a run chosen or none
  expect(app.viewStyle("id:toggle-sidebar")?.effectiveOpacity ?? 0).toBe(1);
  await app.press("id:toggle-sidebar");
  await app.waitUntil(() => !app.shows("id:sidebar"), { timeout: 2000 });
  await app.press("id:toggle-sidebar");
  await app.waitFor("id:sidebar", { timeout: 2000 });
});

test("the sidebar's toggle: in the sidebar's own strip on macOS and Linux, at the toolbar's start on Windows; never drawn pressed", async () => {
  for (const platform of ["macos", "linux", "windows"] as const) {
    const app = await open("../App.tsx", { ...desktop, platform });
    await app.waitFor("id:sidebar");
    expect(app.shows("id:sidebar-strip >> id:toggle-sidebar")).toBe(platform !== "windows");
    expect(app.shows("id:toolbar >> id:toggle-sidebar")).toBe(platform === "windows");
    // a command, not a state: no fill while the sidebar shows
    expect(app.viewStyle("id:toggle-sidebar")?.backgroundColor ?? null).toBe(null);
    // hidden, the toolbar has it back
    await app.keyboard.press("mod+b");
    await app.waitFor("id:sidebar", { state: "gone" });
    expect(app.shows("id:toolbar >> id:toggle-sidebar")).toBe(true);
    app.dispose();
  }
});

test("on Linux the main window keeps no hidden field for focus to rest in: since Native Shell 0.9, GTK's first focus passes over text fields", async () => {
  const app = await open("../App.tsx", { ...desktop, platform: "linux" });
  await app.waitFor("id:sidebar");
  expect(app.count("id:focus-rest")).toBe(0);
});

test("an endpoint's commands are behind its ⋯, in full at rest: test, edit, remove", async () => {
  const app = await open("../App.tsx", desktop);
  await place(app, "endpoints");
  await openDemo(app);
  await app.waitFor("id:endpoint-more-demo", { timeout: 10000 });
  expect(app.viewStyle("id:endpoint-more-demo")?.effectiveOpacity ?? 0).toBe(1);
  await app.press("id:endpoint-more-demo");
  expect(app.menu()!.map((m) => m.label)).toEqual(["Test connection", "Edit", "Remove…"]);
  await app.closeMenu();
});

test("a narrow pane's inspector is a dialog of its own, named by its title", async () => {
  // a pane under 780 pt beside the sidebar: the inspector comes in from the edge (Native Shell's Sheet, a modal dialog)
  const app = await open("../App.tsx", { ...desktop, width: 960 });
  await openExample(app);
  await app.waitFor("id:run-summary", { timeout: 10000 });
  await app.press("text:manifest 3 written");
  await app.waitFor("id:operation-detail");
  // a dialog to a screen reader, its title its name, its controls inside it
  expect(app.shows("role:dialog[Operation]")).toBe(true);
  expect(app.shows("role:dialog >> id:inspector-close")).toBe(true);
  await app.press("id:inspector-close");
  await app.waitUntil(() => !app.shows("id:inspector"), { timeout: 2000 });
  expect(app.shows("role:dialog")).toBe(false);
});

test("closing the main window quits, on every platform, and its Settings window goes with it", async () => {
  for (const platform of ["macos", "windows", "linux"] as const) {
    const app = await open("../App.tsx", { ...desktop, platform });
    await place(app, "settings");
    expect(app.windowIds()).toEqual(["main", "settings"]);
    // nothing at work: no question
    await app.window("main").pressClose();
    expect(app.dialogs()).toEqual([]);
    await app.waitUntil(() => app.quit(), { timeout: 3000 });
  }
});

test("a middle press on a run in the list opens it in a window of its own, the main window's run left as it was", async () => {
  const app = await open("../App.tsx", desktop);
  await openExample(app);
  await app.waitFor("id:run-pane", { timeout: 10000 });
  expect(app.windowIds()).toEqual(["main"]);
  await app.press("id:run-0", { button: "middle" });
  await app.waitUntil(() => app.windowIds().length === 2, { timeout: 3000 });
  expect(app.shows("id:run-pane")).toBe(true);
});

test("the Dock's icon (a later launch) brings the main window forward", async () => {
  const app = await open("../App.tsx", desktop);
  await place(app, "settings");
  expect(app.window("main").state()?.focused).toBe(false);
  await app.reopen();
  expect(app.window("main").state()?.focused).toBe(true);
  expect(app.quit()).toBe(false);
});

test("the quit question is asked once: a second close or Quit while it is open waits for its answer", async () => {
  const { oneAtATime } = await import("../src/ui/kit");
  let asked = 0;
  let answer: (yes: boolean) => void = () => {};
  const ask = oneAtATime(() => (asked++, new Promise<boolean>((r) => (answer = r))));
  const first = ask();
  expect(await ask()).toBe(null);
  expect(asked).toBe(1);
  answer(true);
  expect(await first).toBe(true);
  // answered: the next press asks again
  const next = ask();
  expect(asked).toBe(2);
  answer(false);
  expect(await next).toBe(false);
});

test("34.7: how many at once and on how many connections, what found nothing beside the errors, and what failing cost", async () => {
  const { signalTiles, concurrencySaid, transportSaid } = await import("../src/signals");
  const base = {
    short: false, startMs: 0, timed: true, wallMs: 2000, binMs: 1000, bins: 2,
    rate: { value: 86, unit: "1/s", series: [86, 86], requests: 172 },
    errors: { value: 0, series: [0, 0], count: 0, counts: { client: 0, server: 0, throttled: 0, transport: 0, injected: 0 }, client: [0, 0], server: [0, 0], throttled: [0, 0], transport: [0, 0], injected: [0, 0], retries: [0, 0], retriesTotal: 0, gaveUp: 0 },
    latency: { value: 1, series: [1, 1], p50Ms: 1, p95Ms: 3, p99Ms: 4, p95: [3, 3], p99: [4, 4] },
    bytes: { value: 1, series: [1, 1], upPerSec: 1, downPerSec: 1, up: [1, 1], down: [1, 1], upBytes: 1, downBytes: 1 },
    inFlight: { value: 8, series: [8, 2], peak: 8, peakAtMs: 12 },
    firstByte: null, sizes: { request: [], response: [], throughput: [], mibPerSec: null }, statuses: [], cost: { amount: 0, currency: "USD", kinds: [] }, prefixes: [],
  } as unknown as Signals;
  // a run before 34.6: no connections, and with no mean nothing more is said
  expect(concurrencySaid(base)).toBe("");
  expect(signalTiles(base)[4].detail).toBe(nb("at +12 ms"));
  // the connections and the profile's mean, in the in-flight figure's tooltip
  const conn = { ...base, connections: 12 } as Signals;
  expect(signalTiles(conn, 0, 1.4)[4].detail).toBe(nb("at +12 ms · mean 1.4 · 12 connections for 172 requests"));
  // the signals' own mean (34.7) wins over the profile's
  expect(concurrencySaid({ ...conn, inFlight: { ...conn.inFlight, mean: 2.5 } }, 1.4)).toBe("mean 2.5 · 12 connections for 172 requests");
  // what found nothing, said beside "0% errors" in the header's line
  const tiles = signalTiles(base, 115);
  expect(tiles[1].value).toBe("0%");
  expect(tiles[1].aside).toBe("67% not found");
  expect(signalTiles(base)[1].aside).toBe(undefined);
  // the time failures took, and why requests got no answer, only where Rust counted them
  const failing = { ...base, errors: { ...base.errors, count: 3, counts: { ...base.errors.counts, transport: 3 }, failedMs: 840, transportCauses: [{ cause: "timeout", n: 2 }, { cause: "reset", n: 1 }] } } as Signals;
  expect(signalTiles(failing)[1].detail).toBe(nb("3 no answer · the failed requests took 840 ms"));
  expect(transportSaid(failing)).toBe("timeout: 2 · reset: 1");
  expect(transportSaid(base)).toBe("");
});

test("34.7: chart answers say what the chart can truly tell", async () => {
  const { sizesSaid, errorRateSaid, statusRows, statusesSaid, lanesSaid, noncurrentSaid, bytesSaid, prefixSaid, kindsScale } = await import("../src/ui/plots");
  const sig = (x: object) => x as unknown as Signals;
  // bodies: the answer is of the bodies with content, the empty ones said apart
  const sizes = (response: { leBytes: number; count: number }[]) => sig({ sizes: { request: [], response: response.map((b) => ({ ...b, bytes: 0 })), throughput: [], mibPerSec: null } });
  expect(sizesSaid(sizes([{ leBytes: 0, count: 300 }, { leBytes: 128, count: 100 }, { leBytes: 4096, count: 52 }]))).toBe(nb("Most bodies with content: ≤ 128 B (100 of 152); 300 bodies were empty"));
  // 39: sent and received bodies are counted as bodies, never as requests (a run of 172 said "192 requests had none")
  const both = sig({ sizes: { request: [{ leBytes: 0, count: 143, bytes: 0 }, { leBytes: 1024, count: 29, bytes: 0 }], response: [{ leBytes: 0, count: 49, bytes: 0 }, { leBytes: 1024, count: 123, bytes: 0 }], throughput: [], mibPerSec: null } });
  expect(sizesSaid(both)).toBe(nb("Most bodies with content: ≤ 1.0 KiB (152 of 152); 192 bodies were empty"));
  expect(sizesSaid(sizes([{ leBytes: 128, count: 100 }]))).toBe(nb("Most bodies: ≤ 128 B (100)"));
  expect(sizesSaid(sizes([{ leBytes: 0, count: 9 }]))).toBe("Every body empty (9)");
  // a handful: how many of how many, never a share over time
  const few = sig({ binMs: 100, startMs: 0, rate: { series: [40, 50] }, errors: { series: [2, 0] } });
  expect(errorRateSaid(few)).toBe("2 of 9 requests failed: too few for a share over time");
  // one row a status: a 404 with S3's code and a HEAD's without are one; two codes of one status stay two
  const st = (status: number | null, code: string | null, count: number) => ({ status, code, count, injected: 0, firstMs: count, lastMs: count * 2 });
  const rows = statusRows(sig({ statuses: [st(200, null, 50), st(404, "NoSuchKey", 60), st(404, null, 40), st(400, "A", 1), st(400, "B", 1)] }));
  expect(rows.map((r) => [r.status, r.code, r.count, !!r.bare])).toEqual([[200, null, 50, false], [404, "NoSuchKey", 100, true], [400, "A", 1, false], [400, "B", 1, false]]);
  expect(rows[1].firstMs).toBe(40);
  expect(statusesSaid(sig({ statuses: [st(404, "NoSuchKey", 60), st(404, null, 40)] }))).toBe("All 100 answers were 404 NoSuchKey");
  // lanes: the mean and the connections, of the whole run (not of a zoom)
  const p = { peakInFlight: 8, peakAtMs: 12, meanInFlight: 1.4, inFlight: [], rate: [], binMs: 1, startMs: 0, wallMs: 2000, cost: { currency: "USD" } } as never;
  const s = sig({ inFlight: { peak: 8 }, connections: 12, rate: { requests: 172 } });
  expect(lanesSaid(p, null, s)).toBe(nb("Up to 8 requests in flight, at +12 ms · mean 1.4 · 12 connections for 172 requests"));
  expect(lanesSaid(p, [0, 5], s)).not.toContain("connections");
  // a versioned bucket's leftovers, only where there are some
  expect(noncurrentSaid({ currency: "USD", storage: { bytes: 0, perMonth: 0, versioned: true, noncurrent: 3, noncurrentBytes: 2048, noncurrentPerMonth: 0.5 } } as never)).toBe(nb("3 deletes left noncurrent versions (2.0 KiB), 0.50 USD a month until a lifecycle rule expires them"));
  expect(noncurrentSaid({ currency: "USD", storage: { bytes: 0, perMonth: 0, versioned: true, noncurrent: 0, noncurrentBytes: 0, noncurrentPerMonth: 0 } } as never)).toBe("");
  expect(noncurrentSaid({ currency: "USD" } as never)).toBe("");
  // the bytes read again and what listings returned, when Rust counts them
  const b = sig({ binMs: 1000, startMs: 0, bytes: { up: [0], down: [1024], upBytes: 0, downBytes: 4096, readAgain: 1024 }, listing: { lists: 3, keys: 2000 } });
  expect(bytesSaid(b)).toBe(nb("↑ 0 B sent, ↓ 4.0 KiB received; the most at +0 ms; 1.0 KiB read again (25% of what was received); 3 listings returned 2,000 keys"));
  // a run under a second has no busiest second to say
  const pre = (wallMs: number) => ({ wallMs, prefixes: [{ prefix: "data/", requests: 60, peakPerSecond: 60 }] }) as never;
  expect(prefixSaid(pre(467))).toBe("Most at data/: 60 requests, all within a second");
  expect(prefixSaid(pre(4000))).toBe("Most at data/: 60 requests, 60/s at its busiest");
  // the kinds' one scale reaches from the fastest median to the slowest p95, a decade at least
  const [lo, hi] = kindsScale([{ rows: [{ p50: 1, p95: 3 }] }, { rows: [{ p50: 2, p95: 100 }] }]);
  expect(lo).toBeLessThan(0);
  expect(hi).toBeGreaterThan(2);
  // and its note says that reach, not its top decade's line (a p95 of 19 ms is not "to 10 ms")
  const { kindsReach } = await import("../src/ui/plots");
  expect(kindsReach([{ rows: [{ p50: 1.2, p95: 3 }] }, { rows: [{ p50: 2, p95: 19 }] }])).toEqual({ a: nb("1.2 ms"), b: nb("19 ms") });
});

test("34.7: an operation's time to the µs, a request's moment from the run's start, its new connection and its retry's wait", async () => {
  const { episodeMs, programSaid } = await import("../src/ui/runview");
  const { recordTime, newConnection } = await import("../src/ui/record");
  const { attemptGap } = await import("../src/ui/request");
  const { heldSaid } = await import("../src/ui/history");
  // Rust's own, or read from the µs of its text: never "0 ms" of a 0.2 ms operation
  expect(Math.abs(episodeMs({ start: "2026-12-01T07:04:06.100100Z", end: "2026-12-01T07:04:06.100300Z" }) - 0.2) < 1e-6).toBe(true);
  expect(episodeMs({ start: "2026-12-01T07:04:06.100Z", end: "2026-12-01T07:04:06.107Z", tookMs: 6.85 })).toBe(6.85);
  expect(recordTime("2026-12-01T07:04:06.252Z", "2026-12-01T07:04:06.100Z")).toMatch(/ · \+152 ms$/);
  expect(recordTime("2026-12-01T07:04:06.252Z", null)).not.toContain("+");
  expect(newConnection({ responseHeaders: [{ name: "x-sonde-conn", value: "new" }] })).toBe(true);
  expect(newConnection({ responseHeaders: [{ name: "ETag", value: "x" }] })).toBe(false);
  expect(attemptGap({ waitMs: 120 })).toBe(nb("→ 120 ms →"));
  expect(attemptGap({})).toBe("→");
  // the program's time and its wait before its first request, only where Rust counted them
  expect(programSaid({ programMs: 2100, beforeFirstMs: 840 })).toBe(nb(" · the program ran 2.10 s, 840 ms before its first request"));
  expect(programSaid({})).toBe("");
  // 35.0: one time for a run, the program's; a run sonde did not run says its span is one, once
  const { runTime } = await import("../src/ui/runview");
  const { say } = await import("../src/phrases");
  expect(runTime({ summary: { programMs: 576, seconds: 0.552 } as never, time: undefined })).toBe(nb("576 ms"));
  expect(runTime({ summary: { seconds: 0.552 } as never, time: undefined })).toBe(nb("552 ms, first request to last"));
  expect(runTime({ summary: { seconds: 0.552 } as never, time: {} as never })).toBe(nb("552 ms"));
  // a range whose ends read the same is one figure, as Rust says it
  expect(say([{ key: "sim.run", args: { a: "513 ms", b: "513 ms", wall: "576 ms" } }], "")).toBe(nb("replayed without them: the run in 513 ms, not 576 ms (modelled)"));
  expect(say([{ key: "sim.run", args: { a: "466 ms", b: "513 ms", wall: "576 ms" } }], "")).toBe(nb("replayed without them: the run in 466 ms–513 ms, not 576 ms (modelled)"));
  // the CI loop in a line
  const held = { path: "~/proj/sonde.toml", maxRequests: null, maxErrors: 2, maxWaitingMs: 2000, maxTransferBytes: null, baseline: null, tolerance: null, findings: 0, expect: 0 };
  expect(heldSaid(held, true)).toBe(nb("Held by ~/proj/sonde.toml · max-errors 2 · max-waiting 2.00 s · baseline"));
  expect(heldSaid(null, false)).toBe("No sonde.toml holds this program");
});

test("34.8: a 2xx with S3's <Error> is a failure, not an OK", async () => {
  const { statusRows, failuresSaid, stragglersOf } = await import("../src/ui/plots");
  const { statusTone: tone } = await import("../src/ui/plots/system");
  const { statusTone } = await import("../src/ui/runview");
  const sig = (x: object) => x as unknown as Signals;
  const st = (status: number | null, code: string | null, count: number) => ({ status, code, count, injected: 0, firstMs: 0, lastMs: 0 });
  // 99 plain 200s and one 200 InternalError are two rows, the plain ones not taken in
  const rows = statusRows(sig({ statuses: [st(200, null, 99), st(200, "InternalError", 1), st(404, "NoSuchKey", 3), st(404, null, 2)] }));
  expect(rows.map((r) => [r.status, r.code, r.count, !!r.bare])).toEqual([[200, null, 99, false], [200, "InternalError", 1, false], [404, "NoSuchKey", 5, true]]);
  // the failures say what they were: the 2xx failure by its code
  const s = sig({ binMs: 100, startMs: 0, statuses: [st(200, null, 99), st(200, "InternalError", 1)], errors: { series: [1], retries: [0], count: 1, counts: { injected: 0 } } });
  expect(failuresSaid(s)).toContain("200 InternalError");
  // its tone a failure's, where its status alone says OK
  expect([statusTone(200), statusTone(200, true), tone(200, true), tone(503)]).toEqual(["ok", "fail", "fail", "fail"]);
  // a part's time: its last stored attempt, never a fast 503 or a 200 with an <Error>
  const part = (id: number, latencyMs: number, n: number, status = 200, errorIn2xx = false) => ({ id, latencyMs, kind: "UploadPart", time: `2026-11-07T00:00:0${id}Z`, endpoint: "e", method: "PUT", target: "b/k", status, retries: 0, requestId: null, part: n, errorIn2xx });
  const late = stragglersOf([part(1, 5, 1, 503), part(2, 5, 2, 503), part(3, 6, 3, 503), part(4, 100, 1), part(5, 110, 2), part(6, 120, 3), part(7, 400, 4), part(8, 2, 4, 200, true)]);
  expect([...late.keys()]).toEqual([7]);
  // fewer than three parts stored: none said
  expect(stragglersOf([part(1, 5, 1, 503), part(2, 5, 1, 503), part(3, 400, 1), part(4, 100, 2)]).size).toBe(0);
});

test("failures mostly in one burst narrower than their spread are named: how many, how long, from when", async () => {
  const { failuresSaid, burstOf } = await import("../src/ui/plots");
  expect(burstOf([0, 1, 0, 3, 9, 2, 0, 1], 0, 7)).toEqual({ from: 3, to: 5, n: 14 });
  const sig = (series: number[]) => ({ binMs: 10, startMs: 0, statuses: [{ status: 503, code: "SlowDown", count: 16, injected: 0, firstMs: 0, lastMs: 0 }], errors: { series, retries: series.map(() => 0), count: 16, counts: { injected: 0 } } }) as unknown as Signals;
  // 14 of 16 within 30 ms from +30 ms
  expect(failuresSaid(sig([0, 1, 0, 3, 9, 2, 0, 1]))).toContain(nb("14 of them within 30 ms from +30 ms"));
  // spread evenly: no burst to name
  expect(failuresSaid(sig([2, 2, 2, 2, 2, 2, 2, 2]))).not.toContain("of them within");
});

test("a line is drawn only along slices with a value: a gap breaks it, and a slice alone is a dot of its own", async () => {
  const { runsOf, inRun } = await import("../src/ui/plots");
  const rows = [1, 2, 0, 0, 5, 0, 7, 8, 9].map((v) => ({ v }));
  const runs = runsOf(rows, (r) => r.v > 0);
  expect(runs).toEqual([
    { from: 0, to: 1 },
    { from: 4, to: 4 },
    { from: 6, to: 8 },
  ]);
  // a run's mark reads its own rows alone
  expect(inRun(runs[1], 4, 5)).toBe(5);
  expect(inRun(runs[1], 6, 7)).toBe(undefined);
  // neighbours with a value but too far apart in time are two runs
  const timed = [0, 10, 20, 50, 60].map((tMs) => ({ tMs }));
  expect(runsOf(timed, () => true, (a, b) => b.tMs - a.tMs < 15)).toEqual([
    { from: 0, to: 2 },
    { from: 3, to: 4 },
  ]);
});

test("where the time went: the run's parts add up to its time, and its slowest requests' unsplit time is counted once", async () => {
  const { splitRows, changeSplitRows, splitSaid } = await import("../src/ui/plots");
  const limit = { kind: "firstByte", wallMs: 1000, parts: { programMs: 100, firstByteMs: 600, transferMs: 200, throttledMs: 50, failedMs: 50 } };
  const tail = { requests: 10, thresholdMs: 80, ms: 1200, firstByteMs: 900, transferMs: 200, failedMs: 0, unsplitMs: 100 };
  const rows = splitRows(limit as never, tail as never);
  expect(rows.length).toBe(2);
  expect(rows[0].total).toBe(1000);
  expect(rows[0].parts.firstByte).toBe(600);
  // the tail's first bytes hold its unsplit requests whole: taken out once, its bar sums to its time
  expect(rows[1].parts.firstByte).toBe(800);
  expect(rows[1].parts.unsplit).toBe(100);
  expect(rows[1].total).toBe(1100 + 0);
  expect(splitSaid(rows)).toContain("60");
  // a request's time is the store's: what it waited for the program is said apart, never a part of this bar (53.0)
  expect(splitRows(limit as never, { ...tail, programMs: 40 } as never)[1]).toEqual(rows[1]);
  // a limit that says why it has no parts draws no run bar
  expect(splitRows({ ...limit, why: "untimed" } as never, null).length).toBe(0);
  // slowest requests none of whose first bytes were recorded: no bar of theirs (all of it "not recorded" says nothing)
  expect(splitRows(limit as never, { ...tail, firstByteMs: 100, transferMs: 0, unsplitMs: 100 } as never).length).toBe(1);
  // two runs compared: one scale of ms, before then after
  const c = changeSplitRows([limit.parts, { ...limit.parts, firstByteMs: 100 }]);
  expect(c.map((r) => r.total)).toEqual([1000, 500]);
});

test("latency's bands leave out a slice of a request or two among slices of more: no lone spike of one request", async () => {
  const { bandLeast, SLICE_LEAST } = await import("../src/ui/plots");
  const slice = (n: number) => ({ ok: n, miss: 0, client: 0, server: 0 });
  // slices of many and one of a single request: that one is not drawn
  expect(bandLeast({ rate: [slice(9), slice(1), slice(12), slice(2)] } as never)).toBe(SLICE_LEAST);
  // a run of a request or two a slice: every slice with one is drawn
  expect(bandLeast({ rate: [slice(1), slice(2), slice(1), slice(4)] } as never)).toBe(1);
});

test("39: the median over time is a point every five requests or more, each the median of its own requests", async () => {
  const { medianPoints, medianRuns, MEDIAN_LEAST } = await import("../src/ui/plots");
  const slice = (tMs: number, n: number, p50Ms = 1) => ({ tMs, ok: n, miss: 0, client: 0, server: 0, p50Ms, p95Ms: p50Ms, p99Ms: p50Ms, throttled: 0 });
  // slices of 2, 1, 3, 0, 6 requests (10 ms each), every request a sample: windows of 2+1+3 = 6, then 6
  const rate = [slice(0, 2), slice(10, 1), slice(20, 3), slice(30, 0), slice(40, 6)];
  const ms = [1, 9, 2, 3, 4, 5, 1, 1, 1, 1, 1, 1];
  const at = [0, 1, 10, 20, 21, 22, 40, 41, 42, 43, 44, 45];
  const samples = ms.map((m, i) => ({ id: i, group: 0, ms: m, tMs: at[i] }));
  const pts = medianPoints({ rate, samples, binMs: 10 } as never);
  expect(pts.map((x) => [x.from, x.to, x.n, x.p50Ms])).toEqual([[0, 2, 6, 3], [4, 4, 6, 1]]);
  expect(pts.every((x) => x.n >= MEDIAN_LEAST)).toBe(true);
  // the lone 9 ms request is no spike of its own: it is one of its window's six
  expect(Math.max(...pts.map((x) => x.p50Ms))).toBe(3);
  // a pause of three empty slices ends a stretch of the line
  const paused = [slice(0, 5), slice(10, 0), slice(20, 0), slice(30, 0), slice(40, 5)];
  const s2 = [0, 1, 2, 3, 4, 40, 41, 42, 43, 44].map((tMs, i) => ({ id: i, group: 0, ms: 1, tMs }));
  expect(medianRuns(medianPoints({ rate: paused, samples: s2, binMs: 10 } as never)).length).toBe(2);
  // samples not every request (a big run): each slice of enough is its own point, its own median
  expect(medianPoints({ rate: [slice(0, 9, 4), slice(10, 1, 50), slice(20, 12, 5)], samples: [], binMs: 10 } as never).map((x) => x.p50Ms)).toEqual([4, 5]);
});

test("rows of one name are told apart: by the first folder they differ in, and by which writing it is", async () => {
  const { filesApart } = await import("../src/ui/plots/arrived");
  expect(filesApart(["a/b/x.json", "a/c/y.json"]).join()).toBe("x.json,y.json");
  expect(filesApart(["out/east/part-0.parquet", "out/west/part-0.parquet", "out/idx.json"]).join()).toBe("east/part-0.parquet,west/part-0.parquet,idx.json");
  expect(filesApart(["out/state.json", "out/state.json"]).join()).toBe("state.json (1),state.json (2)");
});

test("39: the run before's median is in the legend only where a line of it is drawn in the time shown", async () => {
  const { latencyLegend } = await import("../src/ui/plots");
  const slice = (tMs: number, n: number) => ({ tMs, ok: n, miss: 0, client: 0, server: 0, p50Ms: 1, p95Ms: 1, p99Ms: 1, throttled: 0 });
  const run = (at: number[]) => ({ rate: at.map((tMs) => slice(tMs, 5)), samples: at.flatMap((tMs) => [0, 1, 2, 3, 4].map((k) => ({ id: tMs + k, group: 0, ms: 1, tMs: tMs + k }))), binMs: 10, startMs: 0, wallMs: 20 }) as never;
  const said = (before: unknown, d?: [number, number]) => latencyLegend(run([0, 10]), before as never, d).some((x) => x.label === "Median, the run before");
  // drawn over the whole run, and not over a stretch it has no point in; none at all: nothing said
  expect(said(run([0, 10]))).toBe(true);
  expect(said(run([0, 10]), [50, 80])).toBe(false);
  expect(said(null)).toBe(false);
});

test("39: keys refused are the codes for keys a store does not take; AccessDenied or a 403 alone is not", async () => {
  const { failureOf } = await import("../src/screens/Endpoints");
  const e = (status: number | null, code: string | null, kind = "http") => failureOf({ kind, message: "", status, code });
  expect(e(403, "InvalidAccessKeyId")).toBe("keysRefused");
  expect(e(403, "SignatureDoesNotMatch")).toBe("keysRefused");
  expect(e(403, "AccessDenied")).toBe("other");
  expect(e(403, null)).toBe("other");
  expect(e(null, null, "transport")).toBe("unreachable");
  // a local configuration error (a CA file that cannot be read) is no store unreachable: nothing was tried
  expect(e(null, null, "config")).toBe("other");
});

test("39: the failures' burst of a stretch is the stretch's own, as its sentence says it", async () => {
  const { failureBurst } = await import("../src/ui/plots");
  const b = { binMs: 10, startMs: 0, rate: { series: [] }, errors: { series: [0, 0, 0, 6, 6, 0, 0, 0, 0, 2, 3, 0, 1], retries: [], counts: {} } } as never;
  // the whole run's is slices 3–4; zoomed to 7–12, that stretch's own (9–10), never one outside it
  expect(failureBurst(b)).toEqual({ from: 3, to: 4, n: 12 });
  expect(failureBurst(b, [7, 12])).toEqual({ from: 9, to: 10, n: 5 });
});

test("39: retries drawn as their amplification over time, and the failures' burst as marks where the sentence names one", async () => {
  const { amplification, failureBurst, failureLegend } = await import("../src/ui/plots");
  // slices of 10 ms: 10 requests each (1,000/s), the second sent 5 again, the third none at all
  const s = { binMs: 10, startMs: 0, rate: { series: [1000, 1000, 0] }, errors: { series: [0, 6, 0], retries: [0, 5, 0], retriesTotal: 5, counts: { throttled: 6, server: 0, client: 0, transport: 0, injected: 0 } } } as never;
  // ×1 where none was sent again, 10 ÷ 5 = ×2 where half were, none where nothing was sent
  expect(amplification(s)).toEqual([1, 2, null]);
  expect(amplification(s, [1, 2])).toEqual([2, null]);
  // the legend names the line, not dots
  expect(failureLegend(s).map((x) => x.line ?? null)).toEqual([null, "solid"]);
  // a burst: most failures within a stretch narrower than their spread; the same rule as the sentence's
  const b = { binMs: 10, startMs: 0, rate: { series: [] }, errors: { series: [1, 0, 0, 4, 5, 0, 0, 1], retries: [], counts: {} } } as never;
  expect(failureBurst(b)).toEqual({ from: 3, to: 4, n: 9 });
  const spread = { binMs: 10, startMs: 0, rate: { series: [] }, errors: { series: [2, 0, 2, 0, 2], retries: [], counts: {} } } as never;
  expect(failureBurst(spread)).toBe(null);
});

test("a fix's saving of time stays within its modelled range, and all of them come last", async () => {
  const { savingRows, savingSaid } = await import("../src/ui/plots");
  const ds = [
    { name: "1. serial", savesMs: 900, simulated: { low: 300, high: 600 } },
    { name: "2. small", savesMs: 100 },
    { name: "3. none", savesMs: 0, savesCost: 0.5 },
  ];
  const s = savingRows(ds, 2000, true, "USD", { ms: 800, simulated: { low: 700, high: 900 } });
  expect(s.measure).toBe("ms");
  // the one that saves nothing in time has no bar; the bar is held to its whisker's top
  expect(s.rows.map((r) => r.name)).toEqual(["1. serial", "2. small", "All of them"]);
  expect(s.rows[0].value).toBe(600);
  expect(s.rows[0].share).toBe(0.3);
  expect(s.rows[2].all).toBe(true);
  expect(savingSaid(s, "USD")).toContain("1. serial");
  // an untimed run's savings are money; one bar alone has no "all"
  const money = savingRows([{ name: "1", savesCost: 2 }], 0, false, "USD", { cost: 2 });
  expect(money.measure).toBe("cost");
  expect(money.rows.length).toBe(1);
});

test("more at once: throughput that levels off is flat from its knee, one that keeps up rises, one width alone is narrow", async () => {
  const { saturationOf, saturationSaid } = await import("../src/ui/plots");
  const of = (pts: [number, number][]) => ({
    binMs: 1000,
    startMs: 0,
    wallMs: pts.length * 1000,
    rate: pts.map(([x, n], i) => ({ tMs: i * 1000, ok: n, miss: 0, client: 0, server: 0, meanInFlight: x })),
  });
  const xs = Array.from({ length: 16 }, (_, i) => i + 1);
  const flat = saturationOf(of(xs.map((x) => [x, 100 * Math.min(x, 8)])) as never, false);
  expect(flat.verdict).toBe("flat");
  expect(flat.knee).toBe(8);
  expect(flat.level).toBe(800);
  expect(saturationSaid(flat)).toContain("8");
  expect(saturationOf(of(xs.map((x) => [x, 100 * x])) as never, false).verdict).toBe("rises");
  expect(saturationOf(of(xs.map((x) => [4 + (x % 2) * 0.5, 100])) as never, false).verdict).toBe("narrow");
  // too few slices: no verdict; a run without in flight: no points
  expect(saturationOf(of([[1, 1], [2, 2]]) as never, false).verdict).toBe(null);
  expect(saturationOf(of(xs.map(() => [0, 5])) as never, false).points.length).toBe(0);
});

test("more at once: where the store throttled is said and ringed, and the axis names whole numbers at once", async () => {
  const { saturationOf, saturationSaid, saturationLegend, atOnceTicks } = await import("../src/ui/plots");
  const rate = Array.from({ length: 12 }, (_, i) => ({ tMs: i * 1000, ok: 100, miss: 0, client: 0, server: i >= 8 ? 5 : 0, throttled: i >= 8 ? 5 : 0, meanInFlight: i + 1 }));
  const s = saturationOf({ binMs: 1000, startMs: 0, wallMs: 12000, rate } as never, false);
  expect(s.points.filter((q) => q.throttled > 0).length).toBe(4);
  // the store pushed back from 9 at once: 20 throttled
  expect(saturationSaid(s)).toContain("throttled 20 from about 9 at once");
  expect(saturationLegend(s).length).toBe(3);
  expect(saturationLegend(saturationOf({ binMs: 1000, startMs: 0, wallMs: 12000, rate: rate.map((b) => ({ ...b, throttled: 0 })) } as never, false)).length).toBe(2);
  // every whole number up to five, then fewer: 0 and a top no more
  expect(atOnceTicks(3.2)).toEqual([0, 1, 2, 3]);
  expect(atOnceTicks(12.4)).toEqual([0, 5, 10]);
  expect(atOnceTicks(8)).toEqual([0, 2, 4, 6, 8]);
});

test("which prefixes were slow or failed: the slowest cell, then the failures and throttles by the prefix most had", async () => {
  const { prefixLatencySaid, prefixLatencyLegend, prefixLatencyScale } = await import("../src/ui/plots");
  const p = {
    binMs: 100,
    startMs: 0,
    rate: [0, 1, 2].map((i) => ({ tMs: i * 100 })),
    prefixes: [{ prefix: "db/wal/" }, { prefix: "db/sst/" }],
    heat: [
      { prefix: 0, bin: 0, n: 5, p95Ms: 12, failed: 0, throttled: 0 },
      { prefix: 0, bin: 1, n: 9, p95Ms: 340, failed: 6, throttled: 6 },
      { prefix: 1, bin: 1, n: 4, p95Ms: 20, failed: 2, throttled: 0 },
      // a cell of one request, slower still: not the one named while cells of three or more are there
      { prefix: 1, bin: 2, n: 1, p95Ms: 900, failed: 0, throttled: 0 },
    ],
  } as never;
  const said = prefixLatencySaid(p);
  expect(said).toContain(nb("Slowest under db/wal/ at +100 ms (p95 340 ms)"));
  expect(said).toContain("8 failed, 75% of them under db/wal/");
  expect(said).toContain("the store throttled 6");
  // its ramp a decade at least, as logs; its legend the ramp's ends and both rings
  expect(prefixLatencyScale(p)[1] - prefixLatencyScale(p)[0]).toBeGreaterThanOrEqual(1);
  expect(prefixLatencyLegend(p).length).toBe(4);
  // a run whose cells say nothing of what they met (a shared page's): nothing said, nothing drawn
  expect(prefixLatencySaid({ ...(p as object), heat: [{ prefix: 0, bin: 0, n: 5 }] } as never)).toBe("");
});

test("a chart of size buckets names as many as its width has room for, never two run together", async () => {
  const { bucketTicks, BUCKET_ROOM } = await import("../src/ui/plots");
  expect(bucketTicks(9, 9 * BUCKET_ROOM)).toEqual([0, 1, 2, 3, 4, 5, 6, 7, 8]);
  // half the room: every other one
  expect(bucketTicks(9, 4.5 * BUCKET_ROOM)).toEqual([0, 2, 4, 6, 8]);
  expect(bucketTicks(9, 3 * BUCKET_ROOM)).toEqual([0, 3, 6]);
});

test("a sampled scatter rings its slowest; a scatter of every request rings none", async () => {
  const { slowestOf, SLOWEST } = await import("../src/ui/plots");
  const samples = Array.from({ length: 1000 }, (_, i) => ({ id: i, ms: i }));
  const rate = [{ ok: 5000, miss: 0, client: 0, server: 0 }];
  const ringed = slowestOf({ samples, rate } as never)!;
  expect(ringed.size).toBe(SLOWEST);
  expect(ringed.has(999)).toBe(true);
  expect(ringed.has(0)).toBe(false);
  expect(slowestOf({ samples, rate: [{ ok: 1000, miss: 0, client: 0, server: 0 }] } as never)).toBe(null);
});

test("two runs' times are each run's own, start to exit, as its head says it; one run again, both from the first request, and said so", async () => {
  const { figuresSaid } = await import("../src/ui/runview");
  const c = { requests: [185, 165] as [number, number], wallMs: [3920, 2900] as [number, number] };
  expect(figuresSaid({ ...c, programMs: [4210, 3220] })).toBe("185 → 165 requests, 4.21 s → 3.22 s".replace(/ s\b/g, "\u00a0s"));
  // a run sonde did not start has the one length
  expect(figuresSaid(c)).toContain("3.92");
  const again = figuresSaid({ ...c, programMs: [4210, 3220], againMs: 3000 });
  expect(again).toContain("2.90");
  expect(again).toContain("from the first request");
  expect(again.includes("4.21")).toBe(false);
});

test("what floats is of the system's material: glass alone from macOS 26, a blur under a thin fill before it, solid elsewhere", async () => {
  const alpha = (c?: string | null) => (c ? parseInt(c.slice(7, 9), 16) / 255 : 0);
  for (const colorScheme of ["light", "dark"] as const) {
    // macOS 26: nothing painted over the glass, and a tint the material shows through, in the appearance's own colour
    const now = materialOf("macos", "26.1", colorScheme);
    expect(now.fill).toBe("bg-transparent");
    expect(now.style.glassEffect).toBe("regular");
    const tint = await open("./fixtures/material.tsx", { ...desktop, colorScheme });
    const drawn = tint.viewStyle("id:tint")!.backgroundColor!;
    expect(alpha(drawn) > 0.5 && alpha(drawn) <= 0.8).toBe(true);
    expect(parseInt(drawn.slice(1, 3), 16) > 128).toBe(colorScheme === "light");
    tint.dispose();
    // before it no glass is drawn: a blur, and a fill it shows through; elsewhere neither
    const before = materialOf("macos", "15.4", colorScheme);
    expect(before.style.glassEffect).toBe(undefined);
    expect(!!before.style.backdropFilter).toBe(true);
    for (const os of ["linux", "windows"]) expect(materialOf(os, "11", colorScheme)).toEqual({ fill: "bg-popover", style: {} });

    // as drawn (headless is a macOS before 26): the palette, with its hairline
    const app = await open("../App.tsx", { ...desktop, width: 960, colorScheme });
    await openExample(app);
    await app.waitFor("id:run-summary", { timeout: 10000 });
    await app.keyboard.press("mod+k");
    await app.waitFor("id:palette-dialog");
    const palette = app.viewStyle("id:palette-dialog")!;
    expect(alpha(palette.backgroundColor) > 0.5 && alpha(palette.backgroundColor) <= 0.8).toBe(true);
    expect((palette.borderWidths ?? []).every((w) => w > 0)).toBe(true);
    expect((palette.borderWidths ?? []).length).toBe(4);
    await app.keyboard.press("escape");
    await app.waitFor("id:palette-dialog", { state: "gone" });
    // a side panel, tall and full of content, is solid
    await app.press("text:manifest 3 written");
    await app.waitFor("id:operation-detail");
    expect(alpha(app.viewStyle("role:dialog[Operation]")?.backgroundColor)).toBe(1);
    app.dispose();
  }
});
