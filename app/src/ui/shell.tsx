// The window's chrome: a title bar of the app's own (the toolbar), the
// sidebar with the places and the current place's list, and the
// application's menus.

import { accentColor, appInfo, computed, effect, ErrorBoundary, type JSX, openUrl, platform, setTheme, signal, Storage, Text, View, type ViewRef } from "nsh";
import { Button as BaseButton, Select, Toolbar as ToolbarGroup } from "nsh/base";
import { focusedWindow, type MenuItem, type WindowRef } from "nsh/desktop";
import { date } from "../format";
import { t } from "../i18n";
import { areaLabel, sectionLabel, vendorName } from "../labels";
import { api } from "../native";
import { running, workName } from "../run";
import { type Area, area, shellWidth, endpoint, endpoints, go, newRun, openRun, openRunFile, settings, runList, shownCommands, sideList, STORE_TABS, useEndpoint } from "../store";
import type { RunInfo } from "../types";
import { Icon, type IconName } from "./icon";
import { scrubCommand } from "./runview";
import { BREAK, Button, CONTROL, infoAlert, DOT, FOCUS, ICON, IconButton, Kbd, material, Notice, POPUP, POPUP_MOTION, popupMenu, PRESS, ROWS, Tip, TitleRow, TONE, WIDTH, SURFACE, TEXT } from "./kit";
import { glass } from "./material";
import { ActivityButton, activityOpen, runningJobs } from "./activity";
import { runName } from "./manage";
import { paletteOpen } from "./palette";
import theme from "../../theme.json";

const mac = platform.os === "macos";
/** The shell's shape on macOS and Linux (a Mac app's, libadwaita's split view): the sidebar the window's height, its
 * top strip holding its toggle (on macOS beside the window's buttons), the toolbar over the place only. Windows' toolbar
 * runs across the window over both. */
export const tallSidebar = mac || platform.os === "linux";

const SIDEBAR_KEY = "sidebar.open";
const wanted = signal(true);
/** Reads whether the user hid the sidebar: the app mounts once it is in, so a hidden sidebar never shows for a moment
 * in the first frame (Native Shell's storage answers at once, but after the frame a plain read would make). */
export async function restoreSidebar() {
  try {
    if ((await Storage.getItem(SIDEBAR_KEY)) === "false") wanted.set(false);
  } catch {
    // none kept: shown
  }
}
/** Whether the sidebar shows: the user's choice (⌘B), and only theirs. It holds
 * the places and the current place's list, so it never folds away by itself;
 * a pane with nothing to show without the list (a run or a bucket to choose)
 * offers to show it (`ShowSidebar`). */
export const sidebarOpen = () => wanted();
/** The toggle: it always toggles. */
export function toggleSidebar() {
  wanted.set(!wanted());
  void Storage.setItem(SIDEBAR_KEY, `${wanted()}`).catch(() => {});
}

/** Under an empty pane's words, while the sidebar is hidden: the list it waits on, a press away. */
export function ShowSidebar() {
  return (
    <If when={!sidebarOpen()}>
      <Button small variant="outline" icon="panel-left" label={t("sidebar.show")} shortcut="mod+b" onPress={toggleSidebar} testID="show-sidebar" />
    </If>
  );
}

export const AREA_ICON: Record<Area, IconName> = { runs: "list-clock", store: "database", activity: "activity", settings: "settings" };
export const AREA_KEY: Record<Area, string> = { runs: "mod+1", store: "mod+2", activity: "mod+shift+a", settings: "mod+," };

/** The newest runs, read again only as the list changes: a menu rebuilt for a place's check mark reads none. */
const recentRuns = computed<RunInfo[]>(() => runList().slice(0, 10));

/** The recent runs' files: what File › Open Recent's items open, which their labels alone do not say. */
export const recentPaths = () => recentRuns().map((r) => r.path).join("\n");

/** File › Open Recent: the newest runs, by the name the list gives them. */
function recentMenu(): MenuItem[] {
  const list = recentRuns();
  if (!list.length) return [{ label: t("timeline.empty"), disabled: true }];
  return list.map((s) => ({
    label: `${runName(s)} — ${date(s.created)}`,
    onSelect: () => {
      openRun.set(s.path);
      go("runs");
    },
  }));
}

/** Edit › Find's key: a place's own find (Buckets' filter) where it offers one. */
export const FIND = "mod+f";
/** File › Close Window's key. */
export const CLOSE = "mod+w";

/** What closing the main window does: the app sets it (closing it quits, asked first with something at work). */
let closeMain: () => void = () => {};
export function onCloseMain(f: () => void) {
  closeMain = f;
}
/** File › Close Window (⌘W, Ctrl+W): the window with the keyboard (Settings, a run's own); the main window's close is
 * the app's, as its close button's is. */
export function closeFocused() {
  let w: WindowRef | null = null;
  try {
    w = focusedWindow();
  } catch {
    // no windows here
  }
  if (!w || w.main) return closeMain();
  w.close();
}

/** The place's own find (a field it offers by ⌘F), when it offers one. */
const ownFind = () =>
  shownCommands()
    .flatMap((g) => g.list())
    .find((c) => c.shortcut === FIND && !c.disabled);

/** Edit › Find: what the place finds with (a field it offers by ⌘F); nothing where it offers none (no run open), as
 * its menu item is off then. The palette is ⌘K's and the toolbar's (39.0: a third way to it). */
export function find() {
  ownFind()?.run();
}

/** A command on screen by its id, as it is now: a menu item runs the newest of it, not the one it was built with. */
const shownCommand = (id: string) =>
  shownCommands()
    .flatMap((g) => g.list())
    .find((c) => c.id === id);

/** The place's menu (Run in Runs, Buckets in Buckets): the commands what is on screen offers (`offerCommands`), the
 * same list the palette shows and their keys run, each with its key; a group a separator from the next. Its Find
 * is Edit's. */
export function placeMenu(): { label: string; submenu: MenuItem[] } {
  const groups = shownCommands()
    .map((g) => g.list().filter((c) => c.shortcut !== FIND))
    .filter((l) => l.length > 0);
  const items: MenuItem[] = groups.flatMap((l, i) => [
    ...(i > 0 ? [{ type: "separator" } as const] : []),
    ...l.flatMap((c, j): MenuItem[] => [
      ...(c.separated && j > 0 ? [{ type: "separator" } as const] : []),
      { label: c.label, shortcut: c.shortcut, disabled: c.disabled, onSelect: () => shownCommand(c.id)?.run() },
    ]),
  ]);
  return { label: area() === "store" ? areaLabel("store") : t("menu.run"), submenu: items.length ? items : [{ label: area() === "store" ? t("menu.noBucket") : t("menu.noRun"), disabled: true }] };
}

/** Help: the documentation and where to say what went wrong; elsewhere than macOS (whose app menu has it) About. */
export function helpMenu(): { label: string; submenu: MenuItem[] } {
  return {
    label: t("menu.help"),
    submenu: [
      { label: t("menu.docs"), onSelect: () => void openUrl(DOCS_URL) },
      { label: t("menu.report"), onSelect: () => void openUrl(ISSUES_URL) },
      ...(mac ? [] : [{ type: "separator" } as const, { label: t("menu.about", { app: appInfo().name ?? "sonde" }), onSelect: () => void about() }]),
    ],
  };
}
/** Where sonde's documentation is, and where an issue is reported. */
export const DOCS_URL = "https://github.com/hxddh/sonde#readme";
export const ISSUES_URL = "https://github.com/hxddh/sonde/issues/new";

/** About, where the system has no About of its own (Windows, Linux): the app's name and version in the system's alert. */
function about() {
  const app = appInfo();
  return infoAlert({ title: app.name ?? "sonde", text: t("menu.version", { version: app.version ?? "" }) });
}

/** The application's menus: macOS's menu bar; the toolbar's menu button elsewhere. The place's own (`placeMenu`) and
 * Help are `withPlace`'s: their keys are the place's own (bound by `offerCommands`), never bound again. */
export function appMenus(open: (a: Area) => void, withPlace = true): { label: string; submenu: MenuItem[] }[] {
  const places: MenuItem[] = (["runs", "store"] as Area[]).map((a) => ({ label: areaLabel(a), shortcut: AREA_KEY[a], checked: area() === a, onSelect: () => open(a) }));
  // Buckets' sections, by the keys the palette gives them
  const sections: MenuItem[] = STORE_TABS.map((s, i) => ({ label: `${areaLabel("store")} › ${s === "browse" ? t("nav.objects") : sectionLabel(s)}`, shortcut: `mod+alt+${i + 1}`, when: "notEditing", onSelect: () => go(s) }));
  const findItem: MenuItem = { label: t("menu.find"), shortcut: FIND, disabled: !ownFind(), onSelect: find };
  return [
    {
      label: t("menu.file"),
      submenu: [
        { label: t("run.new"), shortcut: "mod+n", onSelect: newRun },
        { label: t("runs.openFile"), shortcut: "mod+o", onSelect: () => void openRunFile() },
        { label: t("runs.openRecent"), submenu: recentMenu() },
        { type: "separator" },
        { label: t("menu.close"), shortcut: CLOSE, onSelect: closeFocused },
        ...(mac ? [] : [{ type: "separator" } as const, { label: t("nav.settings"), shortcut: "mod+,", onSelect: () => open("settings") }, { type: "separator" } as const, { role: "quit", label: platform.os === "windows" ? t("menu.exit") : t("menu.quit") } as const]),
      ],
    },
    // (Edit, full screen and the Window menu: macOS's menu bar; elsewhere a field's own menu edits, Find is the place's
    // menu's first item, and the window's title bar has the rest)
    ...(mac ? [{ label: t("menu.edit"), submenu: [{ role: "undo" }, { role: "redo" }, { type: "separator" }, { role: "cut" }, { role: "copy" }, { role: "paste" }, { role: "selectAll" }, { type: "separator" }, findItem] as MenuItem[] }] : []),
    { label: t("menu.view"), submenu: [...places, { type: "separator" }, ...sections, { type: "separator" }, { label: t("nav.activity"), shortcut: "mod+shift+a", onSelect: () => open("activity") }, { label: t("menu.sidebar"), shortcut: "mod+b", checked: sidebarOpen(), onSelect: toggleSidebar }, ...(mac ? [{ role: "toggleFullScreen" } as const] : [])] },
    ...(withPlace ? [mac ? placeMenu() : { ...placeMenu(), submenu: [findItem, { type: "separator" } as const, ...placeMenu().submenu] }] : []),
    ...(mac ? [{ label: t("menu.window"), submenu: [{ role: "minimize" }, { role: "zoom" }] as MenuItem[] }] : []),
    ...(withPlace ? [helpMenu()] : []),
  ];
}

/** The endpoint everything talks to: a press anywhere on it opens the list (searchable), whose last row
 * manages them. */
const MANAGE = "\u0000manage";
export function EndpointSwitcher(props: { class?: string }) {
  const items = () => [...endpoints().map((e) => ({ value: e.id, title: e.name })), { value: MANAGE, title: t("endpoints.manage") }];
  const current = () => endpoints().find((e) => e.id === endpoint());
  return (
    <Select
      testID="endpoint-picker"
      accessibilityLabel={t("common.endpoint")}
      items={items()}
      value={endpoint()}
      searchable={endpoints().length > 5}
      onChange={({ value }) => {
        if (value === MANAGE) go("endpoints");
        else if (value) useEndpoint(value);
      }}
      offset={4}
      popupClass={`${SURFACE.switcherPopup} ${POPUP} ${POPUP_MOTION.class}`}
      popupStyle={glass()}
      popupStartingClass={POPUP_MOTION.starting}
      popupEndingClass={POPUP_MOTION.ending}
      itemClass={`group ${ROWS.popup}`}
      empty={<Text class={`px-2 py-2 ${TEXT.note}`}>{t("endpoints.noneYet")}</Text>}
      trigger={
        <View class={`${CONTROL.trigger} ${FOCUS} ${props.class ?? (shellWidth() >= BREAK.toolbar || !current() ? WIDTH.switcher : WIDTH.switcherTight)}`}>
          <Icon name="server" />
          <Text class={`min-w-0 shrink ${TEXT.body} line-clamp-1`}>{current()?.name ?? t("common.chooseEndpoint")}</Text>
          <Icon name="chevrons-up-down" size={ICON.small} />
        </View>
      }
      renderItem={(item) => {
        if (item.value === MANAGE)
          return (
            <View testID="manage-endpoints" class="flex-row items-center gap-2">
              <Icon name="settings" size={ICON.small} />
              <Text class={TEXT.note}>{item.title}</Text>
            </View>
          );
        const e = endpoints().find((x) => x.id === item.value);
        return (
          <View class="flex-row items-center gap-2">
            <View class="min-w-0 flex-1">
              <Text class="text-body text-popover-foreground line-clamp-1">{item.title}</Text>
              <Text class={`${TEXT.codeQuiet} line-clamp-1`}>{e?.url ?? ""}</Text>
            </View>
            <Text class={TEXT.meta}>{e ? vendorName(e) : ""}</Text>
          </View>
        );
      }}
    />
  );
}

/** The program running now: a pill that goes back to it. */
function RunningPill() {
  return (
    <If when={running()}>
      {(r) => (
        <BaseButton
          testID="running-pill"
          accessibilityLabel={t("run.running")}
          onPress={() => {
            if (r().path) openRun.set(r().path);
            go("runs");
          }}
          tooltip={<Tip text={scrubCommand(r().command) || workName(r())} />}
          class={`h-7 ${WIDTH.pill} flex-row items-center gap-2 rounded-(--radius) border border-primary/40 bg-primary/10 px-2 hover:bg-primary/15 ${FOCUS}`}
        >
          <View class={`${DOT} ${TONE.live.dot} motion-safe:animate-pulse`} />
          <Text class="text-small text-primary-text line-clamp-1">{workName(r())}</Text>
        </BaseButton>
      )}
    </If>
  );
}

/** The search field's stand-in: opens the command palette; an icon alone
 * in a narrow window. */
function SearchButton() {
  return (
    <If when={shellWidth() >= BREAK.toolbar} else={<IconButton testID="palette" icon="search" label={t("palette.open")} shortcut="mod+k" onPress={() => paletteOpen.set(true)} />}>
    <BaseButton
      testID="palette"
      accessibilityLabel={t("palette.open")}
      onPress={() => paletteOpen.set(true)}
      class={`${CONTROL.trigger} ${WIDTH.search} ${FOCUS}`}
    >
      <Icon name="search" />
      <Text class={`flex-1 ${TEXT.bodyQuiet}`}>{t("palette.open")}</Text>
      <Kbd keys="mod+k" />
    </BaseButton>
    </If>
  );
}

/** The sidebar's toggle: it always toggles, and it is a command, not a state (no pressed look while the sidebar
 * shows, as the platforms' own toggles have none). */
function SidebarToggle() {
  // (in the sidebar's strip its tip goes beside it: below, it covered Runs while the keyboard rested on it)
  return <IconButton icon="panel-left" label={t("menu.sidebar")} shortcut="mod+b" onPress={toggleSidebar} testID="toggle-sidebar" tipPlacement={tallSidebar ? "right" : "bottom"} />;
}

/** The window's title bar, drawn by the app (Native Shell's `TitleBar`): drags the window, and steps aside of the
 * system's controls where it meets them. */
export function Toolbar(props: { open: (a: Area) => void; extra?: JSX.Element }) {
  let menuButton: ViewRef | undefined;
  // (the sidebar's own strip holds its toggle, and on macOS the window's buttons, while it shows)
  const inSidebar = () => tallSidebar && sidebarOpen();
  return (
    <TitleRow testID="toolbar" class={`border-b border-border ${windowMaterial() && !tallSidebar ? "bg-toolbar/40" : "bg-toolbar"}`}>
      <If when={!inSidebar()}>
        <SidebarToggle />
      </If>
      <View class="min-w-0 flex-1" />
      {/* one stop of Tab, the arrows between its commands */}
      <ToolbarGroup accessibilityLabel={t("toolbar.label")} class="flex-row items-center gap-2">
      <RunningPill />
      <EndpointSwitcher />
      {/* sonde at work (a scan, a trial): its count, a press away from Activity; nothing while it rests */}
      <If when={runningJobs() > 0}>
        <ActivityButton onPress={() => (activityOpen() ? activityOpen.set(false) : go("activity"))} />
      </If>
      <SearchButton />
      <If when={!mac}>
        <IconButton
          testID="app-menu"
          icon={platform.os === "linux" ? "menu" : "ellipsis"}
          label={t("menu.menu")}
          hasPopup
          ref={(r) => (menuButton = r)}
          onPress={() => void popupMenu(appMenus(props.open).map((m) => ({ label: m.label, submenu: m.submenu })), menuButton)}
        />
      </If>
      </ToolbarGroup>
    </TitleRow>
  );
}

function Place(props: { area: Area; open: (a: Area) => void }) {
  const on = () => area() === props.area;
  // Runs pressed in Runs: a new run, its command bar (as ⌘N), said in its tip
  const anew = () => on() && props.area === "runs";
  return (
    <BaseButton
      testID={`nav-${props.area}`}
      accessibilityLabel={areaLabel(props.area)}
      selected={on()}
      onPress={() => (anew() ? newRun() : props.open(props.area))}
      tooltip={<Tip text={anew() ? t("run.new") : areaLabel(props.area)} shortcut={anew() ? "mod+n" : AREA_KEY[props.area]} />}
      class={`h-8 flex-row items-center gap-2 rounded-(--radius) px-2 ${mac ? "" : "hover:bg-sidebar-accent/50"} selected:bg-sidebar-accent ${PRESS.surface} ${FOCUS}`}
    >
      <Icon name={AREA_ICON[props.area]} tint={on() ? "sidebar-accent-foreground" : "muted-foreground"} />
      <Text class={on() ? "flex-1 text-body text-sidebar-accent-foreground" : "flex-1 text-body text-sidebar-foreground"}>{areaLabel(props.area)}</Text>
      <If when={props.area === "runs" && running()}>
        <View class={`${DOT} ${TONE.live.dot}`} />
      </If>
    </BaseButton>
  );
}


/** Whether the window's own material shows through the shell's chrome (the sidebar, and Windows' toolbar): macOS's
 * sidebar backdrop follows the system's appearance, so only while the app does too (a light or dark chosen in
 * Settings gets opaque surfaces there); Windows 11's Mica follows the app's (D-639). */
export const windowMaterial = () => (material && (settings()?.theme ?? "system") === "system") || platform.os === "windows";

/** Windows: the accent the user chose (Settings › Personalization › Colors) is the app's primary, focus and
 * selection colour, in the shade Windows gives it for the appearance shown; the theme's own blue where it has none
 * (D-639). */
export function followAccent() {
  if (platform.os !== "windows") return;
  let ours = false;
  effect(() => {
    const a = accentColor();
    if (!a) {
      if (ours) setTheme(null);
      ours = false;
      return;
    }
    // (the selection a wash of it over the rows, stronger on dark); an accent too faint for text on a mode's surfaces
    // (yellow on light, below 3:1) leaves that mode its own primary, and one too faint for words its own
    // `primary-text`
    const vars = (mode: "light" | "dark") =>
      (["background", "card"] as const).every((s) => contrast(luminance(a), surfaceLuminance(theme.cssVars[mode][s])) >= 3)
        ? {
            primary: a,
            "primary-foreground": readableOn(a),
            ring: a,
            ...((["background", "card"] as const).every((s) => contrast(luminance(a), surfaceLuminance(theme.cssVars[mode][s])) >= 4.5) ? { "primary-text": a } : {}),
          }
        : {};
    setTheme({ cssVars: { ...theme.cssVars, light: { ...theme.cssVars.light, ...vars("light"), selection: `${a}29` }, dark: { ...theme.cssVars.dark, ...vars("dark"), selection: `${a}47` } } });
    ours = true;
  });
}

/** A `#rrggbb[aa]` colour's channels, 0 to 1. */
const rgb = (hex: string) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255);
/** A `#rrggbb[aa]` colour's relative luminance (WCAG). */
function luminance(hex: string) {
  const lin = rgb(hex).map((c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
  return 0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2];
}
/** A theme surface's relative luminance: its `oklch(L …)` is a near-grey, whose luminance is L³. */
const surfaceLuminance = (oklch: string) => Number(/oklch\(\s*([\d.]+)/.exec(oklch)?.[1] ?? 1) ** 3;
/** Two luminances' contrast ratio (WCAG). */
const contrast = (a: number, b: number) => (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
/** The theme's light or dark text, whichever reads better on `hex` (a light accent in dark mode takes dark text). */
function readableOn(hex: string) {
  const lum = luminance(hex);
  // (white's contrast against the accent's, against near-black's)
  return 1.05 / (lum + 0.05) >= (lum + 0.05) / 0.06 ? "#fcfcfc" : "#1c1f24";
}

export function Sidebar(props: { open: (a: Area) => void }) {
  return (
    <If when={sidebarOpen()}>
      <View testID="sidebar" class={`flex-1 ${windowMaterial() ? "bg-sidebar/40" : "bg-sidebar"} ${tallSidebar ? "" : "pt-3"}`}>
        {/* the window's height (macOS, Linux): the title bar's room at its top holds the sidebar's toggle, on macOS
            after the window's buttons (it drags the window, as the toolbar does) */}
        {tallSidebar ? (
          <TitleRow testID="sidebar-strip">
            <SidebarToggle />
          </TitleRow>
        ) : null}
        {/* the places: one stop of Tab, ↑ and ↓ between them */}
        <ToolbarGroup axis="vertical" accessibilityLabel={t("sidebar.places")} class="shrink-0 gap-1 px-2">
          <Place area="runs" open={props.open} />
          <Place area="store" open={props.open} />
        </ToolbarGroup>
        {/* under them, the place's own list: its runs, its buckets */}
        <Each of={sideList() ? [sideList()!] : []} key={(l) => l.key}>
          {(l) => (
            <View class="min-h-0 flex-1 pt-3">
              <View class="mx-3 h-px shrink-0 bg-border" />
              {/* a list that fails to draw says why, here: the place's own boundary does not hold it */}
              <View class="min-h-0 flex-1">
                <ErrorBoundary
                  fallback={(error, reset) => (
                    <View class="p-3">
                      <Notice tone="error" text={error instanceof Error ? error.message : `${error}`} testID="sidebar-error">
                        <Button small variant="outline" label={t("error.retry")} onPress={reset} />
                      </Notice>
                    </View>
                  )}
                >
                  {l().render()}
                </ErrorBoundary>
              </View>
            </View>
          )}
        </Each>
      </View>
    </If>
  );
}
