// What floats over content on macOS: Liquid Glass from macOS 26, a blur before it, an opaque fill elsewhere.

import { colorScheme, platform } from "nsh";
import theme from "../../theme.json";

/** How much of the popup surface's own colour floats over what is behind it: enough for text to read, never so much
 * that no material shows (Native Shell's guide: about 0.72). */
export const WASH = 0.72;

export type Material = {
  /** the popup surface's fill, a class */
  fill: string;
  /** what the material itself is drawn from, a style */
  style: { backdropFilter?: string; glassEffect?: "regular"; glassTintColor?: string };
};

/** The floating surface of a system: from macOS 26 the glass takes the popover's colour as its tint and nothing is
 * painted over it (a fill hides the material: it is drawn on top); before it, a blur under a translucent fill;
 * elsewhere, where a backdrop blur is not drawn everywhere, an opaque fill. */
export function materialOf(os: string, version: string, mode: "light" | "dark"): Material {
  if (os !== "macos") return { fill: "bg-popover", style: {} };
  const backdropFilter = "blur(24px) saturate(1.5)";
  if (parseInt(version, 10) < 26) return { fill: "bg-popover/72", style: { backdropFilter } };
  return {
    fill: "bg-transparent",
    // (glass is drawn from the tint alone: the theme's popover, in the appearance shown)
    style: { backdropFilter, glassEffect: "regular", glassTintColor: theme.cssVars[mode].popover.replace(")", ` / ${WASH})`) },
  };
}

/** This system's material, in the appearance shown: read it where a style is, so that it follows a change. */
export const glass = () => materialOf(platform.os, platform.version, colorScheme() === "dark" ? "dark" : "light").style;
/** This system's fill of a floating surface. */
export const FLOATING = materialOf(platform.os, platform.version, "light").fill;
