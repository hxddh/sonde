// The glass tint of macOS 26 drawn as a plain colour, so that a test can read what it comes to (desktop.test.tsx).
import { colorScheme, View } from "nsh";
import { materialOf } from "../../src/ui/material";

export default function Tint() {
  return <View testID="tint" style={{ width: 40, height: 40, backgroundColor: materialOf("macos", "26.1", colorScheme() === "dark" ? "dark" : "light").style.glassTintColor }} />;
}
