// The key path of each screen, in the desktop form, on the built-in demo.

import { expect, test } from "nsh/test";
import { openDemo, openExample, desktop, place, withDemo, open } from "./helpers";

test("a run's request in the inspector: details, copy as curl without a signature", async () => {
  const app = await open("../App.tsx", desktop);
  await openExample(app);
  await app.waitFor("id:run-summary", { timeout: 10000 });
  await app.press("text:manifest 3 written");
  await app.waitFor("id:operation-detail");
  await app.press("id:op-request-0");
  await app.waitFor("id:record-detail");
  expect(app.shows("text:x-amz-request-id")).toBe(true);
  await app.press("id:copy-curl");
  await app.waitUntil(() => (app.clipboard() ?? "").includes("UNSIGNED"));
  expect(app.clipboard()).not.toContain("Signature=");
  await app.press("id:copy-cli");
  // (its own line: a comment may come before it; aws.exe where the shell is PowerShell)
  await app.waitUntil(() => /(^|\n)aws(\.exe)? s3api /.test(app.clipboard() ?? ""));
  // sonde's own requests are no list of their own: Activity is its jobs and its changes, a panel from the View
  // menu, ⌘⇧A or the palette (the toolbar has no button for it while nothing is at work)
  expect(app.shows("id:activity-open")).toBe(false);
  await app.keyboard.press("mod+shift+a");
  await app.waitFor("id:activity");
  expect(app.shows("id:activity-tab-requests")).toBe(false);
});

test("multipart: scan, lifecycle verdict, the guard confirms a few plainly", async () => {
  const app = await withDemo("demo");
  // what is known of the bucket, found out as its objects open, is said in its sections' titles: a warn dot while
  // any upload is stale
  await app.waitFor("id:store-section-multipart >> text:/^Incomplete uploads · \\d+$/", { timeout: 15000 });
  expect(app.shows("label:/^Incomplete uploads · \\d+, 2 older than 7 days/")).toBe(true);
  await place(app, "multipart");
  await app.waitFor("id:lifecycle-verdict", { timeout: 10000 });
  // the figure is the count, said once; its line says how much they hold and how many are old
  expect(app.shows("text:/2 older than 7 days/")).toBe(true);
  expect(app.shows("text:/incomplete uploads$/")).toBe(false);
  expect(app.shows("text:Missing")).toBe(true);
  await app.press("id:plan-abort");
  await app.waitFor("id:confirm-dialog");
  // two uploads: a plain confirm (the count is typed only above 100)
  expect(app.shows("id:confirm-input")).toBe(false);
  expect(app.enabled("id:confirm-run")).toBe(true);
  await app.press("id:confirm-cancel");
  await app.waitFor("id:confirm-dialog", { state: "gone" });
});

test("a dialog's foot: Cancel then the commit; on Windows the commit first, as its own dialogs", async () => {
  for (const platform of ["macos", "windows"] as const) {
    const app = await withDemo("demo", { ...desktop, platform });
    await place(app, "multipart");
    await app.press("id:plan-abort");
    await app.waitFor("id:confirm-dialog");
    const texts = app.texts();
    // (the dialog's title says it too: the button is the last)
    const commit = texts.findLastIndex((x) => /^Abort \d+ uploads?$/.test(x));
    expect(commit).toBeGreaterThan(-1);
    if (platform === "windows") expect(texts.lastIndexOf("Cancel")).toBeGreaterThan(commit);
    else expect(texts.lastIndexOf("Cancel")).toBeLessThan(commit);
    app.dispose();
  }
});

test("versions open from the object: a deleted key's, found by its name", async () => {
  const app = await withDemo("demo");
  // Buckets' sections are the objects, size and incomplete uploads: versions are an object's
  expect(app.shows("id:store-section-versions")).toBe(false);
  expect(app.shows("id:store-section-probes")).toBe(false);
  await app.waitFor("text:README.md", { timeout: 10000 });
  // a key deleted lists nowhere: the filter that finds none offers its versions by name
  await app.type("id:listing-filter", "config/app.yaml");
  await app.waitFor("id:versions-of", { timeout: 5000 });
  await app.press("id:versions-of");
  await app.waitFor("id:timeline", { timeout: 10000 });
  expect(app.shows("text:The key reads as deleted")).toBe(true);
  expect(app.count("text:Delete marker")).toBeGreaterThanOrEqual(1);
  expect(app.shows("text:On")).toBe(true);
});

test("Buckets' sections answer ⌥⌘1–3, but not while typing (Windows reports AltGr, which types, as Ctrl+Alt)", async () => {
  const app = await withDemo("demo");
  await app.type("id:listing-filter", "a");
  await app.keyboard.press("mod+alt+2");
  expect(app.shows("id:screen-browse")).toBe(true);
  expect(app.shows("id:screen-capacity")).toBe(false);
  // (Return leaves the field)
  await app.submit("id:listing-filter");
  await app.keyboard.press("mod+alt+2");
  await app.waitFor("id:screen-capacity", { timeout: 5000 });
});

test("capacity: why the bucket is this big", async () => {
  const app = await withDemo("demo");
  await place(app, "capacity");
  await app.waitFor("id:du-findings", { timeout: 15000 });
  expect(app.texts().some((t) => t.startsWith("Incomplete multipart uploads"))).toBe(true);
  expect(app.shows("id:du-stack")).toBe(true);
});

test("endpoints: adding never replaces one; a name in another script gets an id of its own", async () => {
  const app = await withDemo();
  await place(app, "endpoints");
  for (const [name, port] of [["Prod", 9001], ["Prod", 9002], ["生产", 9003], ["测试", 9004]] as const) {
    await app.press("id:add-endpoint");
    await app.waitFor("id:ep-name");
    await app.type("id:ep-name", name);
    await app.type("id:ep-url", `http://127.0.0.1:${port}`);
    await app.press("id:ep-save");
    // the form goes once the endpoint is saved: the next is added after it has
    await app.waitUntil(() => !app.shows("id:ep-save"), { timeout: 10000 });
    await app.waitFor("id:add-endpoint");
  }
  // its id is made from its name, never asked for: the second Prod beside the first, the Chinese names apart
  expect(app.shows("id:ep-id")).toBe(false);
  for (const id of ["prod", "prod-2", "endpoint", "endpoint-2"]) await app.waitFor(`id:endpoint-${id}`);
  expect(app.shows("text:/^http:\\/\\/127\\.0\\.0\\.1:9001 /")).toBe(true);
  expect(app.shows("text:/^http:\\/\\/127\\.0\\.0\\.1:9002 /")).toBe(true);
});

test("browse: an object's detail is one list of its own, never the one chosen before", async () => {
  const app = await withDemo("demo");
  await app.waitFor("text:README.md", { timeout: 10000 });
  await app.press("text:README.md");
  await app.waitFor("text:s3://demo/README.md", { timeout: 10000 });
  // one list, the response headers its one section that opens; a presigned URL is copied from ⋯
  await app.waitFor("text:ETag", { timeout: 10000 });
  expect(app.shows("text:Response headers")).toBe(true);
  // what it lacks is said: no checksum stored, no encryption reported
  expect(app.shows("text:none stored")).toBe(true);
  expect(app.shows("text:none reported")).toBe(true);
  expect(app.shows("text:Presigned URL")).toBe(false);
  await app.press("id:object-more");
  await app.chooseMenuItem("Copy presigned URL");
  await app.waitUntil(() => /README\.md\?X-Amz-/.test(app.clipboard() ?? ""), { timeout: 10000 });
  // how it lists, from the bucket's ⋯
  await app.press("id:bucket-more");
  await app.chooseMenuItem("Flat listing");
  await app.waitFor("text:images/logo.png", { timeout: 10000 });
  await app.press("text:images/logo.png");
  await app.waitFor("text:s3://demo/images/logo.png", { timeout: 10000 });
  await app.waitFor("text:ETag", { timeout: 10000 });
  expect(app.shows("text:s3://demo/README.md")).toBe(false);
  // the filter is one mode: a key no row matches offers every key under the prefix searched
  await app.type("id:listing-filter", "no-such-key");
  await app.waitFor("id:search", { timeout: 5000 });
  await app.press("id:search");
  await app.waitFor("id:search-hits", { timeout: 10000 });
  await app.press("id:search-close");
  await app.clear("id:listing-filter");
  // Refresh lists the same place again
  await app.press("id:listing-refresh");
  await app.waitFor("text:images/logo.png", { timeout: 10000 });
});

test("errors are readable: what went wrong, said whole", async () => {
  const app = await withDemo();
  await place(app, "endpoints");
  await app.press("id:add-endpoint");
  await app.type("id:ep-name", "Broken");
  await app.type("id:ep-url", "http://127.0.0.1:9");
  await app.press("id:ep-save");
  await app.waitFor("id:endpoint-broken");
  // (tested as it is saved: 39.0)
  await app.waitFor("id:test-result", { timeout: 15000 });
  expect(app.shows("text:Not reachable")).toBe(true);
  // the error itself, not a way to a list of sonde's own requests
  expect(app.shows("id:record-detail")).toBe(false);
  expect(app.texts().some((x) => /connect|refused|error/i.test(x))).toBe(true);
});

test("settings: no read-only switch; a confirmed abort, the audit log", async () => {
  const app = await withDemo("demo");
  await place(app, "settings");
  // what a recorded program may do is the project's (sonde.toml), not a setting
  expect(app.shows("id:record-policy")).toBe(false);
  expect(app.shows("id:read-only")).toBe(false);
  expect(app.shows("id:toolbar-lock")).toBe(false);
  await place(app, "multipart");
  await app.waitFor("id:lifecycle-verdict", { timeout: 10000 });
  // one age for what is old: the rule takes what Abort takes, no number of its own beside it
  expect(app.shows("label:Days")).toBe(false);
  expect(app.shows("label:Abort uploads older than 7 days…")).toBe(true);
  await app.press("id:plan-abort");
  await app.waitFor("id:confirm-dialog");
  await app.press("id:confirm-run");
  await app.waitFor("text:/0 older than 7 days/", { timeout: 10000 });
  await place(app, "audit");
  await app.waitFor("text:Abort uploads · demo/demo");
  await app.press("id:activity-close");
});

test("appearance: the theme and the language; contrast is the system's", async () => {
  const app = await withDemo();
  await place(app, "settings");
  await app.waitFor("id:theme");
  expect(app.shows("id:high-contrast")).toBe(false);
});

test("sonde:// links: a bucket's folder opens in the store; an unknown endpoint is said", async () => {
  const app = await withDemo();
  await place(app, "settings");
  await app.openWithUrl("sonde://bucket/demo/demo/reports");
  await app.waitFor("id:screen-browse");
  await app.waitFor("text:2026-q1.csv", { timeout: 10000 });
  await app.openWithUrl("sonde://bucket/nowhere/b");
  await app.waitFor("text:/nowhere/");
});

test("sonde:// links keep a stretch of time: a run opens on its Time pane over it", async () => {
  const app = await withDemo();
  await openExample(app);
  await app.waitFor("id:run-summary", { timeout: 10000 });
  const { api } = await import("../src/native");
  // (the example: 172 requests over 467 ms, slices enough for a stretch of 200 ms)
  const example = api.runs.list().find((s) => (s.command ?? "").includes("gen-slatedb"));
  expect(!!example).toBe(true);
  const name = example!.path.split(/[\\/]/).pop()!;
  await app.openWithUrl(`sonde://run/${encodeURIComponent(name)}?range=0-200`);
  await app.waitFor("id:time-pane", { timeout: 10000 });
  // the stretch is the run's one selection of time: its chip says it, and offers the whole run back
  await app.waitFor("id:clear-filter", { timeout: 5000 });
  // the stretch is the pane's selection: a chart not drawn over time is reckoned again from the
  // requests that started in it, and says so
  const held = await api.runs.stretch(example!.path, 0, 200);
  expect(held.summary.requests).toBeGreaterThan(0);
  expect(held.summary.requests).toBeLessThan(172);
  const reckoned = "text:/ · in \\+.* – \\+200\u00a0ms$/";
  for (let i = 0; i < 20 && !app.shows(reckoned); i++) await app.scroll("id:time-pane", 300);
  await app.waitFor(reckoned, { timeout: 5000 });
});

test("language: Chinese strings", async () => {
  const app = await withDemo();
  await place(app, "settings");
  await app.press("label:Language");
  await app.press("text:中文");
  await app.waitFor("text:通用");
  // what sonde says about a run is said in Chinese too
  await openExample(app, true);
  await app.waitFor("text:查找最新的 WAL：探测了编号 1–128", { timeout: 10000 });
  await app.press("text:写入 manifest 3");
  await app.waitFor("id:operation-detail");
  expect(app.shows("text:/条件创建 \\(If-None-Match: \\*\\)/")).toBe(true);
  await app.press("id:inspector-close");
  await app.press("label:语言");
  await app.press("text:English");
  await app.waitFor("text:General");
});

test("reduced motion: the objects and the section row are there at once, still", async () => {
  const app = await withDemo("demo", { ...desktop, reducedMotion: true });
  await app.waitFor("text:README.md", { timeout: 10000 });
  expect(app.shows("id:store-section-multipart")).toBe(true);
  expect(app.shows("id:store-section-capacity")).toBe(true);
});

test("a number typed in Settings is saved a moment after the last key, silently", async () => {
  const app = await open("../App.tsx", { ...desktop, clock: {} });
  const { api } = await import("../src/native");
  const price = () => api.settings().prices["default-per-gib-month"];
  await place(app, "settings");
  await app.waitFor("id:price");
  await app.clear("id:price");
  await app.type("id:price", "0.02");
  // the clock stands still: nothing saved yet, however long the test takes
  await app.clock!.runFor(400);
  expect(price()).not.toBe(0.02);
  // 0.7 s after the last key it is saved, as a system's settings apply: no toast says so
  await app.clock!.runFor(400);
  await app.waitUntil(() => price() === 0.02);
  expect(app.shows("text:Settings saved")).toBe(false);
});

// --- what failed, said: the engine's answers stood in for (open's `modules`), so no store has to fail for it

const NATIVE = "sonde/native";
const bucketNamed = (name: string) => ({ name, created: null, region: null });

test("a listing that fails says why in the one error state, with a way to try again", async () => {
  // a bucket the store does not have: its listing is the store's own refusal
  const app = await open("../App.tsx", { ...desktop, modules: { [NATIVE]: { "Sonde.buckets": async () => [bucketNamed("gone")] } } });
  await place(app, "endpoints");
  await openDemo(app);
  await app.waitFor("text:Demo (built-in)", { timeout: 10000 });
  await place(app, "browse");
  await app.waitFor("id:bucket-gone", { timeout: 10000 });
  await app.waitFor("id:listing-error", { timeout: 10000 });
  expect(app.shows("text:Could not load this")).toBe(true);
  expect(app.shows("text:/NoSuchBucket/")).toBe(true);
  // never the words of an empty folder for a failure
  expect(app.shows("id:listing-loading")).toBe(false);
  // again: asked again, and (the bucket still gone) said again
  await app.press("text:Try again");
  await app.waitFor("id:listing-error", { timeout: 10000 });
});

test("a store that is gone: the buckets say why and come back with it; the endpoint's test says it is not reachable", async () => {
  let up = false;
  const app = await open("../App.tsx", {
    ...desktop,
    modules: {
      [NATIVE]: {
        "Sonde.buckets": async () => {
          if (!up) throw new Error(JSON.stringify({ kind: "transport", message: "connection refused: nothing listens at 127.0.0.1:9" }));
          return [bucketNamed("demo")];
        },
        "Sonde.testEndpoint": async (id: string) => ({ endpoint: id, ok: false, latencyMs: 0, credentialsSource: null, bucketCount: null, owner: null, identity: null, identityNote: null, error: { kind: "transport", message: "connection refused: nothing listens at 127.0.0.1:9", recordId: null }, server: null }),
      },
    },
  });
  await place(app, "endpoints");
  await openDemo(app);
  await app.waitFor("text:Demo (built-in)", { timeout: 10000 });
  // the endpoint, tested: not reachable, and why
  await app.press("id:endpoint-more-demo");
  await app.chooseMenuItem("Test connection");
  await app.waitFor("id:test-result");
  expect(app.shows("text:Not reachable")).toBe(true);
  expect(app.shows("text:/connection refused/")).toBe(true);
  await app.window("settings").pressClose();
  // its buckets: that they could not be listed, in the sidebar; why and what to do next in the place itself, never
  // "Choose a bucket" beside a transport's words (39.0)
  if (!app.shows("id:nav-store")) await app.keyboard.press("mod+b");
  await app.press("id:nav-store");
  await app.waitFor("id:buckets-error", { timeout: 10000 });
  await app.waitFor("id:buckets-failed", { timeout: 10000 });
  expect(app.shows("id:buckets-failed >> text:/nothing answered at http/")).toBe(true);
  expect(app.shows("id:buckets-failed >> text:/connection refused/")).toBe(true);
  expect(app.shows("id:store-section")).toBe(false);
  expect(app.shows("id:bucket-demo")).toBe(false);
  // the store is back: asked again, the buckets are there
  up = true;
  await app.press("id:buckets-refresh");
  await app.waitFor("id:bucket-demo", { timeout: 10000 });
  await app.waitFor("id:buckets-error", { state: "gone" });
  await app.waitFor("id:buckets-failed", { state: "gone" });
  expect(app.shows("id:store-section-browse")).toBe(true);
});

test("39: keys that may not list buckets: said as such, and a bucket named by a link still opens", async () => {
  const app = await open("../App.tsx", {
    ...desktop,
    modules: {
      [NATIVE]: {
        "Sonde.buckets": async () => {
          throw new Error(JSON.stringify({ kind: "s3", message: "Access Denied", code: "AccessDenied", status: 403 }));
        },
      },
    },
  });
  await place(app, "endpoints");
  await openDemo(app);
  await app.waitFor("text:Demo (built-in)", { timeout: 10000 });
  await app.window("settings").pressClose();
  if (!app.shows("id:nav-store")) await app.keyboard.press("mod+b");
  await app.press("id:nav-store");
  // no bucket chosen: the place says why, its own words (not "Refused the credentials", no test to run again)
  await app.waitFor("id:buckets-failed", { timeout: 10000 });
  expect(app.shows("id:buckets-failed >> text:/Not allowed to list buckets/")).toBe(true);
  expect(app.shows("id:buckets-failed >> text:/sonde:\\/\\/bucket\\/demo\\//")).toBe(true);
  expect(app.shows("text:/Refused the credentials/")).toBe(false);
  expect(app.shows("text:/test it again/")).toBe(false);
  // a bucket named by a link: its objects, the listing's failure said in the sidebar only
  await app.openWithUrl("sonde://bucket/demo/demo/reports");
  await app.waitFor("id:screen-browse", { timeout: 10000 });
  await app.waitFor("text:2026-q1.csv", { timeout: 10000 });
  expect(app.shows("id:buckets-failed")).toBe(false);
  expect(app.shows("id:buckets-error")).toBe(true);
  expect(app.shows("text:Couldn't list buckets: Not allowed to list buckets")).toBe(true);
});

test("39: an endpoint's test says what failed and its own next step: keys refused are not \"Not reachable\"; a new endpoint is tested as it is saved", async () => {
  const tested: string[] = [];
  const app = await open("../App.tsx", {
    ...desktop,
    modules: {
      [NATIVE]: {
        "Sonde.testEndpoint": async (id: string) => {
          tested.push(id);
          return { endpoint: id, ok: false, latencyMs: 12, credentialsSource: "profile badkey", bucketCount: null, owner: null, identity: null, identityNote: null, error: { kind: "http", status: 403, code: "InvalidAccessKeyId", message: "The AWS Access Key Id you provided does not exist in our records.", requestId: null, recordId: null }, server: null, failure: "keysRefused" };
        },
        // no AWS profile to import: no button for it
        "Sonde.importableProfiles": [],
      },
    },
  });
  await place(app, "endpoints");
  expect(app.shows("id:import-endpoints")).toBe(false);
  await app.press("id:add-endpoint");
  await app.waitFor("id:ep-name");
  await app.type("id:ep-name", "Bad key");
  await app.type("id:ep-url", "http://127.0.0.1:5999");
  await app.press("id:ep-save");
  // saved: tested at once, its result under its row
  await app.waitFor("id:endpoint-bad-key >> id:test-result", { timeout: 10000 });
  expect(tested).toContain("bad-key");
  expect(app.shows("id:endpoint-bad-key >> text:Refused the credentials")).toBe(true);
  expect(app.shows("id:endpoint-bad-key >> text:Not reachable")).toBe(false);
  expect(app.shows("id:endpoint-bad-key >> text:/the store refused the keys sonde signed with \\(profile badkey\\)/")).toBe(true);
  // its ⋯ tests it again
  await app.press("id:endpoint-more-bad-key");
  expect((app.menu() ?? []).map((m) => m.label)).toContain("Test again");
  await app.closeMenu();
});

test("39: an endpoint saved twice says its newest test: an older test that ends later says nothing", async () => {
  let n = 0;
  const app = await open("../App.tsx", {
    ...desktop,
    modules: {
      [NATIVE]: {
        "Sonde.testEndpoint": async (id: string) => {
          const mine = ++n;
          // the first test (as the endpoint was first saved) ends after the second
          if (mine === 1) await new Promise((r) => setTimeout(r, 2000));
          return mine === 1
            ? { endpoint: id, ok: false, latencyMs: 0, credentialsSource: null, bucketCount: null, owner: null, identity: null, identityNote: null, error: { kind: "transport", message: "connection refused", recordId: null }, server: null, failure: "unreachable" }
            : { endpoint: id, ok: true, latencyMs: 12, credentialsSource: "env", bucketCount: 1, owner: null, identity: null, identityNote: null, error: null, server: null };
        },
        "Sonde.importableProfiles": [],
      },
    },
  });
  await place(app, "endpoints");
  await app.press("id:add-endpoint");
  await app.waitFor("id:ep-name");
  await app.type("id:ep-name", "Twice");
  await app.type("id:ep-url", "http://127.0.0.1:5998");
  await app.press("id:ep-save");
  // saved again, at once (the first test still running): the second's result stays
  await app.press("id:endpoint-more-twice");
  await app.chooseMenuItem("Edit");
  await app.waitFor("id:ep-save");
  await app.press("id:ep-save");
  await app.waitFor("id:endpoint-twice >> text:/Reachable in/", { timeout: 10000 });
  await app.wait(2500);
  expect(n).toBe(2);
  expect(app.shows("id:endpoint-twice >> text:/Reachable in/")).toBe(true);
  expect(app.shows("id:endpoint-twice >> text:Not reachable")).toBe(false);
});

test("39: a config.toml that does not load says why on the welcome, with Reload: never a first launch's look alone", async () => {
  const app = await open("../App.tsx", {
    ...desktop,
    modules: {
      [NATIVE]: {
        "Sonde.endpoints": [],
        "Sonde.configError": "config.toml: TOML parse error at line 3, column 15\n  |\n3 | credentials = { kind = \"env\" }\n  |               ^^^^^^^^^^^^^^^^\nmissing field `access_key`",
      },
    },
  });
  await app.waitFor("id:welcome", { timeout: 10000 });
  await app.waitFor("id:welcome >> id:config-error");
  expect(app.shows("id:welcome >> text:The configuration could not be read")).toBe(true);
  expect(app.shows("id:welcome >> id:config-reload")).toBe(true);
  expect(app.shows("id:welcome >> text:/missing field `access_key`/")).toBe(true);
});

test("39: the keyboard starts on the welcome's one way in", async () => {
  let started = 0;
  const app = await open("../App.tsx", {
    ...desktop,
    modules: {
      [NATIVE]: {
        "Sonde.endpoints": [],
        "Sonde.startDemo": () => {
          started++;
          return new Promise(() => {});
        },
      },
    },
  });
  await app.waitFor("id:welcome-demo", { timeout: 10000 });
  await app.wait(300);
  // Return presses what has the focus: the demo's Start, no Tab first
  await app.keyboard.press("enter");
  await app.waitUntil(() => started > 0, { timeout: 5000 });
});

test("39: an operation's outcome has its word for a screen reader: answered, not found, never an empty cell", async () => {
  const app = await open("../App.tsx", desktop);
  await openExample(app);
  await app.waitFor("id:operations", { timeout: 10000 });
  const labels: string[] = [];
  const walk = (n: { label?: string; children?: unknown[] } | null) => {
    if (!n) return;
    if (n.label) labels.push(n.label);
    for (const c of n.children ?? []) walk(c as never);
  };
  walk(app.accessibility("id:operations") as never);
  expect(labels).toContain("answered");
});

test("a run file that cannot be read says so, and why", async () => {
  const app = await open("../App.tsx", { ...desktop, modules: { [NATIVE]: { "Runs.view": async () => {
    throw new Error("line 3 is cut short: not a whole record");
  } } } });
  await openExample(app);
  await app.waitFor("id:run-pane", { timeout: 10000 });
  await app.waitFor("id:run-error", { timeout: 10000 });
  expect(app.shows("text:Could not load this")).toBe(true);
  expect(app.shows("text:/line 3 is cut short/")).toBe(true);
  // no figure of a run that was not read
  expect(app.shows("id:run-summary")).toBe(false);
});

// --- a run of any size: its operations come in pages, as the table scrolls, sorts and narrows

/** A run of `n` operations as the bridge would answer for it, whatever file is asked for (the
 * calls that answer at once are the bridge's own, so the run opened is a real one): the view
 * carries the totals and the first page only; a page is made when it is asked for, and every ask is kept. */
function bigRun(n: number) {
  const t0 = Date.parse("2026-11-07T00:00:00Z");
  const row = (i: number) => ({ index: i, shape: "request", format: null, title: `operation ${i}`, start: new Date(t0 + i * 10).toISOString(), end: new Date(t0 + i * 10 + 4).toISOString(), records: [i + 1], requests: 1 + (i % 7), bytesUp: 0, bytesDown: 128, outcome: { kind: "ok" }, notes: [] });
  const zeros = [0, 0];
  const signals = {
    timed: true, short: false, wallMs: n * 10, binMs: n * 5, bins: 2,
    rate: { value: 100, unit: "1/s", series: [100, 100], requests: n },
    errors: { value: 0, series: zeros, count: 0, counts: { client: 0, server: 0, transport: 0, injected: 0 }, client: zeros, server: zeros, transport: zeros, injected: zeros, retries: zeros, retriesTotal: 0 },
    latency: { value: 4, series: [4, 4], p50Ms: 4, p95Ms: 4, p99Ms: 4, p95: [4, 4], p99: [4, 4] },
    bytes: { value: 12800, series: [12800, 12800], upPerSec: 0, downPerSec: 12800, up: zeros, down: [12800, 12800], upBytes: 0, downBytes: n * 128 },
    inFlight: { value: 1, series: [1, 1], peak: 1, peakAtMs: 0 },
    firstByte: null, sizes: { request: [], response: [], throughput: [], mibPerSec: null }, statuses: [], cost: { amount: 0, currency: "USD", kinds: [] }, prefixes: [],
  };
  const profile = { wallMs: n * 10, waitingMs: n * 4, peakInFlight: 1, peakAtMs: 0, meanInFlight: 0.4, groups: [], binMs: n * 5, rate: [], inFlight: [], samples: [], cost: { writes: 0, reads: n, free: 0, amount: 0, currency: "USD" }, prices: { per1000Writes: 0, per1000Reads: 0, currency: "USD" }, prefixes: [], heat: [], flows: [] };
  const asked: { offset: number; limit: number; sort?: string; descending?: boolean; finding?: number }[] = [];
  // the order a query asks for: by time, or the busiest first (ties by index)
  const order = (q: { sort?: string; descending?: boolean; finding?: number }) => {
    const all = q.finding === 0 ? Array.from({ length: 300 }, (_, k) => k * 3) : Array.from({ length: n }, (_, i) => i);
    if (q.sort === "requests") all.sort((a, b) => ((a % 7) - (b % 7)) * (q.descending ? -1 : 1) || a - b);
    else if (q.descending) all.reverse();
    return all;
  };
  const modules = {
    "Runs.view": async (path: string) => ({
      path, header: { endpoint: "demo", url: "http://127.0.0.1:9000", region: "us-east-1", created: new Date(t0).toISOString(), command: "etl --all" },
      summary: { requests: n, errors: 0, misses: 0, refused: 0, seconds: n / 100, bytesUp: 0, bytesDown: n * 128, kinds: [{ kind: "GetObject", count: n, errors: 0, misses: 0, errorShare: 0, bytesUp: 0, bytesDown: n * 128, p50Ms: 4, p95Ms: 4, p99Ms: 4, maxMs: 4 }] },
      profile, signals, whatIf: null, injected: [], sharedNotes: [],
      operations: Array.from({ length: 500 }, (_, i) => row(i)), operationsTotal: n,
      span: { start: new Date(t0).toISOString(), end: new Date(t0 + n * 10).toISOString() }, families: { formats: {}, kinds: { request: n } },
      observations: [{ level: "info", text: "300 operations of every third", operations: Array.from({ length: 200 }, (_, k) => k * 3), operationsTotal: 300, firstStart: new Date(t0).toISOString() }],
    }),
    "Runs.episodes": async (_: string, q: { offset?: number; limit?: number; sort?: string; descending?: boolean; finding?: number }) => {
      const offset = q.offset ?? 0;
      const limit = Math.min(q.limit ?? 500, 5000);
      asked.push({ offset, limit, sort: q.sort, descending: q.descending, finding: q.finding });
      const all = order(q);
      return { total: all.length, offset, rows: all.slice(offset, offset + limit).map(row) };
    },
  };
  return { modules, asked };
}

test("a run of a hundred thousand operations opens on its totals and first page, and reads on in pages", async () => {
  const N = 100000;
  const big = bigRun(N);
  const began = Date.now();
  const app = await open("../App.tsx", { ...desktop, modules: { [NATIVE]: big.modules } });
  await openExample(app);
  // its totals at once, from the view: nothing waits for the operations to be whole
  await app.waitFor("id:run-summary", { timeout: 10000 });
  await app.waitFor("text:operation 0", { timeout: 10000 });
  expect(app.shows("label:/100,000 requests · 100,000 operations/")).toBe(true);
  // (opened and drawn well inside the budget; the window's own start is most of it here)
  expect(Date.now() - began).toBeLessThan(15000);
  // the first page came with the view: nothing past the table's start was asked for
  expect(big.asked.every((q) => q.offset === 0)).toBe(true);
  // down the table, past what is held: the rows there are asked for, a window of them, once
  await app.scroll("id:operations", 30 * 1700);
  await app.waitUntil(() => big.asked.some((q) => q.offset > 0), { timeout: 10000 });
  await app.waitFor("text:/^operation 17\\d\\d$/", { timeout: 10000 });
  expect(big.asked.every((q) => q.limit <= 5000)).toBe(true);
  expect(big.asked.length).toBeLessThan(6);
  // a finding narrows them where they are kept (as a sort does): its 300, though the view listed 200 of them
  await app.press("id:observation-0");
  await app.waitUntil(() => big.asked.some((q) => q.finding === 0), { timeout: 10000 });
  await app.waitFor("text:/^300 of 100,000 operations$/", { timeout: 10000 });
  // (scrolling a table row by row takes the headless window a while)
}, 120000);

test("a finding an engine's setting acts on shows the setting first: what, to what, where, to copy", async () => {
  const run = bigRun(50);
  const view = run.modules["Runs.view"];
  const finding = {
    level: "info", text: "slate/db/manifest/ was listed 30 times", phrases: [{ key: "obs.listed", args: { prefix: "slate/db/manifest/", n: "30" } }],
    operations: [0, 1], operationsTotal: 2, firstStart: "2026-11-07T00:00:00Z", sdk: "object_store 0.14",
    fixes: [{ sdk: "config", code: "// SlateDB DbReader polls the manifest every 100ms: raise manifest_poll_interval (10s is its default)\nlet options = DbReaderOptions { manifest_poll_interval: Duration::from_secs(10), ..Default::default() };", setting: { engine: "SlateDB DbReader", key: "manifest_poll_interval", value: "10s", where: "src/main.rs:4" } }],
  };
  const modules = { ...run.modules, "Runs.view": async (path: string) => ({ ...(await view(path)), observations: [finding] }) };
  const app = await open("../App.tsx", { ...desktop, modules: { [NATIVE]: modules } });
  await openExample(app);
  await app.waitFor("id:observation-0", { timeout: 10000 });
  await app.press("id:observation-0");
  await app.waitFor("id:fix-setting", { timeout: 10000 });
  expect(app.shows("id:fix-setting >> text:manifest_poll_interval")).toBe(true);
  expect(app.shows("id:fix-setting >> text:10s")).toBe(true);
  expect(app.shows("id:fix-setting >> text:src/main.rs:4")).toBe(true);
  expect(app.shows("id:fix-setting-copy")).toBe(true);
  // one fix: no SDK to choose
  expect(app.shows("id:fix-sdk")).toBe(false);
  // copied, and said so, as every copy is (40.0: silent)
  await app.press("id:fix-setting-copy");
  await app.waitFor("text:Copied", { timeout: 5000 });
});

test("a run's plan: a diagnosis a line with the time it saves, its other findings once chosen, its fix in the inspector for the program's own SDK", async () => {
  const run = bigRun(50);
  const view = run.modules["Runs.view"];
  const fixes = [
    { sdk: "python", code: "s3.get_object(Bucket=b, Key=k)  # python fix" },
    { sdk: "java", code: "s3.getObject(r -> r.bucket(b).key(k)); // java fix" },
    { sdk: "go", code: "client.GetObject(ctx, in) // go fix" },
  ];
  const head = { level: "warn", text: "HEAD before every GET", operations: [0, 1], operationsTotal: 2, firstStart: "2026-11-07T00:00:00Z", sdk: "aws-sdk-java/2.25", fixes, identity: "obs.headget|b/" };
  const member = { level: "info", text: "50 small objects read one by one", operations: [0, 1], operationsTotal: 2, identity: "obs.smallreads|b/" };
  const other = { level: "info", text: "a prefix listed again", operations: [2], operationsTotal: 1, identity: "obs.listed|b/" };
  const modules = {
    ...run.modules,
    "Runs.view": async (path: string) => ({
      ...(await view(path)),
      observations: [head, member, other],
      diagnoses: [
        { id: "dx-1", findings: [0, 1], identities: [head.identity, member.identity], savesMs: 680, saving: [{ key: "obs.savesWall", args: { time: "680 ms", wall: "1.13 s", pct: "60" } }], savingText: "≈680 ms of 1.13 s attributed (60%)", basis: "derived", simulated: { low: 400, high: 680, basis: "modelled" } },
        { id: "dx-2", findings: [2], identities: [other.identity] },
      ],
      time: { wallMs: 1130, ownMs: 300, waitingMs: 830, phrases: [], text: "time 1.13 s: your program's own 300 ms (27%) · S3 round trips 830 ms (50 requests, median 4 ms)" },
      limit: { kind: "roundTrips", share: 0.7, ms: 791, wallMs: 1130, phrases: [{ key: "limit.roundTrips", args: { pct: "70", n: "50", s: "s", median: "4 ms" } }], text: "limited by round trips one after another: 70% of the run's time in 50 requests, about one at a time (median 4 ms)" },
    }),
  };
  const app = await open("../App.tsx", { ...desktop, modules: { [NATIVE]: modules } });
  await openExample(app);
  await app.waitFor("id:observation-0", { timeout: 10000 });
  // what limits it, in a few words of the run's one time, round trips by how many were in flight on average (the
  // figures' "at once" is the most); its sentence and the time account whole, its tooltip
  expect(app.shows("id:run-limit")).toBe(true);
  expect(app.shows("text:/^Limited by round trips, [\\d.]+ in flight on average \\(70% of 1\\.13\\ss\\)$/")).toBe(true);
  expect(app.shows("label:/^Limited by round trips, .*Limited by round trips one after another: 70% of the run's time in 50 requests.*Time 1\\.13 s: your program's own/")).toBe(true);
  // two diagnoses, not three findings: each a line, the first with the time it saves
  expect(app.shows("id:observation-1")).toBe(true);
  expect(app.shows("id:observation-2")).toBe(false);
  expect(app.shows("id:observation-saving-0")).toBe(true);
  expect(app.shows("text:≈680\u00a0ms of 1.13\u00a0s attributed (60%)")).toBe(true);
  expect(app.shows("text:50 small objects read one by one")).toBe(false);
  // chosen: its other finding under it, its operations narrowed (the table's chip, the one place), its fix in the inspector
  await app.press("id:observation-0");
  await app.waitFor("id:inspector >> id:fix", { timeout: 10000 });
  expect(app.shows("id:diagnosis-also")).toBe(true);
  expect(app.shows("text:50 small objects read one by one")).toBe(true);
  // beside the time attributed, the run replayed without them: modelled, a range
  expect(app.shows("id:fix-replayed")).toBe(true);
  expect(app.shows("text:/^Replayed without them: the run in 450\u00a0ms–730\u00a0ms, not 1\\.13\u00a0s \\(modelled\\)$/")).toBe(true);
  expect(app.shows("id:clear-filter")).toBe(true);
  // the program's own SDK's fix alone, the others behind a small menu
  expect(app.shows("id:fix-code >> text:/java fix/")).toBe(true);
  expect(app.shows("text:/python fix/")).toBe(false);
  expect(app.shows("id:fix-sdk")).toBe(true);
  // no Apply where the app cannot make the change (not the demo's job): no second primary
  expect(app.shows("id:finding-apply")).toBe(false);
  // closed, the diagnosis is let go and the operations shown whole
  await app.press("id:inspector-close");
  await app.waitFor("id:inspector", { state: "gone", timeout: 5000 });
  expect(app.shows("id:clear-filter")).toBe(false);
});

test("a run's row says how many requests, then what sent them, before where they went", async () => {
  const run = (name: string, clients?: string[]) => ({ path: `/nowhere/${name}.sonde`, name, created: "2026-11-15T09:00:00Z", endpoint: "demo", command: `python ${name}.py`, requests: 100, live: false, clients });
  const app = await open("../App.tsx", { ...desktop, modules: { [NATIVE]: { "Runs.list": [run("load", ["boto3"]), run("lake", ["Lance", "boto3"]), run("plain")] } } });
  await place(app, "runs");
  await app.waitFor("id:run-list", { timeout: 10000 });
  // (one line cut at its end: the count first, never cut; what sent them and where give way first)
  expect(app.shows("id:run-0 >> text:100 requests · boto3 · demo")).toBe(true);
  expect(app.shows("id:run-1 >> text:100 requests · Lance, boto3 · demo")).toBe(true);
  // none known: how many and where they went
  expect(app.shows("id:run-2 >> text:100 requests · demo")).toBe(true);
});
