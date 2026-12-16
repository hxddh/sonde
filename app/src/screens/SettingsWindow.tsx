// Settings, in a window of their own on the desktops (⌘, / Ctrl+,): how
// sonde behaves and the endpoints it knows.

import { effect, platform, Text, View } from "nsh";
import { currentWindow, Window } from "nsh/desktop";
import { t } from "../i18n";
import { laidOutAtOwnSize } from "../ui/windows";
import { sectionLabel } from "../labels";
import { SETTINGS_TABS, type SettingsTab, settingsTab } from "../store";
import { Icon, type IconName } from "../ui/icon";
import { PageTab, PageTabs, Segmented, TEXT, WIDTH, windowFace } from "../ui/kit";
import { Toaster } from "../ui/toast";
import { Endpoints } from "./Endpoints";
import { SettingsScreen } from "./Settings";

const TAB_ICON: Record<SettingsTab, IconName> = { settings: "sliders-horizontal", endpoints: "server" };

/** The pages and the one chosen: a Mac's settings window has its panes in a bar along the top (centred), Windows'
 *  and GNOME's settings have theirs in a list down the left. */
export function SettingsBody() {
  const page = () => (settingsTab() === "settings" ? <SettingsScreen /> : <Endpoints />);
  return (
    // the window opens with the keyboard on nothing to type over (Native Shell 0.9's GTK gives no field the
    // window's first focus, D-554)
    <View class={`flex-1 bg-background ${platform.os === "macos" ? "" : "flex-row"}`} testID="screen-settings-area">
      {platform.os === "macos" ? (
        <View testID="settings-tabs" class="h-12 shrink-0 flex-row items-center justify-center border-b border-border px-4">
          <Segmented testID="tab" value={settingsTab()} items={SETTINGS_TABS.map((s) => ({ value: s, title: sectionLabel(s), icon: TAB_ICON[s] }))} onChange={(s) => settingsTab.set(s as SettingsTab)} />
        </View>
      ) : (
        <PageTabs testID="settings-tabs" label={t("nav.settings")} class={`${WIDTH.settingsPages} shrink-0 gap-1 border-r border-border bg-sidebar p-2`}>
          {SETTINGS_TABS.map((s) => (
            <PageTab testID={`tab-${s}`} label={sectionLabel(s)} selected={settingsTab() === s} onPress={() => settingsTab.set(s)}>
              <Icon name={TAB_ICON[s]} tint={settingsTab() === s ? "foreground" : "muted-foreground"} />
              <Text class={`flex-1 ${TEXT.body}`}>{sectionLabel(s)}</Text>
            </PageTab>
          ))}
        </PageTabs>
      )}
      <View class="min-w-0 flex-1">{page()}</View>
    </View>
  );
}

/** Opens the Settings window, or brings it forward. */
export function openSettingsWindow() {
  const open = Window.get("settings");
  if (open) {
    open.focus();
    return;
  }
  const opened = Window.open(
    () => {
      // a Mac's settings window is named by the pane it shows ("General", "Endpoints"), as its Window menu lists it
      if (platform.os === "macos") {
        const w = currentWindow();
        effect(() => w.set({ title: sectionLabel(settingsTab()) }));
      }
      return (
        <View class={`flex-1 ${windowFace()}`}>
          <SettingsBody />
          <Toaster />
        </View>
      );
    },
    { id: "settings", title: t("nav.settings"), defaultSize: { width: 780, height: 680 }, minSize: { width: 620, height: 480 }, restoreBounds: true },
  );
  laidOutAtOwnSize(opened);
}
