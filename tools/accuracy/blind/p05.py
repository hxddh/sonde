"""Compact each day of the clicks table: many small parts in, a few larger ones out."""
import json
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
TABLE = "p05/clicks"
DAYS = [f"2024-03-{d:02d}" for d in range(1, 9)]
s3 = boto3.client("s3")
pool = ThreadPoolExecutor(10)


def seed():
    def put(job):
        day, n = job
        lines = "".join(json.dumps({"day": day, "user": u * n, "n": u % 3}) + "\n" for u in range(200))
        s3.put_object(Bucket=BUCKET, Key=f"{TABLE}/day={day}/{uuid.uuid4()}.jsonl", Body=lines)
    list(pool.map(put, [(d, n) for d in DAYS for n in range(16)]))


def fetch(key):
    return s3.get_object(Bucket=BUCKET, Key=key)["Body"].read()


def compact(day):
    prefix = f"{TABLE}/day={day}/"
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=prefix)
    parts = [o["Key"] for page in pages for o in page.get("Contents", [])]
    lines = sorted(b"".join(pool.map(fetch, parts)).splitlines(keepends=True))

    s3.delete_objects(Bucket=BUCKET, Delete={"Objects": [{"Key": k} for k in parts], "Quiet": True})

    half = len(lines) // 2
    chunks = [b"".join(lines[:half]), b"".join(lines[half:])]
    list(pool.map(
        lambda body: s3.put_object(Bucket=BUCKET, Key=f"{prefix}{uuid.uuid4()}.jsonl", Body=body), chunks))
    return len(parts), len(lines)


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    seed()
    for day in DAYS:
        parts, rows = compact(day)
        print(day, parts, "parts", rows, "rows")


main()
