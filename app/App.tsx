// sonde: two places — Runs and Buckets — with Settings in a window of their
// own, Activity from the edge, and a command palette over everything. The
// window has a sidebar and the place beside it.

import { appInfo, batch, effect, keymap, mount, platform, setColorScheme, signal, Text, UrlScheme, View } from "nsh";
import { ResizablePanel, ResizablePanelGroup } from "nsh/base";
import { Application, currentWindow, Menu, type MenuItem } from "nsh/desktop";
import { Welcome } from "./src/screens/Welcome";
import { t } from "./src/i18n";
import { endForQuit, followNotifications, quitWords, running } from "./src/run";
import { Runs } from "./src/screens/Runs";
import { StoreArea } from "./src/screens/StoreArea";
import { type Area, area, areaOf, bucket, endpoints, go, init, openDropped, openLaunch, openLink, openSystemFiles, wouldOpen, openRun, report, runList, shellHeight, shownRun, setOverlay, settings, shellWidth, STORE_TABS } from "./src/store";
import { openSettingsWindow, SettingsBody } from "./src/screens/SettingsWindow";
import { Activity, activityAnchor, activityOpen, atWork, runningJobs, watchJobs } from "./src/ui/activity";
import { BREAK, confirmAlert, oneAtATime, PANE, Recoverable, SidePanel, SPLIT_HANDLE, TEXT, Title, windowFace } from "./src/ui/kit";
import { rememberedSize, restoreSizes } from "./src/ui/sizes";
import { Palette, paletteOpen } from "./src/ui/palette";
import { appMenus, find, FIND, followAccent, onCloseMain, recentPaths, restoreSidebar, Sidebar, sidebarOpen, tallSidebar, Toolbar, windowMaterial } from "./src/ui/shell";
import { Toaster } from "./src/ui/toast";
import { runName } from "./src/ui/manage";

/** The app's name, as it was built (nsh.json's `name`). */
const APP = appInfo().name ?? "";

/** A run opened while there is no endpoint yet (a file, the example): Runs shows it rather than the welcome. */
const runOpened = signal(false);
effect(() => {
  if (openRun()) runOpened.set(true);
});

/** What the window shows: the area, and whether it welcomes instead (no endpoint yet, and no run opened). A
 * place is drawn afresh when it changes, inside a boundary of its own. */
const view = () => `${area()}|${endpoints().length === 0 && (area() === "store" || !runOpened())}`;

function screen(a: Area, welcome: boolean) {
  if (welcome && (a === "runs" || a === "store")) return <Welcome />;
  switch (a) {
    case "runs":
      return <Runs />;
    case "store":
      return <StoreArea />;
    case "settings":
      return <SettingsBody />;
    case "activity":
      return <Activity />;
  }
}

/** The main window's title: the run on screen, or the bucket, then the app's name; the app's name alone otherwise. */
function windowTitle(): string {
  const run = area() === "runs" ? shownRun() : null;
  const info = run ? runList().find((s) => s.path === run) : null;
  const name = info ? runName(info) : area() === "store" ? bucket() : null;
  return name ? t("app.windowTitle", { name, app: APP || "sonde" }) : APP || "sonde";
}

/** Goes to a place. */
const open = (a: Area) => go(a);

function Shell() {
  // a program or a job at work shows on the Dock's icon and the taskbar button
  const win = currentWindow();
  // the window's material (nsh.json's `backdrop`) shows through macOS's sidebar only: on Windows, whose fills are
  // opaque, the system draws none (Mica under them would never be seen)
  if (platform.os === "windows") win.set({ backdrop: "none" });
  watchJobs();
  effect(() => win.set({ progress: atWork() ? { state: "indeterminate" } : null }));
  // the window's title is what it shows (the run, the bucket), as the Window menu, the window switcher, the taskbar
  // and a screen reader name it; the title bar itself is the app's, and shows none
  effect(() => win.set({ title: windowTitle() }));
  // closing the window quits, on every platform (its Settings and run windows with it): with something at work, asked
  // first, as quitting is
  try {
    win.set({ closeOnPress: false });
    win.on("closePress", () => void quitAsked().then((yes) => yes && quitNow()));
    // the Dock's icon, a later launch: the window, back from the Dock or from behind the others
    Application.on("reopen", () => win.focus());
  } catch {
    // no windows here
  }
  // Settings open in a window of their own, Activity from the edge: neither is a place here
  setOverlay((s) => {
    const a = areaOf(s);
    if (a === "settings") {
      try {
        openSettingsWindow();
      } catch (e) {
        report(e);
      }
      return true;
    }
    if (a === "activity") {
      activityOpen.set(true);
      return true;
    }
    // (a bucket's tools are sections of Buckets: the place itself)
    return false;
  });
  return (
    // the window's own material (macOS's sidebar backdrop, Windows' Mica) shows through the sidebar
    <View
      testID="shell"
      class={`flex-1 ${windowMaterial() ? "" : "bg-background"} ${windowFace()}`}
      onLayout={(e) => batch(() => (shellWidth.set(e.bounds.size.width), shellHeight.set(e.bounds.size.height)))}
      // a .sonde file dropped anywhere on the window opens it; while one is over it, it says so
      onFileDrop={(e) => {
        dragging.set(null);
        openDropped(e.uris);
      }}
      // what the drag carries is known before the drop: the hint says what will open, and what will not
      onFileDragEnter={(e) => dragging.set(wouldOpen(e.uris))}
      onFileDragLeave={() => dragging.set(null)}
    >
      {/* the toolbar across the window (Windows); on macOS and Linux over the place only, the sidebar running the
          window's height with its toggle (and on macOS the window's buttons) in it */}
      {tallSidebar ? null : <Toolbar open={open} />}
      {/* the sidebar and the place: a split, the sidebar's width the user's (kept) */}
      <ResizablePanelGroup class="min-h-0 flex-1" handleClass={SPLIT_HANDLE} handleAccessibilityLabel={t("sidebar.resize")}>
        <ResizablePanel fixed visible={sidebarOpen()} size={shellWidth() < BREAK.toolbar ? Math.min(sidebarWidth.size(), PANE.sidebarNarrow) : sidebarWidth.size()} minSize={PANE.sidebarLeast} maxSize={PANE.sidebarMost} onResize={sidebarWidth.onResize}>
          <Sidebar open={open} />
        </ResizablePanel>
        <ResizablePanel minSize={PANE.mainLeast} class="min-w-0 bg-background">
          {tallSidebar ? <Toolbar open={open} /> : null}
          {/* rebuilt per area: screens own their jobs, cancelled when they go */}
          <Each of={[view()]} key={(x) => x}>
            {(x) => <Recoverable>{screen(x().split("|")[0] as Area, x().split("|")[1] === "true")}</Recoverable>}
          </Each>
        </ResizablePanel>
      </ResizablePanelGroup>
      <SidePanel open={activityOpen()} onClose={() => activityOpen.set(false)} label={t("nav.activity")} returnFocus={() => activityAnchor}>
        <Activity onClose={() => activityOpen.set(false)} />
      </SidePanel>
      <Palette />
      <If when={dragging()}>
        {(d) => (
          <View testID="drop-hint" class={`absolute inset-3 items-center justify-center gap-1 rounded-(--radius-card) border-2 border-dashed bg-background/80 ${d().opens > 0 || d().opens + d().others === 0 ? "border-ring" : "border-border"}`}>
            <Title center>{d().opens > 0 ? t("app.dropOpens", { n: d().opens }) : d().others > 0 ? t("app.dropNothing") : t("app.dropHint")}</Title>
            <Text class={TEXT.note}>{d().opens > 0 && d().others > 0 ? t("app.dropSkips", { n: d().others }) : t("app.dropKinds")}</Text>
          </View>
        )}
      </If>
      <Toaster />
    </View>
  );
}

// --- menus, shortcuts, window -------------------------------------------------

function installMenus() {
  // the menus are set again only when what they say changes (a run's figures growing each second change none)
  let said = "";
  effect(() => {
    const menus: (MenuItem | false)[] = [
      platform.os === "macos" && {
        label: APP,
        submenu: [{ role: "about" }, { type: "separator" }, { label: t("menu.settings"), shortcut: "mod+,", onSelect: () => open("settings") }, { type: "separator" }, { role: "hide" }, { role: "hideOthers" }, { role: "showAll" }, { type: "separator" }, { role: "quit" }],
      },
      ...appMenus(open),
    ];
    const now = JSON.stringify(menus) + recentPaths();
    if (now === said) return;
    said = now;
    Menu.setApplicationMenu(menus);
  });
  // closing the main window from the menu (⌘W) is closing it as its own button does
  onCloseMain(() => void quitAsked().then((yes) => yes && quitNow()));
  // (the places, ⌘K, ⌘B, ⌘O, ⌘N, ⌘W, ⌘F are the menus' own shortcuts: bound there, once, and they reach every window
  // on macOS and, from Native Shell 0.10, Linux. Windows keeps them bound here too, heard before the menu's so nothing
  // runs twice, until a Windows run shows the menu's own reach a window whose title bar is the app's (D-556). The
  // place menu's are its commands' own, bound by offerCommands)
  if (platform.os === "windows") keymap.bind(Object.fromEntries([...menuKeys(appMenus(open, false)), [FIND, find] as [string, () => void]]), { scope: "app" });
  // the palette's key, the toolbar's field its other way (no menu item: 38.0 had File › Search, a third)
  keymap.bind({ "mod+k": () => paletteOpen.set(!paletteOpen()) }, { scope: "app" });
  // Buckets' sections, in their row's order; not while typing, where Windows reports AltGr
  // (which types `²`, `{`, `~` on many layouts) as Ctrl+Alt
  keymap.bind(Object.fromEntries(STORE_TABS.map((s, i) => [`mod+alt+${i + 1}`, () => go(s)])), { when: "notEditing" });
}

/** The shortcuts of `menus`' items, each with what it does (those bound with a `when` of their own left out). */
function menuKeys(menus: { submenu: MenuItem[] }[]): [string, () => void][] {
  return menus.flatMap((m) => m.submenu.flatMap((i) => ("shortcut" in i && i.shortcut && "onSelect" in i && i.onSelect && !("when" in i && i.when) ? [[i.shortcut, i.onSelect] as [string, () => void]] : [])));
}

/** Whether to quit: at once with nothing at work, else as the user answers (a program, a trial, a recording, sonde's
 * jobs would be ended); null while that question is open already (close or Quit pressed again). */
const quitAsked = async (): Promise<boolean | null> => !atWork() || askQuit();
const askQuit = oneAtATime(() => {
  const r = running();
  // (the one place the question is asked; quitWords words it)
  return confirmAlert(r ? quitWords(r) : { title: t("app.quitJobs", { n: runningJobs() }), text: t("app.quitJobsText"), commit: t(platform.os === "windows" ? "menu.exit" : "menu.quit") });
});

/** Ends what is at work, its run written whole, then quits. */
const quitNow = () => void endForQuit().finally(() => Application.quit());

/** The sidebar's width, as the user left it. */
const sidebarWidth = rememberedSize("sidebar.list", 272);

/** A file is being dragged over the window. */
const dragging = signal<{ opens: number; others: number } | null>(null);

function App() {
  init();
  // links into the app (a shared page, the docs) and a pressed notification
  try {
    UrlScheme.on("open", ({ url }) => openLink(url));
  } catch {
    // no links here
  }
  // sonde runs once (nsh.json's `singleInstance`): a second launch brings this window
  // forward and hands over what it was asked to open
  try {
    Application.on("secondInstance", ({ args, cwd }) => openLaunch(args, cwd));
    // a .sonde file opened from the system (a double click, Open With, a drop on the app's
    // icon; nsh.json's `fileTypes`): as one dropped on the window, the launch's own included
    Application.on("openFiles", ({ paths }) => openSystemFiles(paths));
    // the user quits (the Quit item, its key, the Dock): with something at work, asked first; then the program being
    // recorded is ended and its run written whole, however long that takes, and the app quits (Native Shell's quit
    // request)
    Application.on("quitRequest", () => void quitAsked().then((yes) => (yes ? quitNow() : yes === false && Application.cancelQuitRequest())));
    // the system ends the app (logging out, shutting down) without asking: the same, in the 200 ms it waits
    Application.on("quit", () => endForQuit());
  } catch {
    // a host that is not the app's own (a test runner)
  }
  followNotifications((path) => {
    openRun.set(path);
    go("runs");
  });
  effect(() => {
    const theme = settings()?.theme ?? "system";
    setColorScheme(theme === "light" || theme === "dark" ? theme : "system");
  });
  followAccent();
  installMenus();
  return <Shell />;
}

// the layout the user left (the sidebar hidden or shown, the splits' widths) is read first: the first frame is drawn at
// it, and nothing moves a moment after the window shows
void Promise.all([restoreSidebar(), restoreSizes()]).finally(() => mount(App));
