#!/usr/bin/env python3
"""The README is this version's: its pictures are there, and it and the docs
name the action at this version's major.

    scripts/check-readme-images.py                  # lint, every change
    scripts/check-readme-images.py --against DIR    # the tour's report: pictures of this tour (needs Pillow)

Each picture `scripts/shots.sh` copies into docs/images (its MAP, with
SONDE_README=1) must be there. Every `hxddh/sonde@vN` in the README, docs
(not their history), action.yml, install.sh and the workflows must be
Cargo.toml's major.

With `--against DIR` (a tour's pictures: CI's shots-report, on the
sonde-shots-linux artifact) it also says which README pictures are no longer
that tour's screens, by the fingerprint `scripts/shots-diff.py` tells
pictures apart with: advice to retake them (`SONDE_README=1 sh
scripts/shots.sh`, or copy them from the artifact), never a failure of a
change. The last line says `ok` or `failed`.
"""
from __future__ import annotations

import importlib.util
import re
import sys
from pathlib import Path

root = Path(__file__).resolve().parent.parent


def readme_map(shots_sh: str) -> list[tuple[str, str]]:
    """The (tour shot, docs/images name) pairs of shots.sh's MAP."""
    m = re.search(r"<<'MAP'\n(.*?)\nMAP\n", shots_sh, re.S)
    if not m:
        return []
    return [tuple(line.split()[:2]) for line in m.group(1).splitlines() if len(line.split()) >= 2]  # type: ignore[misc]


def stale_majors() -> list[str]:
    """Each `hxddh/sonde@vN` whose N is not Cargo.toml's major, where it is."""
    major = re.search(r'^version = "(\d+)\.', (root / "Cargo.toml").read_text(), re.M).group(1)  # type: ignore[union-attr]
    files = [root / "README.md", root / "action.yml", root / "install.sh"]
    files += [p for p in (root / "docs").rglob("*.md") if "history" not in p.parts]
    files += sorted((root / ".github" / "workflows").glob("*.yml"))
    return [
        f"{p.relative_to(root)}:{n}: hxddh/sonde@v{m.group(1)}, not v{major} (Cargo.toml's major)"
        for p in files
        for n, line in enumerate(p.read_text().splitlines(), 1)
        for m in re.finditer(r"hxddh/sonde@v(\d+)", line)
        if m.group(1) != major
    ]


def main(argv: list[str]) -> int:
    against = Path(argv[argv.index("--against") + 1]) if "--against" in argv else None
    stale = stale_majors()
    for line in stale:
        print(line)
    pairs = readme_map((root / "scripts" / "shots.sh").read_text())
    failed = not pairs or bool(stale)
    if not pairs:
        print("scripts/shots.sh: no README map (<<'MAP' … MAP)")
    missing = [name for _, name in pairs if not (root / "docs" / "images" / f"{name}.png").exists()]
    for name in missing:
        print(f"docs/images/{name}.png: missing (SONDE_README=1 sh scripts/shots.sh takes it)")
    failed = failed or bool(missing)
    if against is not None:
        spec = importlib.util.spec_from_file_location("shots_diff", root / "scripts" / "shots-diff.py")
        assert spec and spec.loader
        shots_diff = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(shots_diff)
        old = 0
        for shot, name in pairs:
            picture, taken = root / "docs" / "images" / f"{name}.png", against / f"{shot}.png"
            if not picture.exists():
                continue
            if not taken.exists():
                print(f"docs/images/{name}.png: the tour took no {shot} (advice)")
            elif not shots_diff.same_picture(shots_diff.fingerprint(picture), shots_diff.fingerprint(taken), shot):
                print(f"docs/images/{name}.png: not this tour's {shot}: retake it (advice)")
                old += 1
        print(f"readme images against {against}: {old} of {len(pairs)} differ from this tour's (advice, not a failure)")
    print(f"readme images: {len(pairs) - len(missing)} of {len(pairs)} there; {len(stale)} names of the action at another major: {'failed' if failed else 'ok'}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
