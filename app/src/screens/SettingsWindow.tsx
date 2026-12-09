// Settings, in a window of their own on the desktops (⌘, / Ctrl+,): how
// sonde behaves and the endpoints it knows.

import { platform, View } from "nsh";
import { Window } from "nsh/desktop";
import { t } from "../i18n";
import { laidOutAtOwnSize } from "../ui/windows";
import { sectionLabel } from "../labels";
import { SETTINGS_TABS, type SettingsTab, settingsTab } from "../store";
import type { IconName } from "../ui/icon";
import { FocusRest, Segmented, windowFace } from "../ui/kit";
import { Toaster } from "../ui/toast";
import { Endpoints } from "./Endpoints";
import { SettingsScreen } from "./Settings";

const TAB_ICON: Record<SettingsTab, IconName> = { settings: "sliders-horizontal", endpoints: "server" };

/** The tabs and the page of the one chosen. */
export function SettingsBody() {
  return (
    // the window opens with the keyboard on nothing to type over: its first field would be
    // selected whole by the window's first focus (a number to change by accident)
    <View class="flex-1 bg-background" testID="screen-settings-area">
      <FocusRest />
      {/* the window's two pages, switched as every place switches what it shows (centred on macOS, as its
          settings windows have them) */}
      <View testID="settings-tabs" class={`h-12 shrink-0 flex-row items-center ${platform.os === "macos" ? "justify-center" : ""} border-b border-border px-4`}>
        <Segmented testID="tab" value={settingsTab()} items={SETTINGS_TABS.map((s) => ({ value: s, title: sectionLabel(s), icon: TAB_ICON[s] }))} onChange={(s) => settingsTab.set(s as SettingsTab)} />
      </View>
      <View class="flex-1">{settingsTab() === "settings" ? <SettingsScreen /> : <Endpoints />}</View>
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
    () => (
      <View class={`flex-1 ${windowFace()}`}>
        <SettingsBody />
        <Toaster />
      </View>
    ),
    { id: "settings", title: t("nav.settings"), defaultSize: { width: 780, height: 680 }, minSize: { width: 620, height: 480 }, restoreBounds: true },
  );
  laidOutAtOwnSize(opened);
}
