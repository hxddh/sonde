"""Engineering office: gather the results of last night's wind load runs.

Each run leaves a log. When the solver has converged it writes a RESULT line, then the list of cells it had
warnings for, and stops. Runs without a result go on the list for a finer mesh tonight.
"""
import json
import random
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"v09/{uuid.uuid4().hex[:8]}/"
RUNS = BASE + "runs/2026-01-28/"
TAIL = 2048
s3 = boto3.client("s3")


def solver_log(rng, run):
    """What one run of the solver prints."""
    lines = [f"wind load, facade {run:02}, 1.2M cells"]
    residual = 1.0
    for step in range(rng.randrange(4000, 7000)):
        residual *= rng.uniform(0.985, 1.01)
        lines.append(f"step {step:5} residual {residual:.4e} dt {rng.uniform(1e-4, 9e-4):.3e}")
    if run % 11 == 5:
        lines.append("step limit reached")
        return "\n".join(lines) + "\n"
    result = {"facade": run, "peak_pa": round(rng.uniform(700, 2100), 1), "steps": step}
    lines.append("RESULT " + json.dumps(result))
    for _ in range(rng.choice([0, 0, 3, 8, 12, 90, 160])):
        lines.append(f"warning: skewed cell {rng.randrange(1_200_000)}, {rng.uniform(0.9, 1):.3f}")
    lines.append("done")
    return "\n".join(lines) + "\n"


def last_night():
    rng = random.Random(1200)
    logs = {f"{RUNS}facade-{run:02}.log": solver_log(rng, run) for run in range(28)}

    def store(item):
        key, text = item
        s3.put_object(Bucket=BUCKET, Key=key, Body=text.encode(), ContentType="text/plain")

    with ThreadPoolExecutor(6) as pool:
        list(pool.map(store, logs.items()))


def result_of(key):
    """The run's result from the end of its log, or None if it has not converged."""
    answer = s3.get_object(Bucket=BUCKET, Key=key, Range=f"bytes=-{TAIL}")
    for line in answer["Body"].read().decode().splitlines():
        if line.startswith("RESULT "):
            return json.loads(line.removeprefix("RESULT "))
    return None


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    last_night()

    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=RUNS)
    logs = [obj["Key"] for page in pages for obj in page.get("Contents", [])]
    with ThreadPoolExecutor(8) as pool:
        results = dict(zip(logs, pool.map(result_of, logs)))

    converged = [result for result in results.values() if result]
    again = [key.removeprefix(RUNS).removesuffix(".log") for key, result in results.items() if not result]
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{BASE}reports/2026-01-28.json",
        Body=json.dumps({"results": converged, "finer_mesh": again}, indent=1),
        ContentType="application/json",
    )
    peak = max(converged, key=lambda result: result["peak_pa"])
    print(f"{len(converged)} runs converged, highest load {peak['peak_pa']} Pa at facade {peak['facade']}")
    print(f"{len(again)} to run again with a finer mesh: {', '.join(again)}")


if __name__ == "__main__":
    main()
