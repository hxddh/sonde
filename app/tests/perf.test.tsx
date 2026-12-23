// Performance: 100 000 rows in the object table, scrolled end to end; a run of 100 000 operations, opened and scrolled;
// startup to the first screen, and a still Time pane's work over ten seconds.
// Not part of the regular suites: `bash scripts/ui-tests.sh perf` (it writes the large run, tests/fixtures/big.py,
// into the test's runs folder). The numbers are recorded in docs/dev/performance.md; the work each scroll does is
// held to them.

import { expect, test } from "nsh/test";
import { openDemo, desktop, place, open } from "./helpers";

test("100 000 rows: load and scroll", async () => {
  const app = await open("../App.tsx", { ...desktop, width: 960, height: 640 });
  await place(app, "endpoints");
  await openDemo(app);
  await app.waitFor("text:Demo (built-in)", { timeout: 10000 });
  await place(app, "browse");
  // the large one, from the sidebar's buckets once they are listed
  await app.waitFor("id:bucket-demo-large", { timeout: 10000 });
  await app.press("id:bucket-demo-large");
  await app.waitFor("text:1 item", { timeout: 10000 });
  await app.keyboard.press("mod+shift+f");
  const loadStart = Date.now();
  await app.press("id:load-all");
  await app.waitFor("text:100,000 items", { timeout: 240000 });
  const loadMs = Date.now() - loadStart;
  const scrollStart = Date.now();
  // the work the scroll does, counted (the same on every machine, where its time is not): a virtual table lays out
  // and measures the rows coming into view, never the 100 000
  const before = app.workCounts();
  // 10 points per frame: 5 000 points is 500 frames (~310 rows of 16 points)
  await app.scroll("id:objects", 5000);
  const scrollMs = Date.now() - scrollStart;
  const back = Date.now();
  await app.scroll("id:objects", -5000);
  const backMs = Date.now() - back;
  const after = app.workCounts();
  const work = { commits: after.commits - before.commits, mountItems: after.mountItems - before.mountItems, layouts: after.layouts - before.layouts, textMeasures: after.textMeasures - before.textMeasures };
  console.log(`PERF load100k_ms=${loadMs} scroll500frames_ms=${scrollMs} frames_per_s=${(500 / (scrollMs / 1000)).toFixed(1)} back500frames_ms=${backMs} commits=${work.commits} mount_items=${work.mountItems} layouts=${work.layouts} text_measures=${work.textMeasures}`);
  expect(app.shows("text:100,000 items")).toBe(true);
  // held a quarter above 35.1.0's (the same every run: 1,332 commits, 17,632 mount items, 11,264 layouts, 898 texts
  // measured), so a scroll that starts laying out or measuring more fails here, whatever the machine's speed
  expect(work.commits).toBeLessThanOrEqual(1_665);
  expect(work.mountItems).toBeLessThanOrEqual(22_040);
  expect(work.layouts).toBeLessThanOrEqual(14_080);
  expect(work.textMeasures).toBeLessThanOrEqual(1_120);
}, 300_000);

test("a run of 100 000 operations: its first rows, then scrolled through its pages", async () => {
  const app = await open("../App.tsx", desktop);
  // (a run is listed once there is an endpoint: before, the welcome)
  await place(app, "endpoints");
  await openDemo(app);
  await app.waitFor("text:Demo (built-in)", { timeout: 10000 });
  await place(app, "runs");
  await app.waitFor("id:run-0", { timeout: 10000 });
  const openStart = Date.now();
  await app.press("id:run-0");
  // its first rows: the view read (off the interface's thread) and its first page drawn
  await app.waitFor("id:operations >> text:/f-000000\\.parquet/", { timeout: 240000 });
  const openMs = Date.now() - openStart;
  // a press on a row answers within a frame or two: the inspector shows the operation
  const pressStart = Date.now();
  await app.press("id:operations >> text:/f-000001\\.parquet/");
  await app.waitFor("id:inspector", { timeout: 10000 });
  const pressMs = Date.now() - pressStart;
  // (scrolled beside the inspector, the window the figures below were measured in. Escape was pressed here to no
  // effect until 42.0 gave it the inspector to close: the table, wider, then showed more texts, 1,568 against 547)
  expect(app.shows("id:inspector")).toBe(true);
  const before = app.workCounts();
  const scrollStart = Date.now();
  // 1 500 frames of 10 points: 500 rows of 30, past the first page's margin, so pages arrive while it scrolls
  await app.scroll("id:operations", 15000);
  const scrollMs = Date.now() - scrollStart;
  const back = Date.now();
  await app.scroll("id:operations", -15000);
  const backMs = Date.now() - back;
  const after = app.workCounts();
  const work = { commits: after.commits - before.commits, mountItems: after.mountItems - before.mountItems, layouts: after.layouts - before.layouts, textMeasures: after.textMeasures - before.textMeasures };
  console.log(`PERF run100k_open_ms=${openMs} run100k_press_ms=${pressMs} run_scroll1500frames_ms=${scrollMs} run_frames_per_s=${(1500 / (scrollMs / 1000)).toFixed(1)} run_back1500frames_ms=${backMs} run_commits=${work.commits} run_mount_items=${work.mountItems} run_layouts=${work.layouts} run_text_measures=${work.textMeasures}`);
  expect(app.shows("id:operations >> text:/f-000000\\.parquet/")).toBe(true);
  // a quarter over what 37.0 measured (4,990 commits, 67,861 mount items, 40,880 layouts, 533 texts measured)
  expect(work.commits).toBeLessThanOrEqual(6_240);
  expect(work.mountItems).toBeLessThanOrEqual(84_830);
  expect(work.layouts).toBeLessThanOrEqual(51_100);
  expect(work.textMeasures).toBeLessThanOrEqual(670);
}, 600_000);

test("startup to the first screen, and idle on a run's Time pane", async () => {
  // from asking for the app to its first screen drawn (the runtime started, the app's code run, the first frame)
  const start = Date.now();
  const app = await open("../App.tsx", desktop);
  await app.waitFor("id:sidebar", { timeout: 60000 });
  const startupMs = Date.now() - start;
  await place(app, "endpoints");
  await openDemo(app);
  await app.waitFor("text:Demo (built-in)", { timeout: 10000 });
  await place(app, "runs");
  await app.waitFor("id:run-0", { timeout: 10000 });
  await app.press("id:run-0");
  await app.waitFor("id:run-pane-mode-time", { timeout: 240000 });
  await app.press("id:run-pane-mode-time");
  await app.waitFor("id:board-groups", { timeout: 60000 });
  // its charts drawn and the pointer still: then ten seconds of nothing asked
  await app.wait(2000);
  const before = app.workCounts();
  await app.wait(10000);
  const after = app.workCounts();
  const idle = { ops: after.ops - before.ops, commits: after.commits - before.commits, layouts: after.layouts - before.layouts, textMeasures: after.textMeasures - before.textMeasures };
  console.log(`PERF startup_ms=${startupMs} idle10s_ops=${idle.ops} idle10s_commits=${idle.commits} idle10s_layouts=${idle.layouts} idle10s_text_measures=${idle.textMeasures}`);
  // a still window does no work: nothing ticks, polls or animates while nobody looks (38.0: none of any kind)
  expect(idle).toEqual({ ops: 0, commits: 0, layouts: 0, textMeasures: 0 });
}, 600_000);
