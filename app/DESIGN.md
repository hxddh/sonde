# sonde's design standards

The app's own decisions on top of Native Shell's Design Guides
(`skills/nsh-design-guides` in the nsh checkout). Pages compose the components in
`src/ui/`; they do not restyle `nsh/base` controls or invent sizes of their own.

## The product

One task: see what a program does to S3. Two places — **Runs** (with no run chosen, the command bar; a program
started there is the newest run, on its Output: its terminal beside its operations as they arrive, and once it ends with findings (or is stopped) on its Operations; what a run did, what stands out
and how it stands against the run before, grouped, compared and replayed), **Buckets** (the store's side, in one row
of sections: objects, size, incomplete uploads; an object's versions open from its inspector). The window has
two columns and no more: the **sidebar** (the places, and under them the current place's own list — the runs, the
buckets) and the place; a detail
opens beside the place as an inspector, and nothing else moves when it does. Everything configured once lives in
**Settings** (a window; whether a program works on another store is asked from its run: ⋯ › On another
store…); what sonde itself is doing lives in **Activity** (a side panel). The core result is *what stands out in a run*: it gets the space, the words and
the next action; counts and chips support it, they do not replace it.

## One interaction grammar

**Select → inspect → act**, on every screen:

- **Select**: a press, or the arrows and Return, chooses one thing — a row, a finding, a stretch of time, a
  bucket, a section. It is marked once (`selected:bg-selection`), and what shows it follows: a finding narrows
  the operations, a stretch on the timeline is what every Time chart is reckoned over. Press it again to let go.
- **Inspect**: its detail opens in **the one inspector** beside what it details (an operation, a request, an
  object), from the edge where the pane is narrow. Never a second panel, never a dialog; Escape closes it.
- **Act**: what can be done with it stands at the end of its row or of the inspector — the primary, the rest
  behind `⋯` — and every act is also in the palette (⌘K), most on a shortcut: nothing only a
  pointer reaches. What is on screen offers its commands with `offerCommands` (store.ts): the palette lists them
  under its name ("This run", "Objects", an object's name) with their shortcuts, the menu bar's place menu (Run, or
  Buckets; under ☰/`⋯` elsewhere) holds the same list, and the shortcuts are bound while it shows. A run's `⋯` is
  that list too: one list, three surfaces. Every shortcut the palette shows is a menu item (a test holds it). The
  standard menus are there on every platform: File › Close Window (⌘W, Ctrl+W: Settings, a run's window; the main
  window's close is quitting, as its button's), Edit › Find (⌘F: the place's own filter, else the palette), Help
  (the documentation, report an issue; About where the system has none). A dialog is for a short decision only.
- **One door each.** A thing is reached one way per surface: recent runs from Runs' sidebar list and the palette's
  "Recent runs" (a run's row says what changed since its program's run before, "fixed 1 · −10 req", else its time;
  the palette's says when first); the demo from the welcome and the palette's endpoints, the example from the palette; a new run from ⌘N (File ›
  New Run, the palette) or the sidebar's Runs pressed in Runs, and the command bar is Runs with no run chosen; Activity from the View menu, ⌘⇧A and the palette (the toolbar shows it only while sonde is at work);
  Buckets' sections from their row (and `⌥⌘1`–`⌥⌘4`, not while typing; a finding whose fix is one of them leads to
  the same section).
- **No control that does nothing.** A press with something missing says what (Run with no endpoint, Save with no
  URL: on its field); a control that must stay dimmed says why in its tip. The sidebar's toggle always toggles (a command, never drawn pressed); a
  pane that waits on the sidebar's list offers "Show sidebar".
- **One thing at work.** A program, the demo's job, a trial and a recording with no program are one busy state
  (`running`, `run.ts`), one at a time: the toolbar's pill, the sidebar's dot, the Dock's progress, Stop in the
  palette and the tray follow it; Run, Run again and a trial say why they wait; quitting or closing the window asks
  first.

## Platforms

The main window's title is what it shows ("gen-slatedb — sonde", a bucket's name), for the Window menu, the window
switcher, the taskbar and a screen reader; the layout the user left (the sidebar, the splits) is read before the first
frame, and the runs once per change of the list, shared by every reader (`runList`).

| Target | Form |
|---|---|
| macOS | Hidden title bar; the sidebar the window's height, its top strip holding the window's buttons and the sidebar's toggle (as Mail's), and the app's toolbar over the place only; the window's sidebar material behind the sidebar (`window.backdrop: "sidebar"`); glass on floating surfaces; Settings' tabs centred, the Settings window named by its pane; no row lit under the pointer (`HOVER_ROW`), no tray item (the Dock says what is at work) |
| Linux | macOS's shape (libadwaita's split view) with opaque fills: the sidebar the window's height, its toggle in its top strip, the toolbar over the place; the menus behind the toolbar's menu button (☰); Settings' pages in a list down the left (as GNOME Settings') |
| Windows | The toolbar across the window, the sidebar's toggle at its start; opaque fills, and no system backdrop asked (Mica would never show through them); the menus behind the toolbar's `⋯`; Settings' pages in a list down the left (as Windows Settings') |
| Web (`sonde share`) | The app's run page, read-only: its header, its tabs, the pane — the shape strip and the findings over the operations |

## Type

A desktop scale around a 13 pt body, each size with its line (`nsh.json` `tailwind.fontSize`; `TYPE` and `LEADING`
in `src/ui/kit.tsx` for numeric props), so no paragraph is set solid:

| Class | Points | For |
|---|---|---|
| `text-caption` | 11/16 | metadata, column headers, badges, shortcuts |
| `text-small` | 12/18 | secondary lines, help under a field |
| `text-body` | 13/20 | everything else: rows, labels, buttons, prose |
| `text-heading` | 15/22 | a panel's or section's title, a figure |
| `text-title` | 20/28 | a page's title (welcome) |

A page writes a **text role**, not its classes: `TEXT.body`, `bodyQuiet`, `note` (a secondary line, a field's label),
`small`, `meta` (a caption: a column's title, a count, a time), `caption`, `code`, `codeQuiet`, `error`, and
`captionSize` for words whose colour is a tone's. **Chinese is never under 12 pt**: in Chinese the caption roles
are 12 on the same 16 pt line (`caption-cjk`), which is why `text-caption` is the kit's alone. Parentheses around
Latin and figures alone are halfwidth in Chinese, "(94%)", not "（94%）", whose own side bearings read as gaps.

The interface is the platform's font (in Chinese on Linux, a Latin face first, so "·" is not full-width, then a Simplified Chinese face: `windowFace`), and
monospace the platform's (SF Mono or Menlo, Cascadia Mono or Consolas, DejaVu Sans Mono): for identifiers, keys,
commands, URLs and code. A shortcut is the interface's face (⌘K, Ctrl+K), as the platforms' menus set it, and so
are times in a column (the program's output: its times sans, its lines mono). Figures use `tabular-nums`, in tables
too, so live counters do not jitter and a column's figures line up (a shipped face was dropped: GTK mismeasures it,
FINDINGS 15).

## Color

**One tone table** (`TONE` in the kit) draws every tone each way it is drawn: its words (`text`), a solid mark (`fill`),
its dot (`dot`), its icon (`icon`) and a quiet wash with words (`badge`). The tones: the request's `ok`, `miss`,
`client`, `fail`, `refused`, `injected`; then `warn`, `info`, `live` (at work now), `plain`, `quiet`. `Stat`, `Figure`,
`Badge`, `Dot`, `Notice`, toasts and a request's status all read it; there is no other.

**Colour marks, it does not paint.** A status's colour is on its dot, its icon or a 2 pt rule, never on a row's text
or a tile's figure (both stay in the text's colour, a quiet one muted). A verdict or a state ("Broke", "Latest",
"Missing") is a `Badge`: its tone on a dot, its word in the text's colour (muted when neutral), no pill. What is merely done says nothing (Activity has no
"Finished"). The one coloured words are a finding's saving ("↘ 10 fewer requests", `info`).

Theme tokens only (`theme.json`, light and dark; the system's own contrast settings, not one of the app's), the
formats theirs (`fmt-*`); the scrim under modal layers is `bg-scrim` (the palette's, a glass panel, under half of it on
macOS in light: `PALETTE_SCRIM`). Color never carries meaning alone: a dot sits
next to a status code, a warning has its icon and its words.

## The kit

Native Shell's base components have behavior and no look; the look is `src/ui/kit.tsx`'s, and only there. Each kit
piece wraps one nsh export with the theme's tokens:

| Piece | Over | Use |
|---|---|---|
| `Button`, `IconButton` | `Button` | primary (one per area), outline (default), ghost (dense rows, toolbars), destructive; `loading` while its act is under way (its label and width stay, a ring turns in its icon's place) |
| `Card` | `View` / `Button` | `panel` (p-4, a group), `tile` (a figure in a row), `none` (a list drawing its rows); `onPress` makes the card the button; `onWidth` tells what it holds how wide it is |
| `ListRow`, `Row` | `Button`, `View` | the one row a press opens (hover, pressed, selected, focus; `lines={2}`, `divided` in a card, `trailing`), and the one row that is only read (a hairline, 12 by 8; `stack` for lines one under another, `bare` over what pads itself). `ROWS` for a tree's and the palette's items, which take classes |
| `ActionRow`, `More`, `popupMenu` | `Button`, the system's menu | commands in one row that never wraps: in rank order as many as the row has room for (each measures itself), the rest behind `⋯`; `More` alone is the `⋯`; `popupMenu(actions, anchor)` the one way to show the system's menu, under the button that opened it (at the pointer for a context menu) |
| `Pressable`, `Crumb`, `confirmAlert` | `Button`, `Link`, `AlertDialog` | a press area around what is not a label; a part of a path as a link; the system's short question before something goes |
| `Title`, `Heading`, `Strong` | `Text` | the two heading levels (`page` for an introduction's one title; `quiet` over a list), and words set heavier that are not a heading |
| `Field`, `SearchField`, `NumberField`, `Choice`, `Check`, `SwitchRow` | `Input`, `NumberInput`, `Select`, `Checkbox`, `Switch` | forms; a switch's label is its own. A `Field` that is refused says so in one way: `error` (its edge in `fail`, the reason under it, and to a screen reader the field is `invalid` with the reason as its description); `invalid` alone where the reason stands elsewhere; `rest` keeps its text at its start without the focus (the command bar) |
| `Segmented`, `Options` | `Tabs`, `RadioGroup` | what a place shows (a tab with nothing to show here is `disabled`, dimmed in its place: it does not go); a value of a few (a set of radios: one is checked) |
| `Disclosure` | `Accordion` | a section that opens under its heading |
| `SidePanel` + `PanelHeader`, `Modal` + `Actions` | `Sheet`, `Dialog` | supplementary work; short decisions, their foot always Cancel then the commit, at the end (on Windows the commit first, as its dialogs). A `Modal` that asks or warns gives its sentence as `describe`: a screen reader hears it after the dialog's name |
| `Stat`, `Figure` | `Card` (`tile`), — | a figure in a row of tiles; a figure in a line without a card (with how it changed, and with `preview` what it is made of). No third figure. `Tiles` lays tiles in rows of equal count |
| `Icon`, `IconTile`, `ICON` | `Image` (the icon's SVG, tinted by a token) | an icon; the one tile an icon stands in; an icon's three sizes |
| `Notice` | — | the one banner: a note, a caution or what went wrong, with what can be done at its end |
| `Await` | — | anything fetched, in its three states said truly: on its way, failed (why, Try again), there |
| `PageHeader`, `SideHeader`, `Back` | — | the head of a page (without a title where the window's title bar says it), of a list in the sidebar (Buckets', its buckets only: a prefix is the objects' own), and the one way back |
| `Path` | `Text` | a path or key cut in its middle (the text's own `ellipsis-middle`), heard whole |
| `TABLE`, `ROW`, `SimpleTable` | `DataTable` | every table's classes and row heights; rows of text, every row there (it scrolls past `max`), sorted by a press on a title, figures at their cell's end (`end`), one column taking the room the others leave (`fill`), a cell drawn its own way (`cell`) |
| `Badge`, `Dot`, `KeyValue`, `Kbd`, `Empty`, `Loading` | — | display only; `Empty` is the one way to say nothing is here (`compact` inside a chart, a list or a card) |
| `ProgressBar` | `Progress` | how far something has got: a known value glides to each new one, an unknown one sweeps |

Rules: a page passes no classes of its own to an `nsh/base` control; a class string a second page would repeat
belongs in the kit; `FOCUS` is on everything that takes the keyboard, and shows for focus the keyboard moved (`focus-visible:`), never
after a click (`FOCUS_WITHIN` around a control whose focus is a text input inside it). One of each state: `SELECTED` the
selection, `HIGHLIGHT` a popup's row under the keyboard, `DISABLED` the one dimming (0.4; a field's text 0.5 in dark), `DOT` the one dot (8 pt),
`active:bg-muted` and `PRESS` the press. One formatter per kind of value (`format.ts`, `[number]` and `[duration]`
below): `duration` (0.4 ms … 2 h 05 min, the unit chosen after rounding; as an `age`, 86 d, and a `counter`, 0:07),
`percent` and `change`, `cost` (`costColumn`: a column's costs in one unit, said once in its title), `clock`, `count`,
`bytes` (never four digits: 999 B, then 1.0 KiB), `transfer` (`↑ 78.1 KiB ↓ 75.1 KiB`), `date` ("Nov 7, 2026, 00:22",
to the millisecond "Nov 7, 2026, 00:22:25.074"), `factor`, `rate`. `copy()` is the one way to copy, `useEndpoint()`
the one way to change endpoint.

### One of each, and the lint that keeps it so

Each rule below is enforced by `scripts/lint-kit.py` (the name in brackets is what it prints), `scripts/lint-charts.py`
(which lint-kit runs) or `scripts/check-locales.py`; CI runs them on every push. A rule is broken only in
`src/ui/kit.tsx`, or where the lint's own list names the exception and why.

| One | Rule | Lint |
|---|---|---|
| Figures | Two renderings, `Stat` and `Figure`, both the kit's. No component named Figure or Stat elsewhere, no large tabular number set by hand | `[figure]` |
| Headings | `Title`, `Heading`, `Section` only: no `role="header"` and no `font-semibold`/`font-bold` in a page. Weight that is not a heading is `Strong`; where only classes can be given, `EMPHASIS` with an `emphasis:` comment saying why | `[heading]` |
| Weights | Two: regular, and bold (700) for a heading, a figure and words that must stand out (`EMPHASIS`). The CJK faces a system falls back to have nothing between (at 600 a Chinese title drew regular beside bold Latin), so `font-medium`, `font-semibold` and every other weight fail, the kit included | `[weight]` |
| Rows | `ListRow` for every row a press opens, `Row` for every row only read; `ROW_STATE` stays in the kit, no hairline row by hand | `[row]` |
| Base controls | A page takes from `nsh/base` only what has structure and no look (a table, a split, a tree, a terminal, an editor, a diff); a control comes from the kit. The shared pieces that draw one of their own are listed in the lint, each with why | `[base]` |
| Open and close | `Disclosure` (with `trailing` for what stands beside its title): the findings use it | `[heading]` (its title is the kit's) |
| Layout thresholds | The four `BREAK` names and no number compared with a width or a height anywhere else; a key nothing uses fails. A size a page needs (a tile's least width, a dialog's scrolling height, the findings' bound) is a `SIZES` name: none under a name of its own; a literal `maxHeight` fails, and a split's `minSize`/`maxSize` is a `PANE` name. `App.tsx` is read like every page | `[threshold]` |
| Sizes | No `w-N` and no arbitrary `[…]` size in a page: a field's or a column's width is a `WIDTH` name, a surface's a `SURFACE` name, a table column's a `COLUMN` name (no number in a column object); a name nothing uses fails | `[width]`, `[size]`, `[column]` |
| Presses | Nothing pressable by hand: no `role="button"` on a `Text` or a `View` (it has no focus ring); `Button`, `ListRow` or `Back` | `[press]` |
| Duration | `duration()` in `format.ts`, under that name only: no alias, no milliseconds written by hand, no other function that writes one (`elapsed`, `days` and `ago` are gone: an age and a counter are forms of `duration`), an age's words used nowhere else | `[duration]` |
| Numbers | Every count through `count()`, every share through `percent()`/`pct()`, a ratio through `factor()`, a rate through `rate()`: no `String(` and no `.toFixed(` in `src/ui`, `src/screens` or `viewer` | `[number]` |
| Spacing | 4 inside a control, 8 between related controls, 12 inside a group, 16 between groups and as a page's gutter and a panel's padding (`p-4` everywhere), 24 between sections and around a centered introduction or a dialog's edge (`gap-1 2 3 4 6`, `p-`, `m-` alike), every value checked; in the kit an off-scale inset carries an `off-scale:` comment; widths off the scale belong to a component (`SidePanel`, the palette, a chart's `GUTTER`) | `[spacing]` |
| Control heights | Two: `h-8` for a field, a choice, a button; `h-7` for a small button, an icon button, a picker's trigger and a row of segments (each segment `h-6` in its track); a button inside a field is `IconButton inField` (as high as the field) | `[control]`, `[control-height]` |
| Icons | Three sizes (`ICON.small` 12, default 16, `ICON.large` 20), by name, never a number; one tile (`IconTile`); an `<Icon` is written on one line, so the size rule reads it | `[icon-size]`, `[icon-tile]`, `[icon]` |
| Motion, shadows, type, tones | No `duration-N`, ease or layout animation of a page's own (`SPRING` and the kit's transitions), no `shadow-*` (`SHADOW`), no `text-caption` (a `TEXT` role), no tone table of a page's own (`TONE`) | `[motion]`, `[shadow]`, `[type]`, `[tone]` |
| Nothing here | `Empty`, whole or `compact` | `[empty]` |
| Words | Every key in every language with the same placeholders, and every key used: named whole, or a member of a family a template builds (`t(\`trial.${standing}\`)`), the family listed in the lint with its members, key by key — a prefix alone passes nothing | `check-locales.py` |
| Charts | One frame, one left edge, one row pitch, one legend, one tooltip, one fade, one outline, one time axis, one value scale; bar thickness, tips and heights each a named small set (see Charts) | `lint-charts.py` |
| Tables | A column's title fits its width, and so does the widest text a formatter can write into it (a day, a date, a size, an age), in English and in Chinese; Buckets' sections' tables fit the page at the least window; a column of keys, paths, targets or names is cut in its middle (`ellipsis-middle`) or at its start, never at its end | `lint-layout.py` |

Sizes (`CONTROL`, `ROW`, `FORM`):

- **One middle.** Controls in a row share their vertical middle (`items-center`); no control sets its own
  `self-start` (`Badge` and `Back` included) — a column that wants it left says so where it places it.
- **Three row heights.** 30 for a table of rows to press, 26 for a short summary table or program output, 44 for a
  row of two lines.
- **Baseline.** Text in one row shares a baseline: one type size per row where it can, sizes that differ on their
  first baseline (`items-baseline`: a one-line tile's name and figure), figures at the end of their
  cell in a `flex-1 items-end justify-center` box, an icon in a `shrink-0` box beside its text.
- **Four thresholds** (`BREAK`, `[threshold]`): two widths — `toolbar` (1040), from which the window's toolbar shows
  the endpoint's name in full and the search field rather than its button, and `inspector` (780), from which a pane
  holds an inspector beside what it details (under it the inspector comes in from the edge); two heights of a
  run's pane — under `short` (600) the shape strip goes and the plan keeps to a line or two, from `tall` (880)
  its rows are not tightened. A pane measures itself (`onLayout`); nothing reads the focused window's size.
- **A pane that narrows reflows by rule**, never by clipping:
  - *one headline, one line of figures*: a run's header is its command, **one headline** — the verdict in a few
    words of the run's one time ("Limited by first bytes (58% of 576 ms)"; round trips say how many were in flight
    on average), then how it stands since the run before ("since before: 1 fixed · 12 → 9 requests, 576 → 492 ms ›",
    a press: History) — the sentences it folds (what limits it, where the time went, what changed) in its tooltips;
    then its **four signals — requests, errors, median, bytes — and how many at once** in one line of quiet words
    ("172 requests · 0% errors · median 1.4 ms · 71.5 KiB · up to 8 at once"), each opening its chart on the Time pane, its detail (p95 and p99, each way's bytes) in its
    tooltip; where and when it ran and its SDK are the title's tooltip and the first line of its `⋯`. The line wraps
    between figures, never inside one; nothing folds. A figure a log without times cannot give says "Not timed",
    never 0. **A short run says totals, not rates**: under a second, or under twenty requests, the figures read "9
    requests", "2 of 9", "3.0 MiB"; a percentile of fewer than twenty requests is marked wherever one is shown ("of
    only 9", `~` in a table);
  - *then columns by rank* (`fitColumns`): a table shows its always-columns, then the ranked ones while the column
    that takes the rest keeps its room; the first that does not fit goes with every one ranked after it. The
    operations: the outcome, the operation and Took stay; then requests, time, format, notes (no "when" bar: the time
    says when, the strip over them where; Format only where rows differ). The objects: name
    and size stay; then Modified, Class, Parts. Ranked columns stand last, in rank order, because DataTable keeps a
    column's state by its place;
  - a diagnosis's words keep their width: what acting on it saves goes first (the inspector says it);
  - a run's headline wraps to two lines and is cut only at the second line's end; it is the same on every pane;
  - tiles (`Tiles`) go in rows of equal count, each as high as its row: four are four abreast or two and two,
    never three and one; five that do not fit go in rows as even as they can (three and two, not four and one). They never stand
    one per row in a pane 560 pt wide or more; under it each takes a line of its own — what it counts at its start,
    the figure at its end — before any label or figure would be cut. That one-line
    tile is for tiles one per row only: abreast, a short pane keeps what each counts over its figure (`tight`);
    no label or heading breaks inside a word ("Request / s", "What / to / chan / ge"): what stands beside it
    goes to the next line;
  - commands at a row's end (`ActionRow`) stay in one row: the primary, and in rank order as many of the others
    as fit, the rest behind `⋯` by their words — never a row of unlabelled icons; they never wrap to a second line;
  - the plan is a diagnosis a line (its headline and the time it saves), its other findings under it once chosen;
    its fix opens in the inspector, never inside the list. In a short pane the list's room is bounded so the
    operations under it keep rows, ending on a whole row, and says how many are in view;
  - free width goes to the column that would be cut (a target, a key, a name);
  - a chart's sentence wraps to two lines, the whole of it in its title's popover; a row's name that does not fit its gutter is cut in its middle
    (`axisName`), a path at its start (`tail`); an operation's name in a table is cut in its middle by the text
    itself (`ellipsis-middle`), never at its end.
- **Nothing appears and goes.** What a place may show has its room from the start: a run's tabs (History is
  dimmed for a run that has none, and does not go; Output is there while the program runs and for a run that has
  output, and a run that ended with none, which never will, has no Output tab, as macOS and Fluent hide a view that
  cannot apply). **History asks "did it work?"**: what
  holds the program and whether this run passed (CI), what changed against the run before — or the baseline, or a
  run a link asked for (a replay) — its charts inline, how it stood under faults, then the program's trends where
  there are three runs or more (of two, the comparison says it). There is no page of its own for two runs. The
  `sonde.toml` that `check --init` would write (or the change to the one there is) is "Write sonde.toml…" beside
  the line that says what holds the program: shown whole as a diff, written on a yes, refused if the file changed
  since it was shown. A value arrives in its place; the layout does not change to make it. Operations is the same on every run (the strip, what stands out, the
  operations: every Time chart is kept); Output is the output beside the operations (its terminal, while the program
  runs; the inspector comes in from the edge there). Group by is in one place: the Time pane's table by kind.
- **One settings width.** Settings and Endpoints are `FORM` wide, so their edges line up across the tabs.
- **Tables fit their own width.** The operation's name takes the room the others leave; notes, then bars go as
  the table (not the window) narrows — from the end only: DataTable keeps a column's state by its place. A
  table whose columns are set by hand gives its free width to the column that would be cut (a request's
  target, an upload's key), and a column of dates is as wide as the widest date in either language.
- **A run of any size.** A run's view carries its totals, its signals, its findings and the first page
  of its operations; the table holds a window of rows over however many there are (`Operations`, `paged.ts`)
  and asks for the rest as it scrolls, sorts or is narrowed — sorted and narrowed where the operations are
  kept, never in the interface. The inspector reads one operation whole when it is chosen. A shared page holds
  its run whole and answers the same table from it (`operations.ts`).

## One rendering per concept

| Concept | Rule |
|---|---|
| HTTP status | `StatusMark`: a dot in its tone and the code in mono (a success muted); a request a fault scenario answered has the injected dot, and says so in words beside it |
| Count | `count()`, tabular, never mono; a section's count is "Title · n" |
| Size | `bytes()`, tabular, at the end of its column |
| Duration | `duration()` (0.4 ms, 840 ms, 2.35 s, 3 min 05 s). One word per meaning: **Took** for how long an operation or a run lasted, **Waiting** for a program's time on the store, **Latency** for one request |
| Time | one clock, the reader's hour cycle: `clock()` in lists (`14:02:11.204`, `2:02:11.204 PM`), every row of a day's group to the second when one needs it; `date()` in headers, never raw ISO |
| Cost | `cost()` with its currency; one cost one writing on a pane (a column's small figures as `costParts` writes them, "0.0072", never "<0.01" beside it) |
| Key or path | `Path`: mono, on one line, cut in its middle with no space against the cut, never cut and wrapped; keys listed together share their prefix as `…/` (`shortKeys`), each keeping its folder and what tells it apart |
| Command | mono, `$ ` before it, variables' values hidden |
| Opening | "Open …", a chevron on rows |
| Removing | "Delete" for data (a run, a version, objects), "Remove" for configuration (an endpoint); the trash icon, a confirmation, so both end with `…` |

## Surfaces

- **Base**: `bg-background`, regions separated by hairlines (`border-border`), no
  shadows. **One surface level**: the operations and the output fill their pane bare (a hairline under their
  titles); cards (`bg-card`, `rounded-(--radius-card)`) group a few related values; no card inside a card, and no
  section heading over a titled card. The Time pane's charts are not boxed: each group is a section under a hairline
  and its name, its charts on the card's fill without its edge (`Chart flat`); a chart's reasons are a plain list
  under it.
- **Three shadows** (`SHADOW`, `nsh.json` `tailwind.shadow`): `control` (a segment, a switch's thumb), `popup`,
  `modal` (dialogs, side panels).
- **Popups** (menus, selects, the endpoint switcher, a figure's preview, tooltips, toasts): `POPUP` — the popover
  surface, one border, one radius, one shadow, and on macOS the material of `ui/material.ts` (nothing is painted over
  glass; a blur's fill is 0.72); they come in with `POPUP_MOTION`.
- **Side panels** (Activity, a narrow window's inspector), solid: `SidePanel`
  in three widths (narrow 420, default 600, wide 760) with a `PanelHeader`; they start
  below the title bar and close with Escape, the scrim or Close. The endpoint form is a
  card in place over the list, which stays under it (a sheet in the Settings window
  would cover its tabs); while it is open its Save is the page's one primary. So is the Record… form's Start
  recording: while it is open, the command bar's Run is an outline.
- **Dialogs**: short decisions only (a typed confirmation, the replay target), over
  the scrim, in two widths: 480, and 640 for one that lists, centred in the room under the title bar and never over
  it. A dialog that lists (the trial's plan) is `steady`: at least 480 pt
  high, growing with what it holds up to the room, its body scrolling inside with its edges fading; what follows a
  decision (a trial's verdicts) is on the page it is about (the run's History), never in a dialog. A dialog's intro is set at the body's leading; a command in it is one line.
- **Inside a card or the inspector, nothing is boxed again**: a `KeyValue` or a `SimpleTable bare` has hairlines
  between its rows only, no outer border and no rules between columns; names are sans and muted, mono is for
  identifiers. Twin cards stand apart by their gap, with no rule between them, and a split between two cards
  (`SPLIT_GAP`) draws no hairline until the pointer finds it. Code inside a card is a well: a muted fill, no border.
- **Quiet chrome** (`REVEAL`): a row's trash or Decode stands quiet at rest and full under the pointer, on the
  selected row, or while the keyboard is inside the row — never hidden, so a pointer finds it; an endpoint's test, edit and
  removal are behind its `⋯`, how its last test went a dot before its name. A table's sort mark shows on its sorted column and under the pointer, right after its title
  (`titleCells`: every DataTable's titles, drawn one way).

## Actions

- **Primary** is the default commit of its area, the one Return runs: Run, Save, the
  typed confirmation, Start recording. Adding, opening, downloading and scanning again
  are outline or ghost.
- `…` ends a command exactly when it asks something more before it acts: a dialog, a sheet, a menu or a window
  that needs input (Add endpoint…, On another store…, Rename…, Delete…). A command that
  acts at once, or only shows something, has none (Open in a window, Share as a web page, Versions, Measure, Show
  code change). A state has its verb as its label ("Clear baseline", not "Baseline ✓ — clear").
- Secondary commands live in a visible menu (`⋯`) or a context menu, and every one has
  another path (the palette, a shortcut, the inspector).
- **One header pattern.** A run's header is its command (one line, regular mono, cut in its middle; where and when it
  ran in its tooltip), then one primary (Run again, an outline while a diagnosis's Apply shows in the inspector; Stop while its
  program runs) and `⋯` — where and when it ran
  first, then Try under faults… and On another store…, also in the palette's "This run". Every Buckets section opens on the same
  head (`ToolBar`): its scope (the bucket and prefix; its tab above it names the section), its actions at the end,
  each also in the palette and on its shortcut
  (`⇧⌘R` scans again everywhere); the title bar says the place only, and nothing repeats it.
- **The object inspector** is one list (`KeyValue`: size, type, modified, class, then ETag, checksums and encryption
  where the object has them, and its metadata), its response headers the one section that opens; Download and
  Versions on its row, what copies it (its S3 URI, a presigned URL for an hour) behind `⋯`. Versions open in its
  place, with the way back; a key deleted, which lists nowhere, is found by its name from the filter that finds none.
- **One filter mode**: a field narrows what is listed; where nothing listed matches, the empty list offers every key
  under the prefix searched (and that key's versions), and the matches take the listing's place until closed.
- Destructive actions are read-only by default and go through a dry run and a typed
  confirmation; the result is in the audit log (Activity › Changes).

## Charts

Every chart is Native Shell's `Plot`, drawn natively from the rows, the pointer, tooltips and fading followed in
Rust, never a hand-drawn canvas. **One chart system** (`src/ui/plots/`: its constants and the one frame, legend,
tooltip and axes in `system.tsx`, and a file per family of charts — `traffic`, `latency`, `errors`, `where`,
`runs`, `operation` — behind one index; Capacity's three charts in `src/ui/charts.tsx` are drawn with its
constants): every constant a chart is drawn with is exported from `system.tsx` and defined nowhere else, and
`scripts/lint-charts.py` counts them.

- **One question per chart**: its title is the question it answers, in both languages ("Where did the time
  go?", "时间花在了哪里？"); its sentence and `accessibilityLabel` the answer, computed from what it draws over the
  stretch shown (`plots/answers.ts`: "2 requests failed, both 503 SlowDown, between +10 ms and +20 ms", "Most
  requests were GetObject (82%)"), never how to read it, in two lines at most (the whole of it in the title's popover). How
  to read it is the frame's `how`: the title opens it (`HowTitle`), in a popover a press, Return or a tap opens; no
  mark stands beside the title. A title is a short question (two lines at most), its unit said in the sentence or on
  the axis, so cards abreast stand level.
- **Five charts first** (45.0), in the order one asks: where the time went, the run over time, what sent the requests, which
  step moved, what the changes would save. They are the pane's first group, **The run**; every other chart is under them. **One pick**
  (a state, a function, a process, a problem) is all of theirs: what is not its goes quiet, in each.
- **A state has one colour** in every chart (`familyOf`, `FAMILY_SWATCH`): the store `chart-1`, computing `chart-2`, waiting for anything
  else `chart-4`, starting, loading and exiting `state-around`; what is not known is the bare track. lint-palette holds the four apart.
- **One reading order** on the Time pane: five groups, **The run, Traffic, Latency, Errors, Where** (each a section under a
  hairline and its name; each chart says its question), every chart
  shown (none behind "more"); Latency opens with the table by kind of request. Two abreast where there is room, a last
  one alone takes the row. **A chart shows what the run has**, and returns as soon as it has it: under twenty requests
  totals, never a rate or a percentile over time (no bands, no bytes a second, no kinds; the share that failed says
  "2 of 9 requests failed" and draws nothing); the kinds over time with two kinds or more; the cost over time from a
  cent; lanes where two requests overlapped (else their sentence alone, "One request at a time"); the failures over
  time where something failed (an error-free run's answers table says it); a table's column where a row has
  something in it (no Errors column where none failed): 0 pt for nothing. The strip over the operations shows
  wherever the timeline does (one rule, `hasTimeline`), and a chart over time zooms only to the run's one stretch.
- **No hidden views**: a chart has no switch between views. A view of its own is a card of its own (the latencies as
  a grid, the requests by size, the bodies' speed by size, the prefixes by their busiest second); a view another
  chart already gives is not drawn twice (the kinds over time are the table by kind; the waiting by line of the
  program is Group by's; the prefixes by cost are "What did the requests cost?").
- **One selection**: the stretch of time chosen — a slice pressed on the Operations strip, or two on the Time pane's
  timeline — is one state of the run, said as one chip (what narrows, and its ✕) over both panes. Charts over time
  zoom to a stretch of two slices or more (one slice is marked, the rest quiet); every other chart is
  reckoned again from the requests that started in it (`runs.stretch`). Every chart keeps its sentence,
  reckoned over the stretch, with the stretch beside it ("… · in +200 ms – +400 ms"); a shared page, which cannot
  reckon, says "of the whole run". A slice or stretch where no request began does not become the stretch.
  A sentence that states a percentile of fewer than twenty requests carries the tile's mark ("· of only 8
  requests"), over the stretch it is of.
- **One frame** (`Chart`), used by every chart — the Time pane's, Capacity's, History's comparison, the trends, the
  waterfall, the shared page: a card with the question as its title, a sentence that answers it
  (two lines at most, the whole of it in the title's popover), an act at the title's end (`action`: the timeline's let-go), the plot, its `legend`, and `empty` said in
  the plot's room. A card is as high as its content: a chart of two bars is not stretched to its neighbour's
  height. The Time pane is a list of chart descriptors drawn by one loop, a virtualized `List` in the pane's
  scroll (`viewport="parent"`): a chart is built as it comes into view. `CHARTS` names the chart
  components (a `Plot` anywhere else fails the lint, as does a chart used outside a frame); `FRAMED` those that
  draw their own frame (`RunTrend`); `MARKS` what is not a chart and stands in none: a run's `Sparkline` in its
  row and the shape strip under a run's header (`RunShape strip`).
- **One left edge**: rows' names in one gutter (`GUTTER`, 176 pt, `AXIS_LABEL`), wide enough for
  "GetObject, not found" whole; a legend or a note under a chart of rows starts at the plot's edge (`gutter`). Flows
  have the same gutter either side.
- **One row pitch**: 28 (`PITCH`, `rowsHeight(n)`) for every chart of rows (time spent, chains, the waterfall, the
  heat map, the dumbbells, Capacity's bars). Charts that are not rows have a height of their
  own, each named once: a map of areas (`TREEMAP`, one height for every one), requests against time or size
  (`PLOT`), the timeline (`SHAPE`) and the strip under a run's header (`SHAPE_STRIP`), lanes (as many as ran
  at once), flows (`FLOWS`), the thin strips (`STRIP`: the trends, a trial over its clean run),
  the stack (`STACK`) and a mark (`MARK`). **A bar's thickness** is one of `BARS` (rows, pairs, slices, buckets)
  or `CELLS`, **its tip** one of `TIP` (across, up, down, a span, a cell, an area, a mark): no literal padding,
  radius or height in a chart, and none on a chart in a page.
- **One legend** (`Legend`): a round swatch, one gap, in a row that wraps, with what else is to be said under the
  chart after it (`ChartNote`). **One tooltip** (`ChartTip`): the popup surface, a title and a line or two of
  figures, beside the pointer at one offset — every chart has one, Flows, the trends and the distribution
  comparison included. **One fade** (`INACTIVE`, 0.4) for what the pointer is not on, **one outline** (`HOVER`) for
  what it is on, one band or line under it (`CROSS_BAND`, `CROSS_LINE`). A mark a few points high (`Sparkline`)
  stands on a baseline and is drawn at full strength, so it reads in dark.
- **Colors are roles.** Outcomes in their status tokens (`bar` for ok, `status-miss`, `status-client`,
  `status-server`; `status-injected` for what a fault scenario answered, whatever it looked like: on the timeline's
  stack, an operation's row, the Errors tile and its line, never a store failure's red) — one failure one
  colour everywhere: errors all the program's own (4xx) are `status-client` on the tiles and figures too; a quantity in
  `chart-1`, a second in `chart-4` (blue and orange: apart for every eye); tails and percentiles in a quiet
  `muted-foreground` (dashed for a line), never an error's color; retries in `info`; a throttle in `warn`, lighter,
  apart from the other 5xx; before is `muted-foreground/30`, after by how it moved (`chart-1` fewer, `chart-4` more:
  never green against red). lint-charts holds these pairs apart under deuteranopia and protanopia. What a selection
  leaves out turns `bar-track`, it does not disappear.
- **One time axis** (`TimeAxis`), under every chart over time — the timeline and the strip on Operations, lanes,
  bytes, latency's bands and its grid, the scatter, errors and their rate, chains, the prefix heat
  map, a trial over its clean run (`OVER_TIME` names them): the same round moments (`timeTicks`: 1, 2 or 5 of a
  power of ten apart, three or four of them) over the same stretch (`runSpan`, or the zoom), each said from
  the run's start (`+200 ms`, `sinceTick`). A chart of slices puts a tick on the slice its moment falls in.
  A length of time on an axis (the waterfall, from its operation's first request) has the same ticks, said as
  lengths. lint-charts fails a `PlotAxis` that writes a moment anywhere else.
- **One value scale** (`ValueAxis`) on every chart of counts (`COUNTS`: the timeline, the bands, the histogram,
  bytes, errors and their rate, sizes, a trial over its clean run): zero and the peak with its unit
  ("24 requests", "538 KiB/s"). The peak is on a chip inside the plot over its own line, in the headroom every such
  chart leaves above its peak (a fifth of it), so it stands on no mark; zero is outside the plot beside the
  baseline, in the frame's padding. Where every bar says its own count over itself (the histogram), the scale
  writes zero alone. A second quantity has its tick at the far edge (in
  flight on the timeline, the share done on the histogram). Latencies on a log scale are drawn as logs, the
  ticks saying times.
- **A budget on its chart**: `sonde.toml`'s `max-errors` (as a share of the run) and `max-waiting` (over the runs) are
  dashed lines with a chip ("budget 2 s"); the sentence says how far the run is.
- **Out and kept**: a chart's title row holds only its title: no export button (its data is `sonde show -f json`'s); the
  stretch chosen goes into a `sonde://` link and a shared page's `#range=` (D-123: still two presses).
- **A whole legend**: every colour and every line a chart draws is named under it — the timeline's stack, its
  line of requests in flight, the findings' numbers and a trial's faults; the scatter's outcomes and its p95.
- **The histogram**: each bar says how many requests it holds; the share done by each time is a dashed line on
  a scale of its own, never a bar's label; its tail is named by the share it really holds. A bar of none beside
  one with a count says "0" on a sliver (`ZERO_SLIVER`): a bar of no value is not drawn, nor its label.
- **Latency's bands**: the median a line, the body (median to p95) and the tail (p95 to p99) two tones of their
  own (`latency-body`, `latency-tail`) that pass 3:1 against each other and against the card, in light and in
  dark (lint-charts computes it). Beside them, a card of its own, the same latencies as a grid (slices by buckets
  of latency, a cell's tone how many): what a band averages away.
- **Quiet frames**: hairline grids (`stroke-border`), no axis lines, small tabular labels in `text-caption`
  `muted-foreground`; bars' tips rounded, their bases square; labels at the bars' ends rather than a value axis.
- **A press acts on what the pointer is over** (a slice narrows the operations; a dot or a bar opens its request);
  the plot sits in a pressable view, as the plot takes no presses itself. With no pointer over a mark (Return, or a
  press between bars) it acts on the row that weighs most — the busiest slice, the slowest request, the latest run —
  else the first (`pressedRow`): a press never does nothing.
- **One moment across a pane's charts**: the moment the pointer rests on in one time chart is marked in the others
  of the same pane (`focusOf()`, the pane's own: two windows do not mark each other's).
- **Findings on the shape**: a number over a slice is the finding of that number, where it begins (several that
  begin together are said in order, "1, 2, 3"); the frame's legend says so, and the slice's tooltip names the
  findings that begin in it.
- **A trial against its clean run**: on a trial's run the Time pane opens its Traffic with the trial drawn
  over the clean run on one axis (the requests sent so far — a count, never a rate a few requests would leap — then the median latency), and a rule in the injected tone
  at every moment sonde answered in the store's place — on that chart, on the timeline and on the strip.
- **By kind of request**: Latency opens with a table (`GroupTable`) — requests, error share, median, p95, p99, the
  share of the waiting, the cost (its unit once, in its title) — sortable, its last columns going first where it is
  narrow, a row pressed the operations of that kind. Its title row is Group by: kind, prefix, code line, size or key,
  the same table by that ("Which prefixes were slow or failed?"), a code line's row its operations through the
  caller chip. A percentile of fewer than
  twenty requests is marked `~`. It stands on the Time pane, not over the operations:
  the Operations pane lists what the program did in order, and this is a reading of the same requests as
  figures, beside the charts it summarises.
- **Errors**: the counts by class, and beside them the rate (the share of each slice's requests that failed);
  every answer in a table with headings, none left out (it scrolls), a fault scenario's in the injected tone.
- **Two runs**: no tiles; each chart's sentence carries the figures before → after (over time: the requests and the
  time each took, then the waiting, errors and cost; latency: the median and p95); equal figures are said once with
  no change beside them, in a sentence, a dumbbell or a prefix ("5", never "5 → 5"); a figure marked too few to tell (`~`) is neither green nor red; between two different programs nothing
  is better or worse, and nothing is green or red. A dumbbell's figures stand on its own line, over an axis. The
  title says one day once, then the two times.
- **Motion**: an appear of 420 ms ease-out per new data (`appearGeneration`), updates gliding in 260 ms; nothing
  moves with reduced motion.
- **Lanes**: every request on the first lane free at its start, a run of cells from start to end in its
  outcome's color; requests of a lane alternate two shades. What ran at once is stacked, what waited is in a row.
- **Fewer is the ok tone, more the error's**, in every chart that compares; a throttle is `warn`, a failure
  `status-server`, a retry `info`; the slow tail is `chart-tail`, never an error's color.
- **Flows and grids**: a Sankey shows few nodes (top operations and prefixes, the rest "other"), outcomes in their
  status colors, ribbons a gradient from source to target; a heat map ramps from `heat-low` to `heat-high`
  (`HEAT_RAMP`, tones of its own that lint-charts holds apart from the card, so one request reads in dark too) by
  the square root of its counts.
- **Annotations over legends**: a chart names its notable point in place (`PlotLabel`), a baseline is a dashed line.
- Times read from the run's start (`+230 ms`, `2.35 s`); costs to two significant digits under a cent.

## Pictures

What a screen must hold is held by its layout, not its pixels: `tests/layout.test.tsx` walks the tour at the widest
and the least window, in English and Chinese, and fails a view past the window, a text cut that is not clamped to
whole lines (`line-clamp-*`, `truncate`), a button over another, or a chart with no room. The screenshot tour
(`scripts/shots.sh`: wide, least, dark, Chinese) is the record: CI reports what changed since main's run before,
with difference images, and holds nothing. Screens that chart what the tour's run measured move between runs of the
same code (`LIVE` in `scripts/shots-diff.py`).

## Motion

Short, and only to explain a change; nothing moves with reduced motion (`motion-safe:`). One spring, the kit's and no
one else's (`SPRING`: stiffness 620, damping 45, a damping ratio of 0.9: it settles in about 300 ms and passes its
target by under half a percent). It times itself: there are no lengths and no other ease.

| Change | Motion |
|---|---|
| Hover, a state's colour | `TRANSITION` |
| Press (Button, IconButton, a segment; ListRow, Card, a place) | `PRESS`: its colour on the desktops (their controls do not move); on a touch screen it sinks to 0.97 (0.99 for what is wide) |
| A popup opens (select, combobox, date picker, a figure's preview) | `POPUP_MOTION`: from just above, 0.97 and clear; leaves by fading |
| A dialog opens | `Modal`: the palette's fade |
| A selection moves (a segment, a switch) | `GLIDE` |
| A section opens (`Disclosure`) | the reveal, on `SPRING` |
| A progress value changes; one unknown | `ProgressBar` glides; sweeps (still under reduced motion) |
| A toast comes and goes | `TOAST_MOTION`, from its corner |
| A run's operations, the inspector, cards | `glideLayout()`: move into place, what comes and goes fades |
| A chart | draws in and glides on Plot's own lengths (`MOTION`); the keys step its hover on `SPRING` |

## Words

Sentence case, no final period on labels, `…` for commands that ask for more (and only those: see Actions).
A trial's scenario is said in words (`scenario.<name>`: "The store asks to slow down") with its id in mono beside
it, as `sonde run --trial` takes it, and what it does and how hard it presses in a line under them
(`scenario.about.<name>`; a project's own scenario keeps the line its `sonde.toml` gives). The trial's dialog
says the limit the program runs under and lets it be changed; **Stop** ends a running trial and is its own
word (nothing dismisses the dialog while it runs), the time it has taken counts beside its progress, and a
finished scenario opens its own run. Verdicts are in one place, the History's Under faults: a line per scenario — the
scenario and its id, why it is not "survived" and its history ("Broke in 3 of 3 runs, since 08:33") in one quiet line
cut at its end, its standing at the row's end, a chevron to its run; what to change is the trial finding's fix, in the
inspector.
A run and its trials are apart: a run's row says nothing of its trials (its History does), never a red "Broke" on a
run that exited as it did. The run header says what found nothing beside what failed
("0%", and under it "67% not found"). A dialog that acts is titled and committed by its act and count ("Abort 2
uploads"), and a section's fix is its primary (Buckets' "Add abort rule…"; aborting by hand is outline); a
figure's place holds a figure or says there is none ("Not measured"), never a verb. A figure keeps its unit
(`duration`, `bytes`: a space that does not break). A recording is a **run**, in every word a
reader or a developer sees. One word for the example and one for the demo ("Open
the example", "Start the demo"). Nouns for places (Runs, Buckets, Activity), verbs for commands. Chinese is
written, not translated: `桶`, `未完成的上传`; a place, a tab, a button and a kind of thing each have a word of
their own (运行记录 the place Runs, 新建运行 a new run, 启动 the command bar's button, 历史 a run's History tab; 操作 what
a program did (an operation), 请求类型 a kind of request (GetObject: "kind of request", never "operation"), 动作 the palette's commands; 测试用桶 where probes write, 临时桶 what they may create; 未通过 a
broke trial, 失败 a failed request, job or budget). What sonde says about a run comes from
phrases, whose words in both languages are the locale files' `phrase.` and `core.` keys: Rust reads the English
there too, so a sentence lives in one place.
