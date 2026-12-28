"""Operations: once a second, see whether the storage answers and how fast, as a program would use it."""
import json
import os
import statistics
import time
import uuid
from datetime import datetime, timedelta, timezone

import boto3
from botocore.config import Config
from botocore.exceptions import BotoCoreError, ClientError

BUCKET = "demo-bucket"
BASE = f"u13/{uuid.uuid4().hex[:8]}/"
PROBES = BASE + "probe/"
ROUNDS = 6
SIZE = 16 * 1024
s3 = boto3.client("s3", config=Config(retries={"total_max_attempts": 1}, connect_timeout=2, read_timeout=2))


def timed(times, step, call, **arguments):
    begin = time.perf_counter()
    answer = call(Bucket=BUCKET, **arguments)
    if step == "get":
        answer["Data"] = answer["Body"].read()
    times[step] = round((time.perf_counter() - begin) * 1000, 2)
    return answer


def probe():
    """One round: store an object, read it, find it in the listing, remove it."""
    key = f"{PROBES}{uuid.uuid4().hex}"
    content = os.urandom(SIZE)
    times = {}
    problem = None
    try:
        timed(times, "put", s3.put_object, Key=key, Body=content)
        if timed(times, "get", s3.get_object, Key=key)["Data"] != content:
            problem = "content differs"
        listed = timed(times, "list", s3.list_objects_v2, Prefix=key)
        if listed["KeyCount"] != 1:
            problem = "not listed"
    except (ClientError, BotoCoreError) as err:
        problem = str(err)
    try:
        timed(times, "delete", s3.delete_object, Key=key)
    except (ClientError, BotoCoreError) as err:
        problem = problem or str(err)
    return {"at": datetime.now(timezone.utc).isoformat(), "ms": times, "problem": problem}


def clear_leftovers():
    """Remove what probes that were cut off have left behind."""
    limit = datetime.now(timezone.utc) - timedelta(hours=1)
    for page in s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=PROBES):
        old = [{"Key": obj["Key"]} for obj in page.get("Contents", []) if obj["LastModified"] < limit]
        if old:
            answer = s3.delete_objects(Bucket=BUCKET, Delete={"Objects": old, "Quiet": True})
            for error in answer.get("Errors", []):
                print("left behind:", error["Key"], error["Code"])


def ensure_bucket():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass


def main():
    try:
        ensure_bucket()
        clear_leftovers()
    except (ClientError, BotoCoreError) as err:
        print("before the first round:", err)
    results = []
    for n in range(ROUNDS):
        begin = time.monotonic()
        results.append(probe())
        if n < ROUNDS - 1:
            time.sleep(max(0, 1 - (time.monotonic() - begin)))

    for step in ("put", "get", "list", "delete"):
        times = [result["ms"][step] for result in results if step in result["ms"]]
        if times:
            print(f"{step:7} median {statistics.median(times):8.2f} ms   worst {max(times):8.2f} ms")
    failed = [result for result in results if result["problem"]]
    print(f"{len(results)} rounds, {len(failed)} with a problem")
    try:
        s3.put_object(
            Bucket=BUCKET,
            Key=f"{BASE}reports/{results[0]['at']}.json",
            Body=json.dumps(results),
            ContentType="application/json",
        )
    except (ClientError, BotoCoreError) as err:
        print("report not stored:", err)


if __name__ == "__main__":
    main()
