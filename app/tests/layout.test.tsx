// What every screen of the tour must hold, by its layout, not its pixels: the tour's walk (tests/tour.ts) headless,
// at the widest and the least window, in English and in Chinese, and at each stop:
//
// - no view on screen reaches past the window (one a scroll view or a clip cuts is that view's to show);
// - a button's words stay inside the button (a chart one presses aside: its axes lie beside its plot);
// - no button lies over another (one inside another is a part of it);
// - every chart (a plot: the image role) has room to draw in.
//
// A text cut inside its own box is not looked for: the test API gives a span's style, not the font and line the
// headless engine laid it out with, and an estimate from the style called whole labels cut. scripts/ui-tests.sh
// runs each variant with fresh config and data and the committed runs (tests/fixtures/runs) in its data folder, as
// scripts/shots.sh gives the screenshots' tour.

import { type App, open, test } from "nsh/test";
import host from "./host.env.json";
import { type Stops, type Variant, walk } from "./tour";

/** A point of slack for rounding, everywhere a bound is compared. */
const SLACK = 1;

const variants: Variant[] = [
  { name: "wide-en", width: 1280, height: 820 },
  { name: "wide-zh", width: 1280, height: 820, lang: "zh" },
  { name: "min-en", width: 900, height: 560 },
  { name: "min-zh", width: 900, height: 560, lang: "zh" },
];

interface Box {
  x: number;
  y: number;
  width: number;
  height: number;
  hidden: boolean;
  clipped: boolean;
}

const said = (b: Box) => `(${Math.round(b.x)},${Math.round(b.y)} ${Math.round(b.width)}×${Math.round(b.height)})`;
const short = (s: string) => JSON.stringify(s.length > 60 ? `${s.slice(0, 57)}…` : s);
const inside = (a: Box, b: Box) =>
  a.x >= b.x - SLACK && a.y >= b.y - SLACK && a.x + a.width <= b.x + b.width + SLACK && a.y + a.height <= b.y + b.height + SLACK;
const overlap = (a: Box, b: Box) =>
  Math.max(0, Math.min(a.x + a.width, b.x + b.width) - Math.max(a.x, b.x)) * Math.max(0, Math.min(a.y + a.height, b.y + b.height) - Math.max(a.y, b.y));

/** The views `query` matches on screen, each by a selector that names it alone, with its box. */
async function all(app: App, query: string): Promise<{ sel: string; box: Box }[]> {
  const out = [];
  const n = app.count(query);
  let since = Date.now();
  for (let i = 0; i < n; i++) {
    // (in turns, as `problems` walks them)
    if (Date.now() - since > 250) {
      await app.wait(0);
      since = Date.now();
    }
    const sel = `${query} >> nth=${i}`;
    const box = app.layout(sel);
    if (box) out.push({ sel, box });
  }
  return out;
}

/** Whether the view `sel` names is an input (its text scrolls in it: no cut to look for). */
function isInput(app: App, sel: string): boolean {
  try {
    return app.value(sel) !== null;
  } catch {
    return false;
  }
}

/** What is wrong with the layout on screen now, in `scope` (a dialog, Settings' window, or the whole window), the
 * window `w` × `h` (`null`: a window whose place the test cannot read, Settings'). */
async function problems(app: App, scope: string, w: number | null, h: number | null, charts: boolean): Promise<string[]> {
  const out: string[] = [];
  // (each stretch of a test's JS has a budget, 2 s under nsh 0.10: a screen of many views is walked in turns, the
  // app's host given its turn between)
  let since = Date.now();
  const turn = async () => {
    if (Date.now() - since < 250) return;
    await app.wait(0);
    since = Date.now();
  };
  const within = (q: string) => (scope ? `${scope} >> ${q}` : q);
  const seen = (b: Box) => !b.hidden && b.width > 0 && b.height > 0;
  const inWindow = (b: Box) => w === null || h === null || b.clipped || inside(b, { x: 0, y: 0, width: w, height: h, hidden: false, clipped: false });

  // texts: in the window
  for (const { sel, box } of await all(app, within("text:/\\S/"))) {
    await turn();
    if (!seen(box) || isInput(app, sel)) continue;
    const text = app.accessibility(sel)?.name ?? "";
    if (!text.trim()) continue;
    if (!inWindow(box)) out.push(`text ${short(text)} ${said(box)} reaches past the window ${w}×${h}`);
  }

  // buttons: in the window, their words inside them, none over another
  const buttons = (await all(app, within("role:button"))).filter(({ box }) => seen(box) && !box.clipped);
  for (const b of buttons) {
    await turn();
    const name = app.accessibility(b.sel)?.name ?? "";
    if (!inWindow(b.box)) out.push(`button ${short(name)} ${said(b.box)} reaches past the window ${w}×${h}`);
    // (a chart one presses is a button: its axes' words lie beside its plot by design)
    if (app.count(`${b.sel} >> role:image`) > 0) continue;
    for (const t of await all(app, `${b.sel} >> text:/\\S/`)) {
      if (!seen(t.box) || isInput(app, t.sel)) continue;
      if (t.box.clipped || !inside(t.box, b.box)) {
        out.push(`button ${short(name)} ${said(b.box)}: its words ${short(app.accessibility(t.sel)?.name ?? "")} ${said(t.box)} ${t.box.clipped ? "are cut" : "spill out of it"}`);
      }
    }
  }
  // (a toast floats over the window by design: its buttons are not the page's)
  const toasts = (await all(app, "id:toast")).map((t) => t.box).filter((t) => !t.hidden);
  const floats = buttons.map(({ box }) => toasts.some((t) => inside(box, t)));
  for (let i = 0; i < buttons.length; i++) {
    await turn();
    for (let j = i + 1; j < buttons.length; j++) {
      const a = buttons[i].box;
      const b = buttons[j].box;
      if (overlap(a, b) <= SLACK * SLACK || inside(a, b) || inside(b, a) || floats[i] !== floats[j]) continue;
      const na = app.accessibility(buttons[i].sel)?.name ?? "";
      const nb = app.accessibility(buttons[j].sel)?.name ?? "";
      out.push(`buttons ${short(na)} ${said(a)} and ${short(nb)} ${said(b)} lie over each other`);
    }
  }

  // charts: room to draw in
  for (const { sel, box } of await all(app, within("role:image"))) {
    await turn();
    if (box.hidden) continue;
    const label = app.accessibility(sel)?.label ?? "";
    if (box.width < 8 || box.height < 8) out.push(`chart ${short(label)} ${said(box)} has no room to draw in`);
    else if (charts && !inWindow(box)) out.push(`chart ${short(label)} ${said(box)} reaches past the window ${w}×${h}`);
  }
  return out;
}

for (const v of variants) {
  test(`layout ${v.name}`, async () => {
    // (the machine's own look: scripts/ui-tests.sh says which; Linux's when it did not)
    const os = String(host.os ?? "") || "linux";
    const platform = os === "macos" || os === "windows" ? os : "linux";
    const app: App = await open("../App.tsx", { platform, width: v.width, height: v.height, locale: v.lang ? "zh-CN" : "en-US", reducedMotion: true, clock: {} });
    await app.setViewport(v.width, v.height);
    const found: string[] = [];
    const stops: Stops = {
      async at(name, how = {}) {
        // (a board's charts arrive after its figures, with nothing on screen to say they are coming)
        if (how.charts) await app.wait(1500);
        // a dialog up is what is in front: its views are held, not the window's under its scrim
        const dialogs = app.count("role:dialog");
        const scope = dialogs > 0 ? `role:dialog >> nth=${dialogs - 1}` : how.settings ? "id:screen-settings-area" : "";
        // (Settings' window: its place among the windows is not the test's to read, its views are held among themselves)
        const settings = how.settings && dialogs === 0;
        for (const p of await problems(app, scope, settings ? null : v.width, settings ? null : v.height, !!how.charts)) found.push(`${v.name} ${name}: ${p}`);
      },
      // (headless, each step resolves once the app is quiet: at rest, at the size it was given)
      settle: () => app.wait(50),
      hold: async () => {},
    };
    await walk(app, v, v.width, v.height, os, stops);
    if (found.length) throw new Error(`${found.length} layout problems:\n${found.join("\n")}`);
  }, 600000);
}
