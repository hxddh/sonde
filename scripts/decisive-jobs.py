#!/usr/bin/env python3
"""The jobs that hold a release, as a run of ci.yml names them.

    scripts/decisive-jobs.py [.github/workflows/ci.yml]

The decisive set is said once, in ci.yml: the `needs` of its `decisive` job
(and that job itself). This prints one line per job key, a tab, then an
extended regex (bash's `=~`) that the names GitHub gives that job's runs
match: `unit (windows-2025)` for a matrix's, `build / linux-x86_64` for a
reusable workflow's. scripts/release-wait.sh reads it; nothing else lists
decisive jobs.
"""
from __future__ import annotations

import re
import sys
from pathlib import Path

try:
    import yaml
except ImportError:  # pragma: no cover - said, not hidden
    sys.exit("scripts/decisive-jobs.py needs PyYAML (pip install pyyaml)")

GATE = "decisive"
SPECIAL = set(".[]()*+?{}|^$\\")


def escape(text: str) -> str:
    """Text as an extended regex matches it literally (bash's `=~`, POSIX ERE)."""
    return "".join(f"\\{c}" if c in SPECIAL else c for c in text)


def pattern(key: str, job: dict) -> str:
    """The regex of the names a run gives the job `key`."""
    name = str(job.get("name", key))
    if "${{" in name:
        body = ".+".join(escape(part) for part in re.split(r"\$\{\{.*?\}\}", name))
    elif (job.get("strategy") or {}).get("matrix") and "name" not in job:
        # a matrix job with no name of its own: `key (value, value)`
        body = escape(name) + r" \(.+\)"
    else:
        body = escape(name)
    if "uses" in job:
        # a reusable workflow's jobs: `caller / callee`
        body += " / .+"
    return f"^{body}$"


def decisive(path: Path) -> list[tuple[str, str]]:
    jobs = yaml.safe_load(path.read_text())["jobs"]
    gate = jobs.get(GATE)
    if not gate:
        sys.exit(f"{path}: no `{GATE}` job")
    needs = gate.get("needs", [])
    needs = [needs] if isinstance(needs, str) else list(needs)
    missing = [k for k in needs if k not in jobs]
    if missing:
        sys.exit(f"{path}: `{GATE}` needs jobs that are not there: {', '.join(missing)}")
    return [(k, pattern(k, jobs[k])) for k in [*needs, GATE]]


def main(argv: list[str]) -> int:
    path = Path(argv[0]) if argv else Path(__file__).resolve().parent.parent / ".github" / "workflows" / "ci.yml"
    for key, regex in decisive(path):
        print(f"{key}\t{regex}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
