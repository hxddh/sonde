#!/usr/bin/env python3
"""Palette lint: the colours a chart sets side by side are told apart, by every eye, in light and in dark.

Read from where the charts take them, never from a list of its own:
- `SIDE_BY_SIDE` in app/src/ui/plots/system.tsx: each set of tokens one chart draws together (a stack's parts, a
  legend's swatches); `SPLIT_TONE` there (where a run's time went) and `OUTCOME_TOKEN` (a request's outcomes, every
  chart of requests);
- `FAILURE_FILL` in app/src/ui/plots/errors.tsx (the failures' stack, alpha and all);
- `PALETTE` in app/src/ui/charts.tsx (Capacity's cycle of categories);
and the tokens' values in app/theme.json.

Each two of a set are 10 apart at least (OKLab distance ×100, a colour with an alpha laid over the card first) as
seen with normal vision and under deuteranopia, protanopia and tritanopia (Machado, Oliveira and Fernandes 2009,
severity 1, in linear RGB), in the light theme and the dark one. A categorical cycle holds no alarm hue (`chart-5`,
the failures' red): a fifth prefix read as a failure. The last line is `… ok` or `… failed`.
"""
import json
import math
import re
import sys
from pathlib import Path

root = Path(__file__).resolve().parent.parent
app = root / "app"
APART = 10
failed = False


def say(path, why):
    global failed
    print(f"{path}: [palette] {why}")
    failed = True


def tokens_in(text):
    """The theme tokens a run of class names or quoted names draws with, in order (`fill-warn/55` → `warn/55`)."""
    out = []
    for m in re.finditer(r'"(?:fill-|bg-)?([a-z][a-z0-9-]*(?:/\d+)?)"', text):
        out.append(m.group(1))
    return out


system = (app / "src" / "ui" / "plots" / "system.tsx").read_text()
errors = (app / "src" / "ui" / "plots" / "errors.tsx").read_text()
charts = (app / "src" / "ui" / "charts.tsx").read_text()

sets = {}
m = re.search(r"export const SIDE_BY_SIDE = \{(.*?)\n\} as const;", system, re.S)
if not m:
    say("app/src/ui/plots/system.tsx", "no SIDE_BY_SIDE: the sets of colours charts draw together")
else:
    for name, body in re.findall(r"^\s+(\w+): \[(.*?)\],?\s*(?://.*)?$", m.group(1), re.M):
        sets[f"SIDE_BY_SIDE.{name}"] = tokens_in(body)
m = re.search(r"export const SPLIT_TONE = \{(.*?)\n\} as const;", system, re.S)
sets["SPLIT_TONE"] = re.findall(r'fill: "fill-([a-z0-9-]+(?:/\d+)?)"', m.group(1)) if m else []
m = re.search(r"export const OUTCOME_TOKEN[^=]*= \{(.*?)\};", system, re.S)
sets["OUTCOME_TOKEN"] = tokens_in(m.group(1)) if m else []
m = re.search(r"export const FAILURE_FILL[^=]*= \{(.*?)\};", errors, re.S)
sets["FAILURE_FILL"] = tokens_in(m.group(1)) if m else []
m = re.search(r"const PALETTE = \[(.*?)\] as const;", charts, re.S)
palette = tokens_in(m.group(1)) if m else []
sets["PALETTE"] = palette
for name, toks in sets.items():
    if len(toks) < 2:
        say("app/src/ui", f"{name}: fewer than two colours read (a set the lint cannot see is no set checked)")
for alarm in ("chart-5", "status-server"):
    if alarm in palette:
        say("app/src/ui/charts.tsx", f"PALETTE cycles into {alarm}: a category drawn in the failures' red reads as a failure")

theme = json.loads((app / "theme.json").read_text())["cssVars"]


def oklch_rgb(oklch):
    L, C, h = (float(x) for x in re.match(r"oklch\(([\d.]+) ([\d.]+) ([\d.]+)", oklch).groups())
    a, b = C * math.cos(math.radians(h)), C * math.sin(math.radians(h))
    l, m_, s = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3, (L - 0.1055613458 * a - 0.0638541728 * b) ** 3, (L - 0.0894841775 * a - 1.2914855480 * b) ** 3
    rgb = (4.0767416621 * l - 3.3077115913 * m_ + 0.2309699292 * s, -1.2684380046 * l + 2.6097574011 * m_ - 0.3413193965 * s, -0.0041960863 * l - 0.7034186147 * m_ + 1.7076147010 * s)
    return [min(1, max(0, x)) for x in rgb]


def oklab(rgb):
    r, g, b = rgb
    l, m_, s = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b) ** (1 / 3), (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b) ** (1 / 3), (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b) ** (1 / 3)
    return (0.2104542553 * l + 0.7936177850 * m_ - 0.0040720468 * s, 1.9779984951 * l - 2.4285922050 * m_ + 0.4505937099 * s, 0.0259040371 * l + 0.7827717662 * m_ - 0.8086757660 * s)


EYES = {
    "normal vision": None,
    "deuteranopia": [[0.367322, 0.860646, -0.227968], [0.280085, 0.672501, 0.047413], [-0.011820, 0.042940, 0.968881]],
    "protanopia": [[0.152286, 1.052583, -0.204868], [0.114503, 0.786281, 0.099216], [-0.003882, -0.048116, 1.051998]],
    "tritanopia": [[1.255528, -0.076749, -0.178779], [-0.078411, 0.930809, 0.147602], [0.004733, 0.691367, 0.303900]],
}


def seen(rgb, m_):
    return rgb if m_ is None else [min(1, max(0, sum(m_[i][j] * rgb[j] for j in range(3)))) for i in range(3)]


def colour(mode, tok):
    """A token as drawn on the card (linear RGB): its alpha laid over the card's colour."""
    name, _, alpha = tok.partition("/")
    t = theme[mode]
    if name not in t:
        return None
    c = oklch_rgb(t[name])
    if alpha:
        a = int(alpha) / 100
        card = oklch_rgb(t["card"])
        c = [a * x + (1 - a) * y for x, y in zip(c, card)]
    return c


least_seen = []
for mode in ("light", "dark"):
    worst = (math.inf, "")
    for name, toks in sets.items():
        for i, x in enumerate(toks):
            for y in toks[i + 1 :]:
                cx, cy = colour(mode, x), colour(mode, y)
                if cx is None or cy is None:
                    say("app/theme.json", f"{name}: no {x if cx is None else y} in the {mode} theme")
                    continue
                d, eye = min((100 * math.dist(oklab(seen(cx, m_)), oklab(seen(cy, m_))), eye) for eye, m_ in EYES.items())
                if d < worst[0]:
                    worst = (d, f"{x}/{y}")
                if d < APART:
                    say("app/theme.json", f"{name}: {x} and {y}, {mode}, are {d:.1f} apart under {eye}: under {APART}")
    least_seen.append(f"{mode} {worst[0]:.0f} ({worst[1]})")
# words: each `-text` token on every surface it is written on and on its own tone's badge (a 12% tint), and what a
# filled button says on its fill: WCAG's 4.5:1
READS = 4.5
FILL = {"primary-text": "primary", "info-text": "info", "warn-text": "warn", "ok-text": "status-ok", "client-text": "status-client", "fail-text": "status-server", "refused-text": "status-refused", "injected-text": "status-injected"}


def encoded(c):
    return [12.92 * x if x <= 0.0031308 else 1.055 * x ** (1 / 2.4) - 0.055 for x in c]


def tinted(fill, under, a=0.12):
    both = [a * x + (1 - a) * y for x, y in zip(encoded(fill), encoded(under))]
    return [x / 12.92 if x <= 0.04045 else ((x + 0.055) / 1.055) ** 2.4 for x in both]


def ratio(x, y):
    lo, hi = sorted(0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2] for c in (x, y))
    return (hi + 0.05) / (lo + 0.05)


faintest = (math.inf, "")
for mode in ("light", "dark"):
    t = theme[mode]
    for name in [n for n in t if n.endswith("-text")]:
        if name not in FILL:
            say("app/theme.json", f"{name}: say in lint-palette.py's FILL which tone it writes")
    said = [(n, s, colour(mode, n), colour(mode, s)) for n in [*FILL, "muted-foreground"] for s in ("card", "background", "inspector")]
    said += [(n, f"{f}'s badge on {s}", colour(mode, n), tinted(colour(mode, f), colour(mode, s))) for n, f in FILL.items() for s in ("card", "background")]
    said += [(f"{b}-foreground", b, colour(mode, f"{b}-foreground"), colour(mode, b)) for b in ("primary", "destructive")]
    for name, on, a, b in said:
        r = ratio(a, b)
        faintest = min(faintest, (r, f"{name} on {on}, {mode}"))
        if r < READS:
            say("app/theme.json", f"{name} on {on}, {mode}, is {r:.2f}:1: under {READS}:1")
for path in sorted((app / "src").rglob("*.tsx")):
    for i, line in enumerate(path.read_text().split("\n"), 1):
        for word in re.findall(r"text-(?:primary|info|warn|status-(?:ok|client|server|refused|injected))(?![\w-])", line):
            say(str(path.relative_to(app.parent)), f"line {i}: {word} writes words in a mark's colour: its `-text` token")
pairs = sum(len(t) * (len(t) - 1) // 2 for t in sets.values())
print(f"palette: {len(sets)} sets, {pairs} pairs, each {APART} apart for every eye (normal, deuteranopia, protanopia, tritanopia); closest {'; '.join(least_seen)}; words at {faintest[0]:.1f}:1 or more ({faintest[1]}): {'failed' if failed else 'ok'}")
sys.exit(1 if failed else 0)
