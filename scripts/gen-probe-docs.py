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
        "the probes it knows one key (`AKIADEMODEMODEMO0000`, secret `demo`), takes a request with no signature (its buckets",
        "are public), and stores no checksum for an upload sent without one (S3 adds a CRC64NVME).",
        "",
        "## What a verdict covers", "",
        "- The reference is AWS's documentation, not an AWS account. A refusal is compared by whether it was one, its status",
        "  and its error code; the message, which every store words its own way, never is.",
        "- `framing.chunk-size` says the smallest chunk a store took before the last; it judges 64 KiB alone, what SDKs send.",
        "- Not tried: a request that says its length twice or in two ways (a gateway others share may take it apart wrongly),",
        "  and anything of a region, an account or a policy. A probe that needs a bucket of its own, HTTPS, or real time to",
        "  pass is skipped where the run may not, and the report lists it with why.",
        "- `crates/probes/tests/live-verdicts.json` holds what Ceph 20.2, Ceph 21.2 and RustFS answered; CI asks them again",
        "  on every change."]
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
