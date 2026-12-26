"""Error report: fetch a big application log in parallel pieces and count failures per service."""
import json
import random
from collections import Counter
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
LOG = "s11/logs/app-2024-05-14.jsonl"
REPORT = "s11/reports/app-2024-05-14.json"
PIECE = 1024 * 1024
s3 = boto3.client("s3")


def seed():
    rng = random.Random(11)
    services = ["auth", "cart", "mail", "search"]
    lines = []
    for n in range(75_000):
        lines.append(json.dumps({
            "n": n,
            "service": rng.choice(services),
            "status": rng.choice([200, 200, 200, 204, 404, 500, 503]),
            "ms": rng.randint(1, 4000),
            "trace": f"{rng.getrandbits(64):016x}",
        }))
    s3.put_object(Bucket=BUCKET, Key=LOG, Body="\n".join(lines) + "\n")


def fetch(key, workers=6):
    head = s3.head_object(Bucket=BUCKET, Key=key)
    size, etag = head["ContentLength"], head["ETag"]

    def piece(start):
        end = min(start + PIECE, size)
        answer = s3.get_object(
            Bucket=BUCKET,
            Key=key,
            Range=f"bytes={start}-{end}",
            IfMatch=etag,
        )
        return answer["Body"].read()

    with ThreadPoolExecutor(workers) as pool:
        return b"".join(pool.map(piece, range(0, size, PIECE)))


def report(data):
    failures, slowest, unreadable = Counter(), {}, 0
    for line in data.splitlines():
        try:
            event = json.loads(line)
            service, status, ms = event["service"], event["status"], event["ms"]
        except (ValueError, KeyError):
            unreadable += 1
            continue
        if status >= 500:
            failures[service] += 1
        slowest[service] = max(slowest.get(service, 0), ms)
    return {"failures": failures, "slowest_ms": slowest, "unreadable_lines": unreadable}


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    seed()
    result = report(fetch(LOG))
    s3.put_object(
        Bucket=BUCKET, Key=REPORT, Body=json.dumps(result, indent=1), ContentType="application/json"
    )
    print("failures:", dict(result["failures"]), "unreadable:", result["unreadable_lines"])


if __name__ == "__main__":
    main()
