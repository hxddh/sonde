#!/usr/bin/env python3
"""Runs the jobs of jobs.py under sonde, each recorded into a folder.

    python tools/engines/run.py --sonde target/debug/sonde --pythons DIR --out DIR [NAME…]

`--pythons` holds a virtualenv for each `env` of jobs.toml (requirements/ENV.txt), with the programs of
requirements/ENV.go beside its Python (`GOBIN=DIR/ENV/bin go install …`). Spark's
jars are fetched from Maven Central into `--jars` when they are not there, each held to the hash below. What the
recordings should say: `SONDE_ENGINES=DIR cargo test -p sonde-analysis --test real_engines`.
"""

import argparse
import hashlib
import os
import pathlib
import subprocess
import sys
import tempfile
import time
import tomllib
import urllib.request

HERE = pathlib.Path(__file__).resolve().parent
CENTRAL = "https://repo1.maven.org/maven2/"
JARS = {
    "software/amazon/awssdk/bundle/2.29.52/bundle-2.29.52.jar": "62638f33045690c6bc5e496b54b0b2e89a9ad38cbedacdf6e017fea6bc85f55c",
    "org/apache/hadoop/hadoop-aws/3.4.2/hadoop-aws-3.4.2.jar": "d2d24e6b715b5656b9d238bf13b6682a07e2004dd36aad74a73aeb854319f4d9",
    "org/apache/hudi/hudi-aws-bundle/1.2.1/hudi-aws-bundle-1.2.1.jar": "9284fba76d1e465fa669da0593bfe9bfb992b9bc567881f69b1f61eefb0a01ae",
    "org/apache/hudi/hudi-spark4.1-bundle_2.13/1.2.1/hudi-spark4.1-bundle_2.13-1.2.1.jar": "dd4cfcc5994fa4889b98b4c07716db0a46a894d31b714e7a6e6579b89e683bb5",
    "org/apache/iceberg/iceberg-aws-bundle/1.12.0/iceberg-aws-bundle-1.12.0.jar": "dd7e49ffa4ac9b215bed846581991259e3aec9bb2fa08d6cec029c46cd66d957",
    "org/apache/iceberg/iceberg-spark-runtime-4.1_2.13/1.12.0/iceberg-spark-runtime-4.1_2.13-1.12.0.jar": "3123c3798af642dd537230923548e013ef41cc28b6626e5225808cf5670a0f82",
}


def jars(folder):
    folder.mkdir(parents=True, exist_ok=True)
    for path, want in JARS.items():
        file = folder / path.rsplit("/", 1)[1]
        for n in range(5):
            if not file.exists():
                part = file.with_suffix(".part")
                try:
                    urllib.request.urlretrieve(CENTRAL + path, part)
                    part.rename(file)
                except OSError as e:
                    print(f"{file.name}: {e} (try {n + 1} of 5)")
                    time.sleep(20 * (n + 1))
                    continue
            with file.open("rb") as f:
                got = hashlib.file_digest(f, "sha256").hexdigest()
            if got != want:
                file.unlink()
                sys.exit(f"{file.name}: its SHA-256 is {got}, not {want}")
            break
        else:
            sys.exit(f"{file.name}: not fetched")
    return ",".join(str(folder / p.rsplit("/", 1)[1]) for p in JARS)


def main():
    a = argparse.ArgumentParser()
    a.add_argument("--sonde", required=True)
    a.add_argument("--pythons", required=True, type=pathlib.Path)
    a.add_argument("--out", required=True, type=pathlib.Path)
    a.add_argument("--jars", type=pathlib.Path, default=pathlib.Path.home() / ".cache/sonde-engines")
    a.add_argument("names", nargs="*")
    a = a.parse_args()
    jobs = tomllib.loads((HERE / "jobs.toml").read_text())
    names = a.names or list(jobs)
    a.out.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ)
    if any(jobs[n]["env"] == "spark" for n in names):
        env["JARS"] = jars(a.jars.resolve())
    failed = []
    for n in names:
        python = a.pythons.resolve() / jobs[n]["env"] / "bin" / "python"
        # a data folder of its own: the demo store starts empty
        with tempfile.TemporaryDirectory() as data:
            env["SONDE_DATA_DIR"] = data
            file = a.out.resolve() / f"{n}.sonde"
            cmd = [os.path.abspath(a.sonde), "run", "-e", "demo", "--force", "--no-output", "-o", str(file), *jobs[n].get("args", []), "--", str(python), "jobs.py", n]
            began = time.time()
            try:
                p = subprocess.run(cmd, cwd=HERE, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=300)
                code, said = p.returncode, p.stdout
            except subprocess.TimeoutExpired as e:
                code, said = "none in 300 s", (e.stdout or b"").decode(errors="replace")
        print(f"{n}: exit {code}, {time.time() - began:.0f} s", flush=True)
        if code != 0:
            failed.append(n)
            print("\n".join(said.splitlines()[-40:]))
    if failed:
        sys.exit(f"{len(failed)} of {len(names)} failed: {', '.join(failed)}")


if __name__ == "__main__":
    main()
