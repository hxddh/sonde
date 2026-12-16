# Native Shell issues found by sonde

Drafts for `longbridge/nsh`, last checked at `v0.9.0` (`24aaed6`, sonde's pin since 35.1.0): those below still stand (the
macOS backdrop one waits on CI's macOS pictures). 0.9.0
resolved three, gone from here: GTK no longer focuses a window's first field on its own (`FocusRest` went, D-554), a `Button` says it is expanded or opens a popup (`expanded`, `hasPopup`: the kit's
`Button`, `IconButton` and `Pressable`), and `open`'s `width` and `height` size an app's first window (the tests' own
`setViewport` after it went). sonde works around the rest in its own code (FINDINGS 18, 19, 22, 23) and does not patch
Native Shell.

## A theme font token keeps only the first family of its list

- **What**: `"font-mono": "SF Mono, Menlo, Consolas, monospace"` sets `font-mono` text in the proportional default
  font on Linux and Windows.
- **Why**: `nsh-base/src/theme.rs` `font_family` keeps `value.split(',').next()` (`SF Mono`, macOS only). The
  platforms resolve lists (`nsh-platform-linux/src/text.rs` `resolve_family`, `nsh-platform-windows/src/text.rs`
  `family_names`) but never get one.
- **Expected**: the token keeps the list, as `fontFamily` does (`nsh_core::font_families`).
- **Repro**: `"font-mono": "SF Mono, monospace"`; `<Text class="font-mono">0123 iiii WWWW</Text>` on GTK is proportional.
  Still so on main (`c1d653b`, 2026-12-15).

## setColorScheme leaves the main window's backdrop in the system's appearance (macOS)

- **What**: with `"backdrop": "sidebar"` and the system light, `setColorScheme("dark")` darkens the views but not the
  window material: a light sidebar under light text.
- **Why**: `nsh-platform-macos/src/system.rs` `set_appearance` sets the root view and calls `window::set_appearance`,
  which covers only `Window.open` windows. The backdrop's NSVisualEffectView is the root's sibling (`window.rs`
  `set_look`), so it keeps the NSWindow's appearance. The test agent's `set_dark` (`agent.rs`) sets NSWindow and
  NSApplication, so `nsh test --target macos` hides it.
- **Expected**: `setColorScheme` sets the main NSWindow's appearance too.
- **Repro**: macOS light mode, `"backdrop": "sidebar"`, a transparent root, `setColorScheme("dark")`.

## Plot has no press, selection or brush

- **What**: Plot reports only `onHoverChange`. Picking a slice needs a wrapping Button (two focus stops; Enter on the
  plot does nothing); a zoom needs two presses. A UI test cannot press a row (`app.hover` hits the plot's middle).
  0.5.0's `onMouseUp`/`onWheel` are a view's, not a plot's.
- **Expected**: `onPress` with the row, `selectedIndex`, a brush reporting a range.
- **sonde today**: five charts in a `Button` acting on the last hovered row; selection drawn by the app (`dim`); zoom
  as two presses in the Time pane.
- **Would remove**: the chart buttons' last-hovered-row bookkeeping in `app/src/ui/plots/`, and `profile.tsx`'s `pick`
  and `zoomFrom`.

## A Plot's value function cannot say "no value"

- **What**: marks are `(d, i) => number`; no value needs `undefined as unknown as number`.
- **Expected**: `number | null | undefined`.
- **Would remove**: nine casts in `app/src/ui/plots/`.

## Plot has no log scale, and no horizontal rule

- **What**: scales are `point`, `linear`, `band`. `Rule` is vertical per row; a horizontal reference (p95) is a
  one-value `Grid`.
- **Expected**: `{ type: "log" }` for x and y; a labelled horizontal `Rule` (or `Grid`).
- **sonde today**: the scatter and distribution comparison take `log10` of every value, compute decades, format ticks
  as `10 ** v`.
- **Would remove**: the `log10` and `decades` helpers of `app/src/ui/plots/system.tsx` and their callers, and the
  tooltip's copy of the raw value.

## A Plot's tooltip is kept inside the plot

- **What**: on a short chart (a 56-point strip) a two-line tooltip is cut, and near the top covers its marks.
- **Expected**: the tooltip in the window's overlay layer, flipped and shifted like `Tooltip` and `Popover`.

## A Sankey's labels cannot sit beside its nodes

- **What**: `nodeLabel` draws on the node, over the ribbons on middle columns.
- **Expected**: `nodeLabelPlacement`: `inside`, `outside`, `auto`.
- **sonde today**: the Flows chart labels its first and last columns by name, the middle column's nodes by a number
  (short over the ribbons), and names those prefixes by their numbers in a note under the chart
  (`app/src/ui/plots/where.tsx`).

## The Terminal component has no find, links or marks

- **What**: `TerminalRef` has only `write`, `reset`, `text`, `focus`: output cannot point at its operation.

## Notifications have no actions

- **What**: `ShowNotificationOptions` has `id`, `title`, `body`, `silent`: no buttons, no grouping.

## A view cannot be copied as an image

- **What**: `Clipboard.writeImage(src)` needs an existing image; no snapshot of a view or Plot ("Copy chart").

## Files can be dropped in, not dragged out

- **What**: `onFileDrop` exists; no drag source for a run or object.

## No represented file, window tabs or recent documents

- **What**: `WindowAttributes` has neither, and there is no system recent list; apps keep their own Open Recent.

## File dialogs and the file manager are Rust-only

- **What**: `reveal_path`, `move_to_trash`, `pick_save_path`, `open_path` are in `nsh_core::element`; JS has only
  `Picker.pickFiles`. sonde calls them from its own module.
- **Expected**: a JS module behind a capability.

## A Button has no context menu event

- **What**: `onContextMenu` is on views and tables, not `Button`; a row with a menu wraps its button in a view.

## A sortable title cannot keep its sort button beside it

- **What**: a `DataTable` column title is `flex-1`, so the chevrons sit at the column's far end.
- **Expected**: the button beside the title, or a `headerContent` part the app can size.

## DataTable cannot open at its end, or tell where its viewport starts

- **What**: `List` has `initialScrollAtEnd` and `measureScrollPosition()` (0.5.0); `DataTable` has only
  `scrollToRow`, `visibleRows()`, `onVisibleRowsChange`.
- **Expected**: the same two on `DataTable`: open at and follow the end; a viewport start (`{ row, offset }`) that
  `scrollToRow` can restore.
- **Would remove**: `OperationsTable`'s `follow` bookkeeping.

## On GTK, a window `Window.open` opens is laid out at the main window's size

- **What** (Linux, GTK 4, from `v0.9.0`): a window opened by `Window.open` at an integer `defaultSize` (or at the
  bounds it restores) is drawn at its size but laid out at the main window's (or the host's 390 × 844) until it is
  first resized. Its root is presented first as a dialog in the host surface, which reports the host's size
  (`navigation::present` → `size_modal`); a0d2909 (#5029) then takes the window as laid out already
  (`already_laid_out`, `nsh-platform-linux/src/window.rs`) and skips `resize()`, so `set_root_size` never says its
  own. macOS and Windows always report it.
- **Repro**: `Window.open(() => <View testID="r" class="flex-1" />, { id: "w", defaultSize: { width: 780, height: 680 } })`
  from an app whose main view is the host surface; `nsh test --target linux`: `r` is 390 wide.
- **Expected**: laid out at 780 × 680, as in `v0.7.2`. A `set_root_size(id, content, …)` in the `already_laid_out`
  branch fixes it.
- **sonde today**: Settings and a run's window are made one point wider and back as they show, Linux only
  (`app/src/ui/windows.ts`, D-560).

## A DataTable's screen reader tree has unnamed parts

- **What**: under a screen reader a table of a few rows (Runs' operations, `app.accessibility()`) shows the rows that
  only fill its height as `row ""` with empty cells; a column with no title (a status dot) as `columnheader ""`; and
  each sortable title's sort button as `button ""`, each resizable edge as `adjustable ""`.
- **Expected**: filler rows hidden from accessibility; a sort button named by its column and the order it asks
  ("Sort by Took, descending"); a resize edge by its column ("Resize Took"); a column with an `accessibilityLabel` of
  its own where its title is empty.
- **Repro**: `<DataTable accessibilityLabel="t" columns={[{ key: "s", title: "" }, { key: "n", sortable: true }]}
  data={[{ s: "", n: 1 }]} resizableColumns />` in a tall view; `app.accessibility()`.

## A DataTable keeps a wheel it cannot use

- **What** (desktops, from `v0.8.0`): a `DataTable` listens to the wheel itself (`pan_by_wheel`,
  `nsh-base/src/data_table/view.rs`, 4a54043 #3320), and an element that listens is nearer than the scroll view around
  it, so it takes the wheel and nothing scrolls natively (`on_wheel`, `nsh-core/src/element/builder.rs`). A table
  that has nothing to scroll that way (all its rows shown) moves nothing, and the page it is on does not move either:
  with the pointer over a table, a scrolling page stops.
- **Repro**: a `Scroll` holding a tall `View`, then a `DataTable` of three rows, then another tall `View`; `nsh test
  --target macos` (or `windows`): `app.scroll` on the scroll view with the table in its middle does not move it.
- **Expected**: the wheel the table cannot use goes on to the scroll view around it (as a nested scroll view's does at
  its end), as in `v0.7.2`: `pan_by_wheel` says when it moved nothing, and the event goes on.
- **sonde today**: the Time pane's tables (its answers, prefixes and kinds) stop a wheel over them; the pane scrolls
  with the pointer beside them. The tour reaches a chart by the board's group strip (its group's head at the top),
  then scrolls by the wheel only where no table is under the pointer, upward from the next group's head when the
  chart sits under a table (`boardTo`, `app/tests/tour.ts`). Still so on main (`c1d653b`, 2026-12-15).

## `nsh test --jobs` does not help an app with Rust code

- **What**: `--jobs N` runs test files in parallel, but an app with a Rust crate runs on a headless runner (a host),
  and `nsh-cli/src/test.rs` takes one file at a time whenever there is a host: sonde's files run one after another
  whatever `--jobs` says.
- **Expected**: a host per job for apps with Rust too, or the docs saying `--jobs` is for TSX-only apps.

## No way to ask whether a translation exists

- **What**: `t(key)` is the only lookup; since #3137 a development build warns of every key no language has. An app
  that tries an optional key (a count's `.one` form, a phrase another layer may have words for) cannot ask first.
- **Expected**: `hasTranslation(key, locale?)` (or `t(key, { fallback: null })`).
- **sonde today**: it reads its own `locales/en.json`'s keys into a set and asks that first (`app/src/i18n.ts`).

## On Windows and Linux the application menu's shortcuts reach no window

- **What** (0.7.0, GTK; the Win32 code reads the same way): `Menu.setApplicationMenu` items' `shortcut`s do nothing
  in an app window: the menu is installed on the hidden host's surface, and a key pressed in a window looks only at
  that window's own (`nsh-platform-linux/src/chrome.rs` `menu_shortcut`, `nsh-platform-windows/src/chrome.rs`
  `shortcut`). Headless, they still work. sonde's tour under `--target linux` stopped at ⌘K.
- **Expected**: menu accelerators are application-level, as `docs/dev/window-model.md` says ("menu accelerators are
  application-level").
- **sonde today**: on Windows and Linux it binds its menus' shortcuts itself (`keymap.bind(…, { scope: "app" })`
  in `App.tsx`).
- **At `v0.9.0`**: Windows shows the menu on each window with the system's title bar and its shortcuts reach the
  window they are pressed in (#3620; the app's own bindings are heard first, so nothing runs twice); Linux's still go
  to the host ("Window model v2 does not yet show it on Linux"), so the bindings stay.

## On GTK a window can shrink as the app lays itself out anew

- **What** (0.7.2, Linux under Xvfb, now and then): after the sidebar is put away (`mod+b`) and a header's chips are
  pressed, the window shrinks a few dozen points at a time (1276×816 → 1152×692 → 1088×628 → 1024×564), and a press
  on a row past the new edge does nothing.
- **Expected**: a window keeps the size it was given unless the user or the app resizes it.
- **sonde today**: the tour sets the variant's size again after each such step (`setViewport`).

## `nsh check` wants every language to take English's grammar placeholders

- **What** (0.9.0): `nsh check` warns of a key whose `%{name}`s differ from English's in any way. English's plurals
  and pronouns are placeholders (`%{n} request%{s}`, `%{it}`, `%{was}`) that Chinese has no use for: 62 of sonde's
  phrases warn though nothing is missing.
- **Expected**: a language may leave out a placeholder (warn only of one English does not have), or a way to mark a
  placeholder optional.
- **sonde today**: the warnings stand; `scripts/check-locales.py` holds a phrase's other language to a subset of
  English's placeholders.
