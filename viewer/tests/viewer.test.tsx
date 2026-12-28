// The shared-run viewer on a real delta-rs run (sample.json, from
// `sonde share`).

import { expect, open, test } from "nsh/test";

test("a shared run reads as in the app: operations and a request", async () => {
  const app = await open("../Demo.tsx", { width: 1280, height: 800, clock: {} });
  await app.waitFor("id:viewer");
  // the run's figures as the app shows them: one line, each figure's detail where the pointer rests
  expect(app.shows("id:run-summary")).toBe(true);
  expect(app.shows("label:/^Requests: 49, in 171\u00a0ms$/")).toBe(true);
  await app.press("text:/^commit 2/");
  await app.waitFor("id:operation-detail");
  // the note most of its writes share: in the operation's inspector, not under the table
  expect(app.shows("text:/conditional create \\(If-None-Match/")).toBe(true);
  await app.press("id:op-request-0");
  await app.waitFor("id:record-detail");
  expect(app.shows("text:x-amz-request-id")).toBe(true);
  // each operation placed in time by its own column: no separate timeline
  expect(app.shows("label:Timeline")).toBe(false);
});

test("a shared page has the app's Time pane: its charts, titles and sentences", async () => {
  const app = await open("../Demo.tsx", { width: 1280, height: 800, clock: {} });
  await app.waitFor("id:viewer");
  await app.press("id:run-pane-mode-time");
  await app.waitFor("id:time-pane");
  await app.waitFor("id:chart-timeline");
  expect(app.shows("text:When were requests sent?")).toBe(true);
  expect(app.shows("text:/^49 requests, the most at \\+\\d+\u00a0ms: \\d+ in [\\d.]+\u00a0ms$/")).toBe(true);
  // (44.0) the program's operations over its requests, in one time
  for (let i = 0; i < 20 && !app.shows("id:layers"); i++) await app.scroll("id:time-pane", 150);
  await app.waitFor("id:layers");
  // the board builds a chart as it comes into view
  for (let i = 0; i < 20 && !app.shows("id:latency-heat-chart"); i++) await app.scroll("id:time-pane", 300);
  await app.waitFor("id:latency-heat-chart");
});

// The page on its Time pane, and the way to a chart there: by the strip that jumps to its group, then the little that is
// left (scrolled from the top each time, passes over the whole board took 30 s, a test's whole time, on a slow macOS
// runner)
const onTime = async () => {
  const app = await open("../Demo.tsx", { width: 1280, height: 800, clock: {} });
  await app.waitFor("id:viewer");
  await app.press("id:run-pane-mode-time");
  await app.waitFor("id:time-pane");
  const chart = async (group: string, id: string) => {
    await app.press(`id:board-groups >> text:${group}`);
    for (let i = 0; i < 12 && !app.shows(id); i++) await app.scroll("id:time-pane", 300);
    await app.waitFor(id);
  };
  return { app, chart };
};

// (two tests, not one: three charts in one took all of its 30 s on a loaded macOS runner, 2026-12-24)
test("a shared page narrows its operations as the app does: a kind, from the Time pane", async () => {
  const { app, chart } = await onTime();
  // a kind pressed in the table by kind: the operations that sent one (34.5's page showed every operation)
  await chart("Latency", "id:by-operation");
  await app.press("id:by-operation >> text:PutObject");
  await app.waitFor("id:operations");
  await app.waitFor("text:PutObject · 4 of 5 operations");
  // pressed again on the Time pane, let go; its chip there says what narrows them meanwhile
  await app.press("id:run-pane-mode-time");
  await app.waitFor("id:clear-filter");
  await chart("Latency", "id:by-operation");
  await app.press("id:by-operation >> text:PutObject");
  await app.waitUntil(() => !app.shows("id:clear-filter"), { timeout: 3000 });
});

test("a shared page narrows its operations by an answer and by a latency, each from the Time pane", async () => {
  const { app, chart } = await onTime();
  // an answer pressed in the statuses
  await chart("Errors", "id:statuses");
  // (34.7) what S3 or HTTP calls an answer is its "Code", one row a status
  expect(app.shows("id:statuses >> text:Code")).toBe(true);
  await app.press("id:statuses >> text:404 >> nth=0");
  await app.waitFor("id:operations");
  await app.waitFor("text:/^404.* · 4 of 5 operations$/");
  // Escape lets it go
  await app.keyboard.press("escape");
  await app.waitUntil(() => !app.shows("id:clear-filter"), { timeout: 3000 });
  // the fullest bar of the latency's histogram, pressed with no pointer over it
  await app.press("id:run-pane-mode-time");
  await chart("Latency", "id:distribution-press");
  await app.press("id:distribution-press");
  await app.waitFor("id:operations");
  await app.waitFor("text:/^took 1\\.0 ms – 2\\.0 ms · \\d of 5 operations$/");
  await app.press("id:clear-filter");
  expect(app.shows("id:clear-filter")).toBe(false);
});

test("42: on a phone the inspector lies over the run, and Escape closes it on any screen", async () => {
  for (const width of [390, 1280]) {
    const app = await open("../Demo.tsx", { width, height: 800, clock: {} });
    await app.waitFor("id:viewer");
    await app.press("text:/^commit 2/");
    await app.waitFor("id:operation-detail");
    // 41.0 split a phone's 390 points between the two: neither could be read
    const it = app.layout("id:inspector")!;
    expect(it.width).toBeGreaterThan(300);
    expect(it.x + it.width).toBeLessThanOrEqual(width + 1);
    await app.keyboard.press("escape");
    await app.waitUntil(() => !app.shows("id:operation-detail"), { timeout: 3000 });
  }
});

test("51: what an agent said of a shared run is on its page, each claim with its requests, then and now", async () => {
  const app = await open("./Reviewed.tsx", { width: 1280, height: 900, clock: {} });
  await app.waitFor("id:viewer");
  await app.press("id:review-line");
  await app.waitFor("id:claim-0");
  expect(app.shows("text:The report is put with no condition")).toBe(true);
  expect(app.shows("id:followed-0 >> text:Still there")).toBe(true);
  expect(app.shows("id:picture-before")).toBe(true);
  expect(app.shows("id:picture-after")).toBe(true);
  // (asking one is the app's alone)
  expect(app.shows("id:review-ask")).toBe(false);
  await app.keyboard.press("escape");
  await app.waitFor("id:claim-0", { state: "gone" });
});
