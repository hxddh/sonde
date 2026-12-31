// The surfaces that float, each drawn as a plain view, so that a test can read what they come to (desktop.test.tsx): a
// popup, a side panel, and macOS 26's glass tint as a colour.
import { colorScheme, mount, View } from "nsh";
import { PANEL_SURFACE, POPUP } from "../../src/ui/kit";
import { glass, materialOf } from "../../src/ui/material";

const tint = () => materialOf("macos", "26.1", colorScheme() === "dark" ? "dark" : "light").style.glassTintColor;
mount(() => (
  <View>
    <View testID="tint" style={{ width: 40, height: 40, backgroundColor: tint() }} />
    <View testID="popup" class={POPUP} style={{ width: 40, height: 40, ...glass() }} />
    <View testID="panel" class={PANEL_SURFACE} style={{ width: 40, height: 40 }} />
  </View>
));
