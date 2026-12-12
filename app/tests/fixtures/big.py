#!/usr/bin/env python3
"""A large run for the performance test: a program's 100 000 reads, one
operation each (`scripts/ui-tests.sh perf` writes it into the test's runs folder).

    python3 app/tests/fixtures/big.py RUNS_DIR [N]

Its records are the committed tour run's first, each read of another key a
few milliseconds after the last; a key not found every 500th. Written
compressed with mtime 0: the same bytes each time.
"""
from __future__ import annotations

import gzip
import json
import sys
from datetime import datetime, timedelta, timezone
from pathlib import Path

HERE = Path(__file__).resolve().parent / "runs"
START = datetime(2026, 11, 30, 9, 0, 0, tzinfo=timezone.utc)


def main(out: Path, n: int) -> None:
    lines = gzip.decompress((HERE / "20261102-071405-nightly-report.sonde").read_bytes()).decode().splitlines()
    header = json.loads(lines[0])
    record = json.loads(lines[1])
    header.update(created=START.strftime("%Y-%m-%dT%H:%M:%S.%fZ"), command="./big-scan.sh", cwd="/home/me/scan")
    rows = [json.dumps(header, separators=(",", ":"))]
    base = record["url"].rsplit("/demo/", 1)[0]
    for i in range(n):
        key = f"lake/part={i % 97:02d}/f-{i:06d}.parquet"
        r = dict(record)
        r.update(
            id=i + 1,
            time=(START + timedelta(milliseconds=1 + i * 4)).strftime("%Y-%m-%dT%H:%M:%S.%fZ"),
            key=key,
            url=f"{base}/demo/{key}",
            status=404 if i % 500 == 499 else 200,
            latencyMs=1.5 + (i % 13) * 0.25,
            requestHeaders=[],
            responseHeaders=[],
        )
        rows.append(json.dumps(r, separators=(",", ":")))
    out.mkdir(parents=True, exist_ok=True)
    (out / "20261130-090000-big-scan.sonde").write_bytes(gzip.compress(("\n".join(rows) + "\n").encode(), mtime=0))


if __name__ == "__main__":
    main(Path(sys.argv[1]), int(sys.argv[2]) if len(sys.argv) > 2 else 100_000)
