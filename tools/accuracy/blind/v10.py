"""City traffic department: passages per day at the bicycle counters.

Counters send a file an hour to raw/<day>/<hour>-<counter>.json. The job runs every six hours and writes
daily/<day>.json for the city's open data page.
"""
import json
import random
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"v10/{uuid.uuid4().hex[:8]}/"
RAW = BASE + "raw/"
DAILY = BASE + "daily/"
COUNTERS = ["bridge", "ringroad", "park", "station"]
s3 = boto3.client("s3")


def counters_send(day, hours):
    """The counters' files of these hours."""

    def send(job):
        hour, counter = job
        rng = random.Random(f"{day}{hour}{counter}")
        passages = rng.randrange(5, 60) * (6 if hour in (7, 8, 16, 17, 18) else 1)
        s3.put_object(
            Bucket=BUCKET,
            Key=f"{RAW}{day}/{hour:02}-{counter}.json",
            Body=json.dumps({"counter": counter, "hour": hour, "passages": passages}),
            ContentType="application/json",
        )

    with ThreadPoolExecutor(8) as pool:
        list(pool.map(send, [(hour, counter) for hour in hours for counter in COUNTERS]))


def keys_under(prefix):
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=prefix)
    return [obj["Key"] for page in pages for obj in page.get("Contents", [])]


def days_received():
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=RAW, Delimiter="/")
    return [
        entry["Prefix"].removeprefix(RAW).rstrip("/")
        for page in pages
        for entry in page.get("CommonPrefixes", [])
    ]


def passages_in(key):
    record = json.loads(s3.get_object(Bucket=BUCKET, Key=key)["Body"].read())
    return record["counter"], record["passages"]


def run(now):
    """Bring daily/ up to date."""
    done = {key.removeprefix(DAILY).removesuffix(".json") for key in keys_under(DAILY)}
    for day in days_received():
        if day in done:
            continue
        totals = dict.fromkeys(COUNTERS, 0)
        with ThreadPoolExecutor(8) as pool:
            for counter, passages in pool.map(passages_in, keys_under(f"{RAW}{day}/")):
                totals[counter] += passages
        s3.put_object(
            Bucket=BUCKET,
            Key=f"{DAILY}{day}.json",
            Body=json.dumps({"day": day, "total": sum(totals.values()), "counters": totals}),
            ContentType="application/json",
        )
        print(f"{now}: {day} written")


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    counters_send("2026-05-18", range(24))
    run("2026-05-19 00:20")
    counters_send("2026-05-19", range(0, 6))
    run("2026-05-19 06:20")
    counters_send("2026-05-19", range(6, 12))
    run("2026-05-19 12:20")
    counters_send("2026-05-19", range(12, 24))
    run("2026-05-20 00:20")
    print(f"{len(keys_under(DAILY))} days on the open data page")


if __name__ == "__main__":
    main()
