"""Meter readings: every few minutes, fold the files that arrived into a batch."""
import hashlib
import json
import random
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
LANDING = "q15/landing/"
CURSOR = "q15/state/cursor.json"
s3 = boto3.client("s3")


def arrive(slot):
    meter, minute = slot
    body = json.dumps({"meter": meter, "minute": minute, "kwh": random.Random(minute).randint(1, 9)})
    s3.put_object(Bucket=BUCKET, Key=f"{LANDING}meter-{meter:02d}/{minute:05d}.json", Body=body)


def read(key):
    return s3.get_object(Bucket=BUCKET, Key=key)["Body"].read().decode()


def cursor():
    try:
        return json.loads(read(CURSOR))["after"]
    except s3.exceptions.NoSuchKey:
        return LANDING


def ingest(pool):
    after = cursor()
    pages = s3.get_paginator("list_objects_v2").paginate(
        Bucket=BUCKET, Prefix=LANDING, StartAfter=after
    )
    keys = [o["Key"] for page in pages for o in page.get("Contents", [])]
    if not keys:
        return 0
    lines = list(pool.map(read, keys))
    batch = hashlib.sha1(after.encode()).hexdigest()[:16]
    s3.put_object(Bucket=BUCKET, Key=f"q15/batches/{batch}.jsonl", Body="\n".join(lines))
    s3.put_object(Bucket=BUCKET, Key=CURSOR, Body=json.dumps({"after": keys[-1]}))
    return len(keys)


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    s3.delete_object(Bucket=BUCKET, Key=CURSOR)
    with ThreadPoolExecutor(8) as pool:
        for tick in range(4):
            minutes = range(tick * 5, tick * 5 + 5)
            list(pool.map(arrive, [(m, t) for m in range(8) for t in minutes]))
            print("tick", tick, "ingested", ingest(pool), "files")


if __name__ == "__main__":
    main()
