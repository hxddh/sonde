// Performance: 100 000 rows in the object table, scrolled end to end.
// Not part of the regular suites. From app/:
//   nsh test tests/perf.test.tsx --trace
// The numbers are recorded in docs/dev/performance.md; the work the scroll does is held to them.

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
