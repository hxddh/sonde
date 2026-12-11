#!/usr/bin/env python3
"""What changed on screen since the tour before: a report, never a verdict.

    scripts/shots-diff.py BEFORE_DIR AFTER_DIR OUT_DIR

For every screenshot in both runs, the share of pixels that changed (a pixel
counts past a difference of 16 of 255, so font smoothing does not); those
past 0.5% get a before | after | difference image in OUT_DIR. Prints a
Markdown table (CI's shots-report appends it to the job summary), new and
gone screens included, and exits 0: the tour's pictures are a record, and
what a screen must hold is app/tests/layout.test.tsx's to say.

`fingerprint` and `same_picture` (a picture's mean grey in a 40 × 25 grid,
each cell one of 16 levels; two match when no more than `tolerance` cells
differ by more than one level) are what scripts/check-readme-images.py
tells the README's pictures from the tour's with.
"""
from __future__ import annotations

import base64
import sys
import zlib
from pathlib import Path

from PIL import Image, ImageChops

GRID = (40, 25)
LEVELS = 16
# cells that may differ by more than a level and still be the same picture
TOLERANCE = 6
# the demo's run is timed live: a loaded machine moves its milliseconds a
# digit or two (the beats are fixed, the store's answers a millisecond late)
DEMO_TOLERANCE = 12
# the tour's own runs, shown on Operations (35.0: a run that ends with
# findings opens there): each operation's clock time and the strip of its
# requests over a few milliseconds are measured anew each tour
LIVE_TOLERANCE = 30
LIVE = ("-02b-ran", "-02i-trial-run")


def tolerance(name: str) -> int:
    """The cells a picture may differ by: more for the demo's and the tour's live runs."""
    if any(x in name for x in LIVE):
        return LIVE_TOLERANCE
    return DEMO_TOLERANCE if "-01a-demo" in name or "-01b-demo" in name else TOLERANCE
# the share of pixels past which a screen changed (and the difference that makes a pixel count)
CHANGED_PCT = 0.5
PIXEL = 16


def fingerprint(path: Path) -> str:
    """A picture's grid of mean greys, a level each, compressed."""
    im = Image.open(path).convert("L").resize(GRID, Image.Resampling.BOX)
    cells = bytes(v * LEVELS // 256 for v in im.tobytes())
    return base64.b64encode(zlib.compress(cells, 9)).decode()


def cells(fp: str) -> bytes:
    return zlib.decompress(base64.b64decode(fp))


def distance(a: str, b: str) -> int:
    """How many cells of two fingerprints differ by more than a level (every one, for grids that differ)."""
    x, y = cells(a), cells(b)
    if len(x) != len(y):
        return len(x) or 1
    return sum(1 for p, q in zip(x, y) if abs(p - q) > 1)


def same_picture(a: str, b: str, name: str) -> bool:
    """Whether two fingerprints are of the same picture (within the cells `name` may differ by)."""
    return distance(a, b) <= tolerance(name)


def diff(before: Path, after: Path, out: Path) -> int:
    out.mkdir(parents=True, exist_ok=True)
    a_names = {p.name for p in before.glob("*.png")} if before.is_dir() else set()
    b_names = {p.name for p in after.glob("*.png")} if after.is_dir() else set()
    rows = []
    for name in sorted(a_names & b_names):
        a = Image.open(before / name).convert("RGB")
        b = Image.open(after / name).convert("RGB")
        if a.size != b.size:
            rows.append((100.0, name, f"size {a.size} → {b.size}"))
            continue
        d = ImageChops.difference(a, b).convert("L").point(lambda v: 255 if v > PIXEL else 0)
        changed = sum(d.histogram()[255:]) / (a.size[0] * a.size[1]) * 100
        if changed > CHANGED_PCT:
            w, h = a.size
            sheet = Image.new("RGB", (w * 3, h), "white")
            sheet.paste(a, (0, 0))
            sheet.paste(b, (w, 0))
            sheet.paste(Image.composite(Image.new("RGB", a.size, (230, 30, 60)), b.point(lambda v: v // 3), d), (w * 2, 0))
            sheet.save(out / name)
        rows.append((changed, name, ""))
    changed_rows = [r for r in rows if r[0] > CHANGED_PCT or r[2]]
    print("### Screens against the tour before\n")
    print(f"{len(a_names & b_names)} compared · {len(changed_rows)} changed · {len(b_names - a_names)} new · {len(a_names - b_names)} gone\n")
    if changed_rows or a_names ^ b_names:
        print("| screen | changed | |\n|---|---:|---|")
        for changed, name, note in sorted(changed_rows, reverse=True):
            # (the screens that chart what the tour's own run measured move between runs of the same code)
            live = "measured anew each tour" if any(x in name for x in LIVE) else ""
            print(f"| {name} | {changed:.1f}% | {' · '.join(x for x in (note, live) if x)} |")
        for name in sorted(b_names - a_names):
            print(f"| {name} | new | |")
        for name in sorted(a_names - b_names):
            print(f"| {name} | gone | |")
        print()
        print("A record, not a gate: the before | after | difference images are the `sonde-shots-diff-<platform>` artifact. "
              "What a screen must hold (in the window, nothing cut, nothing over a button) is held by app/tests/layout.test.tsx.")
    else:
        print("No screen changed.")
    return 0


def main(argv: list[str]) -> int:
    if len(argv) != 3:
        print(__doc__, file=sys.stderr)
        return 2
    before, after, out = (Path(a) for a in argv)
    return diff(before, after, out)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
