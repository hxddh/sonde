// The tour: every place in its key states, walked the same way each time. Two tests walk it: the screenshots
// (tests/shots.test.tsx, scripts/shots.sh: on a real window, a picture at each stop) and the layout tests
// (tests/layout.test.tsx, scripts/ui-tests.sh: headless, each stop held to fit). Each says what a stop is to it
// (`Stops`); the walk is this file's alone.
//
// It starts on Welcome (fresh config and data: the scripts give each variant its own) and opens the committed runs
// of tests/fixtures/runs, which the scripts put in its data folder.

import type { App } from "nsh/test";
import { goneOrBusy, reach, slow } from "./helpers";

/** The tour's program in the shell Run starts it in: sh, or cmd.exe on
 * Windows. The recording endpoint is in AWS_ENDPOINT_URL either way. */
export function command(cmd: boolean, marker?: string) {
  const url = cmd ? "%AWS_ENDPOINT_URL%" : "$AWS_ENDPOINT_URL";
  const sink = cmd ? "NUL" : "/dev/null";
  // signed with the keys sonde gives the program: its proxy refuses anything else
  const keys = cmd ? "%AWS_ACCESS_KEY_ID%:%AWS_SECRET_ACCESS_KEY%" : "$AWS_ACCESS_KEY_ID:$AWS_SECRET_ACCESS_KEY";
  const curl = `curl -s --aws-sigv4 aws:amz:us-east-1:s3 -u ${keys}`;
  const get = (k: string) => `${curl} -o ${sink} ${url}/demo/${k} && echo fetched ${k}`;
  // small objects, one of 3 MiB (its first byte against the rest of it), a key that is not
  // there (a miss) and a bucket that is not (a failure: the errors chart has something to draw)
  // a pause first: a trial of it runs long enough to be seen running
  const pause = cmd ? "ping -n 3 127.0.0.1 >NUL" : "sleep 1.5";
  // its README read ten times (a finding: a key read again and again)
  // (with a marker, a file in the tour's data folder, fresh each tour: it reads it ten times more on the first run and
  // not again on the next: the same command, changed behaviour, as a program fixed between two runs — what "Since the
  // run before" is about, the finding fixed; each shell's form does. Named by the variant, not the time: the command
  // the pictures show is the same each tour)
  const read = `${curl} -o ${sink} ${url}/demo/README.md`;
  const again = cmd
    ? marker
      ? `(if not exist %SONDE_DATA_DIR%\\${marker} (type nul > %SONDE_DATA_DIR%\\${marker} & for /L %i in (1,1,10) do @${read}))`
      : `(for /L %i in (1,1,10) do @${read})`
    : marker
      ? `(if [ -e "$SONDE_DATA_DIR/${marker}" ]; then n=0; else n=10; touch "$SONDE_DATA_DIR/${marker}"; fi; for i in $(seq $n); do ${read}; done)`
      : `for i in 1 2 3 4 5 6 7 8 9 10; do ${read}; done`;
  // a write whose refusal curl never hears (no -f): under faults it breaks
  const put = `${curl} -X PUT --data hello -o ${sink} ${url}/demo/tour/notes.txt && echo wrote notes.txt`;
  return [pause, ...["README.md", "config/app.yaml", "images/logo.png", "backups/db-2026-10-01.tar.zst"].map(get), again, put, `${curl} -o ${sink} ${url}/demo/missing.txt`, `${curl} -o ${sink} ${url}/no-such-bucket/a.txt`, `${curl} -o ${sink} ${url}/no-such-bucket/b.txt`, "echo done"].join(" && ");
}

// a long command into a field: pasted where the test runner can paste (quicker than typing it), typed where it
// cannot yet (Native Shell's runner pastes on macOS, iOS, the web and headless; not on a Windows desktop)
async function enter(app: App, id: string, text: string) {
  try {
    await app.paste(id, { text });
  } catch (e) {
    if (!/pasting in tests is not supported/.test(String(e))) throw e;
    await app.type(id, text);
  }
}

/** A window size, look and language the tour is walked in. */
/** Scrolls `query` by `by`; a view with nothing to scroll (headless, a list that fits: "cannot scroll … 0 of 0") is
 * already where a scroll would bring it. */
export async function scroll(app: App, query: string, by: number) {
  await app.scroll(query, by).catch((e: unknown) => {
    if (!/cannot scroll/.test(String(e))) throw e;
  });
}

export interface Variant {
  name: string;
  /** The half of the screenshots' tour it is in: CI runs macOS's and Windows' halves side by side (`--filter "part
   * 1"`). (The tour's VM has no environment to choose them by.) */
  part?: 1 | 2;
  width: number;
  height: number;
  theme?: "dark";
  lang?: "zh";
}

export const variants: Variant[] = [
  { name: "wide", part: 1, width: 1280, height: 820 },
  { name: "min", part: 1, width: 900, height: 560 },
  { name: "dark", part: 2, width: 1280, height: 820, theme: "dark" },
  { name: "zh", part: 2, width: 1280, height: 820, lang: "zh" },
];


/** What a stop of the tour is to the test that walks it. */
export interface Stops {
  /** The screen as it is now, named (`01-welcome`). `charts`: a board whose charts arrive after its figures (with
   * nothing on screen to say they are coming); `hovered`: what the pointer is over shows (a slice's tooltip);
   * `settings`: Settings' window, not the main one; `now`: as it is this moment (a trial running), not let rest. */
  at(name: string, how?: { charts?: boolean; hovered?: boolean; settings?: boolean; now?: boolean }): Promise<void>;
  /** The window at rest: drawn, laid out. */
  settle(): Promise<void>;
  /** The window held at the variant's size. */
  hold(): Promise<void>;
}

/** Walks the tour on `app`, opened in `v`'s look and language at `width` × `height`, on `machine` ("linux",
 * "macos", "windows"; "" when the script did not say), calling `stops` at each place. */
export async function walk(app: App, v: Variant, width: number, height: number, machine: string, stops: Stops) {
  // a chart a header's figure brought into view, reached the same way each run: from the pane's top, in steps of
  // a few points with the board let settle between them, then hovered (the board brings a hovered chart into view).
  // Where a scroll ends otherwise depends on when the board measured the cards above it (34.8.0: a picture a few
  // points off each run). The board builds a chart as it comes near, so it is reached, not measured.
  // A wheel lands in the pane's middle, and over a table there it is the table's and moves nothing (Native Shell
  // 0.9's DataTable: docs/dev/nsh-issues.md): a pane that did not move is scrolled again with its middle elsewhere,
  // the window a little shorter, then its size back. (Moved is what `probe` says: a short scroll leaves the same
  // words on screen, so one by a few points is told by where a thing it moved now is)
  const paneBy = async (by: number, probe: () => unknown = () => app.texts().join("\n")) => {
    const before = probe();
    await scroll(app, "id:time-pane", by);
    if (probe() !== before) return true;
    // (a tall table can fill the middle of a short window: shorter again, until the middle is off it; never so short
    // the pane goes, which a step then cannot find. The least window is as short as it gets: there it moves nothing)
    const room = app.layout("id:time-pane")?.height ?? 0;
    for (const less of [160, 320, 480]) {
      if (room - less < 120) break;
      await app.setViewport(width, height - less).catch(() => {});
      await scroll(app, "id:time-pane", by);
      await app.setViewport(width, height).catch(() => {});
      if (probe() !== before) return true;
    }
    return false;
  };
  // the board at rest between steps of a walk: what `probe` reads the same two frames apart (where the headings and
  // charts stand), not the window's picture (two screenshots a step made each variant's walk minutes long); the
  // picture's own settle comes once, at the stop (39.0)
  const still = async (probe: () => unknown) => {
    let was = JSON.stringify(probe());
    for (let n = 0; n < 30; n++) {
      await app.wait(32);
      const now = JSON.stringify(probe());
      if (now === was) return;
      was = now;
    }
  };
  // what `query` names put `from` points below the pane's top, whatever the scroll that reached it moved (a wheel
  // is smoothed into steps that end where they end): the same picture each run
  const pin = async (query: string, from: number) => {
    for (let n = 0; n < 4; n++) {
      const at = app.layout(query);
      const pane = app.layout("id:time-pane");
      if (!at || !pane) return;
      const off = Math.round(at.y - pane.y - from);
      if (Math.abs(off) < 2) return;
      await paneBy(off, () => app.layout(query)?.y);
      await still(() => app.layout(query)?.y);
    }
  };
  const align = async (chart: string) => {
    // (to its top: a drag moves a few points a frame, so a few long ones)
    for (let n = 0; n < 3; n++) await scroll(app, "id:time-pane", -1500);
    await stops.settle();
    // (built is not drawn: a small window has a chart built just below its edge, which a hover fails on)
    for (let n = 0; n < 50; n++) {
      if (app.shows(chart)) {
        await stops.settle();
        if (await app.hover(chart).then(() => true, () => false)) break;
      }
      await scroll(app, "id:time-pane", 200);
      await still(() => app.layout(chart)?.y ?? app.texts().length);
    }
    await stops.settle();
  };
  // A chart of the board, reached by its id whatever the window's size or the board's length: its group from the strip
  // over the board (a press brings a group's heading under the strip, no wheel), then a few points at a time to the
  // chart — upwards from the group after it where there is one, so a gesture never begins over the table that opens
  // Latency (a wheel over a table is the table's: docs/dev/nsh-issues.md) — and placed just under the strip: each stop
  // shows what it is named for at every size. (A chart the run does not draw: refused, with what the pane showed)
  const GROUPS = ["whole", "data", "traffic", "latency", "errors", "where"];
  const MARKS = [...GROUPS.map((g) => `board-${g}`), ...["timeline", "bytes", "sizes", "throughput", "operations", "latency", "kinds", "scatter", "spent", "distribution", "firstByte", "chains", "errors", "errorRate", "statuses", "prefixes", "cost", "heat"].map((c) => `chart-${c}`), "paths-chart", "steps-chart", "expected-chart", "spent-chart", "saves-chart", "lanes-chart", "saturation-chart", "latency-heat-chart", "scatter-size-chart", "cost-time-chart", "flows-chart"];
  // (`until`: a chart further down the board; once it shows, `chart` is not on it: a run without a cost has no cost
  // chart, and the walk to the board's end, a pause at each step, took minutes on macOS)
  const boardTo = async (chart: string, group: string, until?: string) => {
    const after = GROUPS.slice(GROUPS.indexOf(group) + 1).find((g) => app.shows(`id:board-groups-${g}`));
    await app.press(`id:board-groups-${after ?? group}`);
    await stops.settle();
    const strip = () => app.layout("id:board-strip")?.height ?? 0;
    // (moved: where the board's headings and charts built now stand)
    // (one of them, the one found last asked first: all forty asked in one call took over its 2 s on Windows)
    let seen = "";
    const where = () => {
      for (const m of [seen, ...MARKS]) {
        const y = m ? app.layout(`id:${m}`)?.y : undefined;
        if (y === undefined) continue;
        seen = m;
        return `${m} ${y}`;
      }
      return "";
    };
    const below = () => {
      const at = app.layout(chart);
      const pane = app.layout("id:time-pane");
      return !!at && !!pane && at.y >= pane.y + strip();
    };
    for (let n = 0; n < 40 && !(app.shows(chart) && (!after || below())) && !(until && app.shows(until) && !app.shows(chart)); n++) {
      // (an end of the board reached: what is not there by now is not on it)
      const moved = await paneBy(after ? -200 : 200, where);
      await still(where);
      if (!moved) break;
    }
    if (!app.shows(chart)) throw new Error(`${chart} is not on the board`);
    await pin(chart, strip() + 8);
    await stops.settle();
  };
  // The title bar's buttons are reached by their shortcuts: on macOS a
  // test's press in the hidden title bar's area does not reach the view
  // (FINDINGS 12). The sidebar holds the places and their lists at every
  // size: brought back if it was put away.
  // A menu's items, once it is up (a native menu, on macOS, opens a moment after the press that asks for it)
  const menuItems = async () => {
    await app.waitUntil(() => (app.menu()?.length ?? 0) > 0, { timeout: 5000 }).catch(() => {});
    return app.menu()?.map((m) => m.label) ?? [];
  };
  // a menu closed, if one is still up (a native menu may have closed itself in between)
  const closeAnyMenu = async () => {
    if (app.menu()) await app.closeMenu().catch(() => {});
  };
  // The item `label` of the menu `open` shows: asked again once if the menu was gone before it was chosen
  const chooseFrom = async (open: () => Promise<unknown>, label: string) => {
    for (let n = 0; ; n++) {
      await closeAnyMenu();
      await open();
      const items = await menuItems();
      try {
        return await app.chooseMenuItem(label);
      } catch (e) {
        if (n > 0) throw new Error(`choosing ${JSON.stringify(label)} from [${items.join(", ")}]: ${e}`);
        // (asked again once the menu that went is gone)
        await app.waitUntil(() => !app.menu(), { timeout: 2000 }).catch(() => {});
      }
    }
  };
  // an act on the run header, or in its ⋯ menu where the header has no room for it (its label in the tour's language)
  const act = async (id: string, label: string, zh: string) => {
    if (app.shows(`id:${id}`)) return app.press(`id:${id}`);
    await chooseFrom(() => app.press("id:run-more"), v.lang ? zh : label);
  };
  // (Runs pressed in Runs is a new run, its command bar: there already, the run shown stays)
  const go = async (area: string) => {
    if (area === "runs" && app.shows("id:screen-runs")) return;
    if (!app.shows(`id:nav-${area}`)) await app.keyboard.press("mod+b");
    await app.press(`id:nav-${area}`);
  };
  // the palette's item `label` (in the tour's language), found by what is typed
  const fromPalette = async (typed: string, label: string, zh: string) => {
    await app.keyboard.press("mod+k");
    await app.waitFor("id:palette-command");
    await app.type("id:palette-command", typed);
    await app.press(`id:palette-dialog >> text:${v.lang ? zh : label}`);
    await app.waitFor("id:palette-command", { state: "gone" });
  };
  // a run that ended: its own view on Run, its header read
  const ranView = async () => {
    await app.waitFor("id:run-pane", { timeout: 30000 });
    await app.waitFor("id:run-summary", { timeout: 10000 });
  };
  // The screens that draw measured figures (a run's times, a trial's run over its clean run, two runs compared, a
  // program's runs) show committed runs (tests/fixtures/runs, which scripts/shots.sh puts in the tour's
  // data folder): `./nightly-report.sh` run on two mornings, before its fix and after (with a slowdown trial).
  // The tour's own runs are measured anew each time; their screens show what recording does, not its figures.
  // The committed run after the fix, opened from the list of runs: the oldest are last, so the list is brought to
  // its end, the newer of the program's two rows pressed (the first of the two in the list), and the list brought
  // back to its start.
  // A run opened by its row's name (the first of that name in the list), the list brought down to it and back.
  // Opened is the run asked for, by its identity: its row (run-<i>, the first whose text is the name) selected, and
  // the header saying its command. A press that did not take (the list settling under it, the row moved out of
  // view; 4% of CI's Linux tours showed the run before still) is made again, the row brought into view first.
  // (the window held at its size first, each try: the row pressed is where the list says it is)
  const openRow = async (name: string, header: string) => {
    await stops.hold();
    await go("runs");
    if (!app.shows("id:run-list")) await app.keyboard.press("mod+b");
    // (the list has rows before it is scrolled: one still being read is "0 of 0" to scroll, and the walk down it would
    // end at once with no row found; 36.0.0's layout wide-en failed so)
    await app.waitFor("id:run-0", { timeout: slow(15000) });
    const label = `text:${name}`;
    for (let n = 0; n < 30 && !app.shows(`id:run-list >> ${label}`); n++) await scroll(app, "id:run-list", 800);
    await scroll(app, "id:run-list", 800);
    await stops.settle();
    // (the rows drawn are a window of the list: the first of them that holds the name)
    const row = () => {
      for (let i = 0; i < 400; i++) if (app.shows(`id:run-${i} >> ${label}`)) return `id:run-${i}`;
      return null;
    };
    const asked = row();
    if (!asked) throw new Error(`no run named ${name} in the list (tests/fixtures/runs)`);
    const opened = () => app.accessibility(asked)?.selected === true && app.shows("id:run-summary") && app.texts().some((x) => x.includes(header));
    for (let n = 0; n < 6 && !opened(); n++) {
      // (in view: a row the list moved past its edge is scrolled back to the list's middle)
      await stops.hold();
      const at = app.layout(asked);
      const list = app.layout("id:run-list");
      if (at && list && (at.clipped || at.y < list.y || at.y + at.height > list.y + list.height)) {
        await scroll(app, "id:run-list", Math.round(at.y + at.height / 2 - (list.y + list.height / 2)));
        await stops.settle();
      }
      await app.press(asked).catch(() => {});
      await app.waitUntil(opened, { timeout: 4000 }).catch(() => {});
    }
    if (!opened()) {
      const node = app.accessibility(asked);
      // (what was on screen, kept beside the pictures: CI uploads them)
      await stops.at("zz-not-opened", { now: true }).catch(() => {});
      throw new Error(`${asked} (${name}) pressed 6 times and not opened: selected ${node?.selected ?? "?"}, the header ${app.texts().some((x) => x.includes(header)) ? "says" : "does not say"} ${header}`);
    }
    if (!app.shows("id:run-list")) await app.keyboard.press("mod+b");
    for (let n = 0; n < 30 && !app.shows("id:run-0"); n++) await scroll(app, "id:run-list", -800);
    await stops.settle();
  };
  const fixture = () => openRow("nightly-report.sh", "./nightly-report.sh");

  // (the first screen is Welcome in every variant, but the window can show the list of runs a moment before it,
  // while the app reads its folders: a picture at rest is no proof of it; its demo button is)
  await app.waitFor("id:welcome-demo", { timeout: 30000 });
  await stops.at("01-welcome");
  // the demo, in one press: its job run, its run open on its first diagnosis, its fix in the inspector (the line that
  // sent it, the code for the program's own SDK, Apply)
  // (on Windows the real cursor moves on a focus change and can cancel a simulated press: pressed again only while
  // the welcome is still there and its button is not at work, as openRow does)
  // (gone between two looks, as Welcome unmounts on the press, is taken: goneOrBusy)
  const took = () => goneOrBusy(app, "id:welcome-demo");
  for (let n = 0; n < 4 && !took(); n++) {
    // (Welcome can unmount between the look and the press: a press that finds it gone is the press taken)
    await app.press("id:welcome-demo").catch(() => {});
    await app.waitUntil(took, { timeout: 4000 }).catch(() => {});
  }
  await app.waitFor("id:inspector >> id:fix", { timeout: 30000 });
  await app.waitFor("id:fix-callers");
  await stops.at("01a-demo", { charts: true });
  // the fix applied to the job's code and the job run again: the finding fixed, its saving measured and predicted
  await app.press("id:finding-apply");
  await app.waitFor("id:since-run", { timeout: 30000 });
  await stops.at("01b-demo-fixed", { charts: true });
  // a new run: Runs' command bar, as the user's own program finds it (Runs pressed again, in Runs)
  await go("runs");
  await app.press("id:nav-runs");
  await app.waitFor("id:run-new", { timeout: 15000 });
  await stops.at("02-run");
  // recording a program started elsewhere: what it asks before it starts
  await app.press("id:record");
  await app.waitFor("id:record-start");
  // (a toast closed, if one is up: whether it was still up here was a race, run to run)
  // (pressed if it is still up: it may close itself between the look and the press)
  for (let n = 0; n < 5 && app.shows("id:toast-close"); n++) await app.press("id:toast-close").catch(() => {});
  await app.waitUntil(() => !app.shows("id:toast"), { timeout: 3000 }).catch(() => {});
  await stops.at("02a-record");
  await app.press("id:record-cancel");
  // which shell Run uses: cmd.exe on Windows (no probe run: it would sit in every list)
  const env = (globalThis as any).process?.env ?? {};
  // (told by the script that runs the test, which knows the machine: a test has no process to ask, and its own
  // `platform` is not the window's)
  const os = machine;
  const cmd = os === "windows" || (globalThis as any).process?.platform === "win32" || env.OS === "Windows_NT" || env.RUNNER_OS === "Windows";
  // the script said which machine: no second guess is owed
  const sure = os !== "";
  await app.clear("id:run-command");
  const marker = `tour-${v.name}`;
  await enter(app, "id:run-command", command(cmd, marker));
  // A run started from the command bar (no run shown there): its run opens as it starts, the newest in the list,
  // its row selected; pressed again while the bar is still there with no run (on Windows the real cursor can
  // cancel a simulated press). Ended: the run started is shown, its program done (its own view, or what to point at
  // sonde when it reached no store) — never a run pane that was there before the press.
  const started = () =>
    (app.shows("id:run-pane") && (!app.shows("id:run-list") || app.accessibility("id:run-0")?.selected === true)) || app.shows("id:run-no-requests");
  const start = async () => {
    await app.waitUntil(() => app.enabled("id:run-start"), { timeout: 10000 });
    await app.waitFor("id:run-pane", { state: "gone", timeout: 10000 });
    for (let n = 0; n < 4 && !started(); n++) {
      if (app.shows("id:run-start")) await app.press("id:run-start").catch(() => {});
      await app.waitUntil(started, { timeout: n < 3 ? 5000 : 30000 }).catch(() => {});
    }
    await app.waitUntil(started, { timeout: 30000 });
  };
  const ended = () => app.waitFor("id:run-stop", { state: "gone", timeout: 60000 });
  await start();
  await ended();
  // (the other shell's form, should the sample not have said and the first have reached no store)
  // (ended: its view, or what to point at sonde)
  if (!sure) await app.waitUntil(() => app.shows("id:run-no-requests") || app.shows("id:run-summary"), { timeout: 10000 }).catch(() => {});
  if (!sure && app.shows("id:run-no-requests")) {
    await app.press("id:nav-runs");
    await app.clear("id:run-command");
    await enter(app, "id:run-command", command(!cmd, marker));
    await start();
    await ended();
  }
  await ranView().catch(() => {
    throw new Error("the tour's program reached no store in either shell's form: the run has no requests to show");
  });
  // the run's own view, ended with a finding: on its operations, as Stop opens one (its output a tab away)
  await app.waitFor("id:observations", { timeout: slow(10000) });
  await stops.at("02b-ran", { charts: true });
  // run again from the command bar, the program fixed meanwhile (its config not read again):
  // what changed since the run before, the finding fixed with what it saved
  await app.press("id:nav-runs");
  await app.waitFor("id:run-command");
  await start();
  await ended();
  await ranView();
  await app.waitFor("id:since-run", { timeout: 10000 });
  await stops.at("02bb-since", { charts: true });
  // the same command under faults (from the view's ⋯): said before it runs; started, the run's History follows it,
  // its verdicts filling in as they come, and keeps them; what broke is a diagnosis of the run like any other
  await act("run-try", "Try under faults…", "在故障下试验…");
  await app.waitFor("id:trial-plan", { timeout: 10000 });
  await stops.at("02e-trial-plan");
  await app.press("id:trial-start");
  await app.waitFor("id:trial-dialog", { state: "gone", timeout: 10000 });
  await app.waitFor("id:trial-progress", { timeout: 10000 });
  await stops.at("02f-trial-running", { now: true });
  await app.waitUntil(() => !app.shows("id:trial-cancel"), { timeout: 90000 });
  await app.waitFor("id:trial-again", { timeout: 20000 });
  await stops.at("02g-trial-done");
  // a trial's own run: its notice, the faults' moments on its shape, and the run over its clean run
  // (a long list of verdicts, Chinese's, has it under the fold: brought up, and pressed again)
  // (the trial's run can take longer than a press's wait to open: what is on screen decides the next step)
  for (let n = 0; n < 6 && !app.shows("id:trial-note"); n++) {
    if (app.shows("id:trial-slowdown")) {
      await app.press("id:trial-slowdown");
      await app.waitFor("id:trial-note", { timeout: 5000 }).catch(() => {});
    } else if (app.shows("id:history-pane")) {
      await scroll(app, "id:history-pane", 300);
    }
    // (what is on screen next: the verdict to press, or the trial's run)
    await app.waitUntil(() => app.shows("id:trial-note") || app.shows("id:trial-slowdown"), { timeout: 1000 }).catch(() => {});
  }
  await app.waitFor("id:trial-note", { timeout: 20000 });
  await stops.at("02i-trial-run");
  // the run under faults over its clean run, on its Time pane: the committed run's slowdown trial, opened as the
  // tour's was, from the run's History
  await fixture();
  await app.press("id:run-pane-mode-runs");
  await app.waitFor("id:trial-slowdown", { timeout: 10000 });
  await app.press("id:trial-slowdown");
  await app.waitFor("id:trial-note", { timeout: 20000 });
  await app.press("id:run-pane-mode-time");
  await app.waitFor("id:time-pane");
  await stops.at("02j-trial-time", { charts: true });
  await app.press("id:trial-open-clean");
  await app.waitFor("id:trial-note", { state: "gone", timeout: 20000 });
  await app.waitFor("id:run-summary", { timeout: 10000 });
  // the program's output lined up with what it did, beside its operations, on Output (the committed run kept its output)
  await app.press("id:run-pane-mode-output");
  await app.waitFor("id:output", { timeout: 5000 }).catch(() => {
    throw new Error("the committed run has no output to line up beside its operations (tests/fixtures/runs)");
  });
  await stops.at("02k-output");
  // In a short window the header folds to its command while the board is scrolled away from its top: its figures
  // come back at the top, which the strip's first group reaches (its head at the top), else a long scroll up (a
  // gesture begun over a table moves nothing: four tries)
  const figures = async (id: string) => {
    if (app.shows(`id:signal-${id}`)) return;
    const first = GROUPS.find((g) => app.shows(`id:board-groups-${g}`));
    if (first) {
      await app.press(`id:board-groups-${first}`);
      await stops.settle();
    }
    for (let n = 0; n < 4 && !app.shows(`id:signal-${id}`); n++) await scroll(app, "id:time-pane", -20000);
    await stops.settle();
  };
  // the run's own view (the committed run, its clean run): what failed over its time, and the first byte against
  // the rest
  await go("runs");
  await app.waitFor("id:run-summary", { timeout: 10000 });
  await app.press("id:signal-errors");
  await app.waitFor("id:time-pane");
  await align("id:chart-errors");
  await pin("id:chart-errors", 16);
  await stops.at("02c-errors", { charts: true });
  await figures("latency");
  await app.press("id:signal-latency");
  // (the committed run has a large object: its first byte against the rest has a chart; the board builds it as it
  // comes into view)
  await align("id:chart-firstByte");
  await stops.at("02d-first-byte", { charts: true });

  await go("runs");
  // (back on Operations: the example opens on the pane the run was left on, and has no History of its own)
  await app.press("id:run-pane-mode-operations");
  await app.waitFor("id:operations", { timeout: 10000 });
  const wal = v.lang ? "text:查找最新的 WAL：探测了编号 1–128" : "text:looked for the newest WAL: probed ids 1–128";
  // the example, from its one door after the welcome: the palette (read off the interface's thread: there once its
  // header is; the example opened from its row when the list's settling undid the press)
  await fromPalette("example", "Open the example", "打开示例");
  // (a press the list's settling undid: the example opened from its row instead)
  if (!(await app.waitFor(wal, { timeout: 5000 }).then(() => true, () => false))) {
    await openRow("gen-slatedb", "gen-slatedb s3://slate");
    await app.press("id:run-pane-mode-operations");
    await app.waitFor(wal, { timeout: 10000 });
  }
  await stops.at("03-run");
  await app.press(v.lang ? "text:查找最新的 WAL：探测了编号 1–128" : "text:looked for the newest WAL: probed ids 1–128");
  await app.waitFor("id:inspector");
  // (the operation's chart of its requests draws itself in: shot once drawn)
  await stops.at("03b-operation", { charts: true });
  // a narrow window's inspector comes in from the edge, its requests under the fold
  if (width < 1000) await scroll(app, "id:inspector-scroll", 400);
  await app.press("id:op-request-0");
  await app.waitFor("id:record-detail");
  // (a narrow window's inspector, scrolled to its requests, back at its start: where a drag stops differs run to run)
  if (width < 1000) await scroll(app, "id:inspector-scroll", -5000).catch(() => {});
  await stops.at("03c-request");
  await app.press("id:inspector-close");
  // the operations narrowed to a kind of request (the example has no finding to narrow them: SlateDB rewrites what
  // it lists and probes keys that are not there)
  // (a kind's row of the Time pane's table by kind)
  await app.press("id:run-pane-mode-time");
  await reach(app, "id:by-operation");
  await app.press("id:by-operation >> text:PutObject");
  await app.waitFor("id:operations");
  await app.waitFor("id:clear-filter");
  await stops.at("03d-filtered");
  await app.press("id:clear-filter");
  // why slow: Group by, in the one place it is, the table by kind's title: the requests by prefix
  await app.press("id:run-pane-mode-time");
  await reach(app, "id:group-by");
  await chooseFrom(() => app.press("id:group-by"), v.lang ? "前缀" : "Prefix");
  await reach(app, "id:by-group");
  await pin("id:by-group", 120);
  await stops.at("03e-group-by");
  await app.press("id:run-pane-mode-operations");
  await app.waitFor("id:operations");
  // a slice pressed on the run's shape: on the strip over the operations, or, in a window too short for the
  // strip (under the kit's BREAK.short, 600, the operations keep its room), on the same shape on the Time pane
  const strip = height >= 600 ? "id:run-shape" : "id:time-shape";
  if (strip === "id:time-shape") {
    await app.press("id:run-pane-mode-time");
    await app.waitFor("id:time-pane");
    // (under what the time was spent on and what the program was doing)
    await reach(app, strip);
  }
  await app.waitFor(strip);
  // (the shape drawn where it will stay: pressed where the picture shows it)
  await stops.settle();
  await app.hover(strip);
  await app.press(strip);
  await stops.at("03f-slice", { hovered: true });
  // (a press on the Time pane's shape starts a stretch: let go before the board's picture)
  if (app.shows("id:zoom-reset")) await app.press("id:zoom-reset");
  await app.press("id:run-pane-mode-time");
  await app.waitFor("id:time-pane");
  // the board's charts draw themselves in: the picture is of them drawn
  await stops.at("03g-time", { charts: true });
  // a slice chosen on the strip is the Time pane's too (its one chip): let go, the charts below are of the whole run
  // (the shape's middle may be a slice where no request began: then none was chosen)
  if (app.shows("id:clear-filter")) await app.press("id:clear-filter");
  // further down the Time pane, each stop its chart by id, placed under the board's strip: every request (each kind
  // over time beside it), the distribution, where the time was spent, the prefixes against S3's limit, and the flows at
  // the board's end
  await boardTo("id:chart-scatter", "latency");
  await stops.at("03h-requests", { charts: true });
  await boardTo("id:chart-distribution", "latency");
  await stops.at("03i-distribution", { charts: true });
  await boardTo("id:chart-spent", "latency");
  await stops.at("03j-spent", { charts: true });
  await boardTo("id:chart-prefixes", "where");
  await stops.at("03k-prefixes", { charts: true });
  // (no stop at "What did the run cost, and when?": the tour's run cost under a cent, which that chart does not draw
  // (34.7), so a walk to it went to the board's end each time, minutes on macOS (39.0))
  await boardTo("id:flows-chart", "where").catch(async (e) => {
    // (what the pane showed instead, for a tour that did not find it)
    await stops.at("03l-flows-missing");
    throw e;
  });
  await stops.at("03l-flows", { charts: true });
  // a signal pressed in the header brings its chart into view: latency's bands, then bytes each way (`figures`: the
  // header's figures back, the board at its top)
  await figures("latency");
  await app.press("id:signal-latency");
  await stops.at("03m-latency", { charts: true });
  // bytes, from the header's line of figures, the board at its top (should a narrow pane's line have no room for it,
  // the sidebar is put away for it, and taken back after; putting it away moves the board, so it goes back to its top)
  // (and the header's figures shown, should a table have kept the wheel: latency's is in every pane's line)
  const top = async () => {
    await scroll(app, "id:time-pane", -10000);
    await stops.settle();
    await figures("latency");
  };
  await top();
  const narrow = !app.shows("id:signal-bytes");
  if (narrow) {
    await app.keyboard.press("mod+b");
    await app.waitFor("id:sidebar", { state: "gone" });
    await stops.hold();
    await stops.settle();
    await top();
  }
  await app.waitFor("id:signal-bytes").catch(() => {
    throw new Error("the bytes signal is not in the run's header, the sidebar put away: its chart cannot be opened from it");
  });
  await app.press("id:signal-bytes");
  await stops.hold();
  await stops.at("03n-bytes", { charts: true });
  // (errors from the same header, before the sidebar comes back: its return lays the pane out anew)
  await figures("errors");
  await app.press("id:signal-errors");
  await stops.hold();
  await stops.at("03o-errors", { charts: true });
  if (narrow) {
    await app.keyboard.press("mod+b");
    await app.waitFor("id:sidebar");
    await stops.hold();
  }
  // the same program run twice, before and after its fix: did it work? The committed run after it, on its History,
  // against the one before (the headline's since pressed where it is shown, else the History tab)
  await fixture();
  if (app.shows("id:since-run")) await app.press("id:since-run");
  else await app.press("id:run-pane-mode-runs");
  await app.waitFor("id:history-pane", { timeout: slow(10000) });
  await app.waitFor("id:run-change", { timeout: 10000 });
  // (the two runs' profiles arrive after the change: a picture taken at once showed the charts empty)
  await app.waitFor("id:compare-by-kind", { timeout: 10000 });
  await stops.at("03p-compare", { charts: true });
  await app.press("id:run-pane-mode-operations");

  // will it work on another store: On another store… (in ⋯) says what its replay would send first
  await app.waitFor("id:run-more", { timeout: 10000 });
  await act("run-another", "On another store…", "在另一个存储上…");
  await app.waitFor("id:replay-plan", { timeout: 10000 });
  await stops.at("03q-replay-plan");
  await app.press("id:replay-cancel");
  await app.waitFor("id:replay-plan", { state: "gone" });

  // a Python program's run whose own time is known (two committed ones, the later with a shorter sleep): where the
  // time went and the run over time, what sent the requests, which step moved, what the changes would save
  await openRow("etl.py", "etl.py");
  await app.press("id:run-pane-mode-time");
  await app.waitFor("id:time-pane");
  await stops.at("03r-whole", { charts: true });
  await boardTo("id:critical-chart", "whole");
  await stops.at("03u-critical", { charts: true });
  await boardTo("id:order-chart", "whole");
  await stops.at("03w-order", { charts: true });
  await boardTo("id:data-chart", "data");
  await stops.at("03x-data", { charts: true });
  await boardTo("id:paths-chart", "whole");
  await stops.at("03s-paths", { charts: true });
  await boardTo("id:steps-chart", "whole");
  await stops.at("03t-steps", { charts: true });
  await boardTo("id:resources-chart", "traffic");
  await stops.at("03v-resources", { charts: true });
  // a program that deletes before it writes, and marks before all is there: the order it published in, and what the
  // object its readers look at went through
  await openRow("publish.py", "publish.py");
  await app.press("id:run-pane-mode-time");
  await app.waitFor("id:time-pane");
  await boardTo("id:publishing-chart", "data");
  await stops.at("03y-publish", { charts: true });
  await boardTo("id:over-chart", "data");
  await stops.at("03z-history", { charts: true });
  // what an agent said of it, each claim held to the recording (a short window has no room for the line)
  await app.press("id:run-pane-mode-operations");
  await stops.settle();
  if (app.shows("id:review-line")) {
    await app.press("id:review-line");
    await app.waitFor("id:claim-2", { timeout: 5000 });
    await stops.at("03z8-review");
    await app.keyboard.press("escape");
    await app.waitFor("id:claim-0", { state: "gone", timeout: 5000 });
  }
  // what an agent would be given, seen before it goes
  if (app.shows("id:review-ask")) {
    await app.press("id:review-ask");
    await app.waitFor("id:review-about", { timeout: 10000 });
    await stops.at("03z9-ask");
    await app.press("id:review-close");
    await app.waitFor("id:review-about", { state: "gone", timeout: 5000 });
  }
  // a program that reads a listing, the manifests it shows, and the files they name: where its keys came from
  await openRow("catalog.py", "catalog.py");
  await app.press("id:run-pane-mode-time");
  await app.waitFor("id:time-pane");
  await boardTo("id:origins-chart", "whole");
  await stops.at("03z2-origins", { charts: true });
  // a program whose deletes are refused and that goes on, and whose lines write over each other's objects
  await openRow("ingest.py", "ingest.py");
  await app.press("id:run-pane-mode-time");
  await app.waitFor("id:time-pane");
  await boardTo("id:over-chart", "data");
  await stops.at("03z3-over", { charts: true });
  // what its answer rests on: a claim taken as done, a file nobody else may write
  await boardTo("id:premises-chart", "data");
  await stops.at("03z1-premises", { charts: true });
  await boardTo("id:aftermath-chart", "errors");
  await stops.at("03z4-aftermath", { charts: true });
  // a program that follows a folder by how many it has read, and adds up in one object: how long what its answer
  // rests on had to hold, what came and was never read, and how much of what it listed it used
  await openRow("orders.py", "orders.py");
  await app.press("id:run-pane-mode-time");
  await app.waitFor("id:time-pane");
  await boardTo("id:lineage-chart", "data");
  await stops.at("03z5-lineage", { charts: true });
  await boardTo("id:came-chart", "data");
  await stops.at("03z6-came", { charts: true });
  await boardTo("id:taken-chart", "data");
  await stops.at("03z7-taken", { charts: true });
  await app.press("id:run-pane-mode-operations");

  await go("store");
  // the buckets are listed from the store: there when the listing is in
  await app.waitFor("id:bucket-demo", { timeout: 10000 });
  await stops.at("04-store");
  await app.press("id:bucket-demo");
  await app.waitFor("text:README.md", { timeout: 10000 });
  // the cards fill in as their scans finish: once Activity's button (there while sonde is at work) has gone
  await app.waitFor("id:activity-open", { state: "gone", timeout: 15000 });
  await stops.at("04b-objects");
  await app.press("text:README.md");
  await app.waitFor("id:object-detail");
  await stops.at("04c-object");
  await app.press("id:store-section-multipart");
  await app.waitFor("id:lifecycle-verdict", { timeout: 10000 });
  await stops.at("04d-uploads");
  // a change to the store: the plan, and its confirmation (two uploads: a plain confirm, typed only above 100)
  await app.press("id:plan-abort");
  await app.waitFor("id:confirm-dialog");
  await stops.at("04e-confirm");
  await app.press("id:confirm-cancel");
  await app.waitFor("id:confirm-dialog", { state: "gone" });
  // a key's versions over time, from the objects: a deleted key lists nowhere, so the filter that finds none
  // offers its versions by its name
  await app.press("id:store-section-browse");
  await app.waitFor("text:README.md", { timeout: 10000 });
  await app.type("id:listing-filter", "config/app.yaml");
  await app.waitFor("id:versions-of", { timeout: 10000 });
  await stops.at("04ea-no-match");
  await app.press("id:versions-of");
  await app.waitFor("id:timeline", { timeout: 10000 });
  await stops.at("04f-versions");
  await app.press("id:detail-close");
  await app.clear("id:listing-filter");
  // a section's commands in the palette, each with its shortcut
  await app.keyboard.press("mod+k");
  await app.waitFor("id:palette-command");
  await stops.at("04fa-palette-objects");
  await app.keyboard.press("Escape");
  await app.waitFor("id:palette-command", { state: "gone" });
  // why the bucket is this big
  await app.press("id:store-section-capacity");
  await app.waitFor("id:du-findings", { timeout: 15000 });
  await stops.at("04g-capacity", { charts: true });

  await app.keyboard.press("mod+shift+a");
  await app.waitFor("id:activity");
  await stops.at("05-activity");
  await app.press("id:activity-close");

  // Settings: a window of their own
  await app.keyboard.press("mod+,");
  await app.waitFor("id:screen-settings-area");
  await app.press("id:tab-settings");
  await stops.at("05b-settings", { settings: true });
  await app.press("id:tab-endpoints");
  await stops.at("05c-endpoints", { settings: true });
  await app.press("id:add-endpoint");
  await app.waitFor("id:endpoint-form");
  // the form is a card in place: there once its foot is
  await app.waitFor("id:ep-save");
  await stops.at("05d-endpoint-form", { settings: true });
  await app.press("id:ep-cancel");
  await app.window("settings").pressClose();
  // (the keyboard goes to the focused window, and a moment passes between Settings' closing and the main one's
  // focus: "the window is gone" until then, 35.0's tours; past a second the toolbar's search is pressed instead,
  // which takes no focus)
  for (let n = 0; ; n++) {
    if (n === 10) {
      await app.press("id:palette");
      break;
    }
    if (await app.keyboard.press("mod+k").then(() => true, () => false)) break;
    await app.wait(100);
  }
  await app.waitFor("id:palette-command");
  await stops.at("06-palette");
  await app.type("id:palette-command", "nightly");
  await stops.at("06b-palette-search");
}
