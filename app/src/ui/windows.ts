// The app's own windows (Settings, a run's): what opening one takes beyond `Window.open`.

import { platform } from "nsh";
import type { WindowRef } from "nsh/desktop";

/** A window `Window.open` opened, laid out at its own size. Native Shell 0.9.0 on GTK lays it out at the main
 * window's size until it is first resized: the dialog it starts as was given the main window's size, and GTK takes
 * the new window as laid out at its own already (nsh a0d2909, #5029; docs/dev/nsh-issues.md). One point wider and
 * back once it shows gives the core its size (both at once is one resize to GTK, and none). macOS and Windows report
 * a new window's size: nothing is done there. A window manager that refuses the wider size (tiling, full screen)
 * reports no change: after a second the listener goes and the size asked is put back. */
export function laidOutAtOwnSize(w: WindowRef, tries = 0) {
  if (platform.os !== "linux") return;
  const s = w.state();
  if (!s) {
    if (tries < 100) setTimeout(() => laidOutAtOwnSize(w, tries + 1), 20);
    return;
  }
  if (s.mode !== "normal") return;
  const { width, height } = s.bounds.size;
  let done = false;
  const back = () => {
    if (done) return;
    done = true;
    off();
    w.setBounds({ size: { width, height } });
  };
  const off = w.on("boundsChange", back);
  setTimeout(back, 1000);
  w.setBounds({ size: { width: width + 1, height } });
}
