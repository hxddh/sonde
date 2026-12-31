// The app, and two keys that do what the system does when a button of a run's notification is pressed (nothing shows
// notifications in a test): the newest run's.

import "../../App";
import { keymap } from "nsh";
import { go, openRun } from "../../src/store";
import { lastRun, pressed } from "../../src/run";

const press = (action: string) => () =>
  pressed(lastRun()!.path, action, (path) => {
    openRun.set(path);
    go("runs");
  });
keymap.bind({ "mod+alt+f": press("findings"), "mod+alt+g": press("again") }, { scope: "app" });
