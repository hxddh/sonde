// Screenshots of every place in its key states, on a real window
// (scripts/shots.sh, which runs `nsh test tests/shots.test.tsx` for this
// machine's desktop): wide and at the least window size, light and dark,
// English and Chinese. Written to ./shots, one PNG per state: the visual
// record CI keeps of each build (a record, not a gate: what a screen must
// hold is tests/layout.test.tsx's). The walk is tests/tour.ts's.

import { type App, open, test } from "nsh/test";
import { type Stops, variants, walk } from "./tour";
// what scripts/shots.sh tells the tour of this machine, as its VM has no environment (committed with none): `max`,
// the largest window its screen holds, "WxH" ("" for any)
import here from "./shots.env.json";

const dir = "shots";

// a window no larger than the screen it is on: the macOS runner's is
// 1024×768, and a larger window is cut off
const [maxW, maxH] = String(here.max ?? "").split("x").map(Number);

for (const v of variants) {
  test(`shots ${v.name} · part ${v.part}`, async () => {
    const width = maxW ? Math.min(v.width, maxW) : v.width;
    const height = maxH ? Math.min(v.height, maxH) : v.height;
    // the variant's appearance and language from its launch, as a person whose system is dark or Chinese first sees
    // sonde: its first screen (Welcome) is shot in them (the settings keep "system" and "auto")
    // (reduced motion: a chart is drawn whole at once, not caught mid-draw on a loaded machine; the pictures are of
    // the app at rest either way)
    // (no size asked of `open`: from Native Shell 0.9 that size is given the app's first window of its own, Settings
    // here, laid out at 1280 in its 780 points; the main window is sized just after)
    const app: App = await open("../App.tsx", { colorScheme: v.theme ?? "light", locale: v.lang ? "zh-CN" : "en-US", reducedMotion: true });
    // at the variant's size: Windows' development host opens the window at nsh.json's defaultSize once the app has
    // loaded (30.0's Windows "min" pictures were the wide ones, 1280×820 fitted to the screen)
    await app.setViewport(width, height);
    // the pointer rested where nothing shows a tip (the toolbar's middle), so the last press's button is no longer
    // under it: no tooltip in the picture (where a dialog covers the toolbar, it stays where it was)
    const rest = () => app.hover("id:toolbar").catch(() => {});
    // the window at rest: pictures taken until two in a row are the same (a tooltip gone, a list or a board laid out,
    // a chart drawn), not a pause long enough on one machine and short on a loaded one. `take` pictures the window
    // (the main one's, or Settings'); at most a few seconds: what never rests (a caret) is pictured as it is
    const same = (a: Uint8Array, b: Uint8Array) => a.length === b.length && a.every((x, i) => x === b[i]);
    const settle = async (take: () => Promise<Uint8Array> = () => app.screenshot()) => {
      let was = await take();
      for (let n = 0; n < 30; n++) {
        // (the next look a few frames on)
        await app.wait(100);
        const now = await take();
        if (same(now, was)) return;
        was = now;
      }
    };
    // the window held at the variant's size: on GTK it can shrink as the app lays itself out anew, a few dozen points
    // at a time (docs/dev/nsh-issues.md; 35.0's zh tours, down to 1024 × 564), and a size asked for comes a few frames
    // later, so it is asked for until the window's picture is the variant's size (a few points less: Linux's picture is
    // of the window's content, 1276 × 816 of 1280 × 820; a Retina one twice as large)
    const size = (png: Uint8Array) => {
      const at = (i: number) => ((png[i] << 24) | (png[i + 1] << 16) | (png[i + 2] << 8) | png[i + 3]) >>> 0;
      return [at(16), at(20)];
    };
    // A screen smaller than the size asked holds the window smaller (macOS's runner: 1024 × 674 of 1024 × 768, under
    // its menu bar): a size that stays the same when asked again twice is the most the window gets, and is the size held from
    // then on (35.0.0 asked ten times before each picture there, and the tour ran out of time).
    // (a window just closed, Settings', can leave the host a moment without one to ask: the picture's own settle
    // waits for it, so a look that fails is left to it)
    let most: [number, number] = [width - 8, height - 8];
    const hold = async () => {
      let was = "";
      let kept = 0;
      for (let n = 0; n < 10; n++) {
        const png = await app.screenshot().catch(() => null);
        if (!png) return;
        const [w, h] = size(png);
        if (w >= most[0] && h >= most[1]) return;
        // (asked twice, and still that size)
        kept = `${w}×${h}` === was ? kept + 1 : 0;
        if (kept >= 2) return void (most = [Math.min(most[0], w), Math.min(most[1], h)]);
        was = `${w}×${h}`;
        await app.setViewport(width, height).catch(() => {});
        await settle().catch(() => {});
      }
    };
    // (`hovered`: the picture is of what the pointer is over, a slice's tooltip, which shows once the pointer has
    // rested on it for the tooltip's own delay: a duration the app lets pass, not a state to wait for)
    const shot = async (name: string, hovered = false) => {
      await hold();
      if (!hovered) await rest();
      else await app.wait(450);
      await settle();
      await app.screenshot(`${dir}/${v.name}-${name}.png`);
    };
    const stops: Stops = {
      async at(name, how = {}) {
        if (how.now) return void (await app.screenshot(`${dir}/${v.name}-${name}.png`));
        if (how.settings) {
          // (the pointer off the button last pressed, onto the tabs' bar: no tooltip in the picture)
          await app.hover("id:settings-tabs").catch(() => {});
          await settle(() => app.window("settings").screenshot());
          return void (await app.window("settings").screenshot(`${dir}/${v.name}-${name}.png`));
        }
        // a screen of charts: its data arrives after the figures, and a loaded machine may not have drawn its marks
        // yet (a blank chart in CI's 32.0 pictures): the one pause the tour keeps before a picture, then the pointer
        // passed over the board, which draws the window again, then pictures taken until two in a row are the same
        if (how.charts) {
          await app.wait(1500);
          await app.hover("id:time-pane").catch(() => {});
        }
        await shot(name, how.hovered);
      },
      settle: () => settle(),
      hold,
    };
    await walk(app, v, width, height, String(here.os ?? ""), stops);
    // a whole tour of the app: minutes on a slow runner, not seconds
    // (fifteen minutes: a variant's sixty pictures take a macOS runner ten and a Windows one nearly as long, the
    // small window's more where a table under the pane's middle has the window resized to scroll past it; a hang
    // still fails)
  }, 900000);
}
