#!/usr/bin/env python3
"""Writes docs/probes.md from the probe catalog (`cargo run -q -p probes --example catalog`,
each probe's title and AWS reference: the source of truth).
`--check` writes nothing and fails when docs/probes.md is not what it would write.

    python3 scripts/gen-probe-docs.py [--check]"""
import difflib, json, subprocess, sys
check = "--check" in sys.argv[1:]
catalog = json.loads(subprocess.check_output(["cargo", "run", "-q", "-p", "probes", "--example", "catalog"]))
needs = {"tempBucket": "a bucket of its own (skipped)", "https": "HTTPS", "slow": "waits in real time"}
cell = lambda s: s.replace("|", "\\|").replace("\n", " ")
out = ["# Compatibility probes", "",
       "What `sonde endpoints test ENDPOINT --probes BUCKET` runs ([cli.md](cli.md#buckets)). Generated from the probe",
       "catalog by `scripts/gen-probe-docs.py`.", "",
       "| Probe | Category | Checks | AWS behavior | Needs |", "|---|---|---|---|---|"]
out += [f"| `{m['id']}` | {m['category']} | {cell(m['title'])} | {cell(m['awsBehavior'])} | {', '.join(needs.get(n, n) for n in m['needs'])} |"
        for m in catalog]
out += ["", "## The demo store", "",
        "The built-in store (`-e demo`, [cli.md](cli.md#common)) answers every probe as S3 does, so a fix or a trial",
        "checked on it holds on S3; `crates/probes/tests/demo-verdicts.txt` keeps it so. Its one difference: `sse-c` differs,",
        "as it is plain HTTP and takes SSE-C there (S3 refuses SSE-C over HTTP), so that a program using it can run on it; the",
        "key is required and checked as on S3. `checksum.crc64nvme.mpu-composite`, `express.append` and `express.rename` are",
        "unsupported, as on an S3 general purpose bucket; `mpu.get-part` reads parts of uploads in progress only. Beyond",
        "the probes it checks no signature (only its time), and stores no checksum for an upload sent without one (S3 adds",
        "a CRC64NVME)."]
text = "\n".join(out) + "\n"
if check:
    with open("docs/probes.md") as f:
        now = f.read()
    if now != text:
        sys.stdout.writelines(difflib.unified_diff(now.splitlines(True), text.splitlines(True), "docs/probes.md", "generated", n=1))
        print(f"probes: docs/probes.md is not what the catalog of {len(catalog)} makes (run scripts/gen-probe-docs.py, commit it): failed")
        sys.exit(1)
    print(f"probes: docs/probes.md is what the catalog of {len(catalog)} makes: ok")
else:
    with open("docs/probes.md", "w") as f:
        f.write(text)
    print(f"{len(catalog)} probes")
