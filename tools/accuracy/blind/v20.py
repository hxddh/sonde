"""Parcel depot: where is each parcel now? For the customers' tracking page.

Scanners at the belts store an event each time a parcel passes: events/<parcel>/<random id>.json with what was
done. They have no clock of their own; S3 notes when an event was stored.
"""
import json
import random
import uuid
from collections import Counter
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"v20/{uuid.uuid4().hex[:8]}/"
EVENTS = BASE + "events/"
STAGES = ["arrived", "weighed", "sorted", "loaded"]
s3 = boto3.client("s3")


def belt(parcel):
    """One parcel's way along the belt; some are still on it."""
    rng = random.Random(parcel)
    for stage in STAGES[:rng.choice([2, 3, 4, 4, 4])]:
        s3.put_object(
            Bucket=BUCKET,
            Key=f"{EVENTS}{parcel}/{uuid.uuid4().hex}.json",
            Body=json.dumps({"parcel": parcel, "did": stage, "scanner": f"belt-{rng.randrange(1, 5)}"}),
            ContentType="application/json",
        )


def newest_events():
    """The key of each parcel's last event."""
    newest = {}
    for page in s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=EVENTS):
        for obj in page.get("Contents", []):
            parcel = obj["Key"].removeprefix(EVENTS).split("/")[0]
            if parcel not in newest or obj["LastModified"] > newest[parcel]["LastModified"]:
                newest[parcel] = obj
    return {parcel: obj["Key"] for parcel, obj in newest.items()}


def event(key):
    return json.loads(s3.get_object(Bucket=BUCKET, Key=key)["Body"].read())


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    parcels = [f"P{n}" for n in range(70100, 70160)]
    with ThreadPoolExecutor(6) as pool:
        list(pool.map(belt, parcels))

    newest = newest_events()
    with ThreadPoolExecutor(8) as pool:
        last = dict(zip(newest, pool.map(event, newest.values())))

    page = {parcel: {"status": seen["did"], "scanner": seen["scanner"]} for parcel, seen in last.items()}
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{BASE}tracking/current.json",
        Body=json.dumps(page, indent=1),
        ContentType="application/json",
        CacheControl="no-cache",
    )
    counts = Counter(entry["status"] for entry in page.values())
    print(f"{len(page)} parcels: " + ", ".join(f"{counts[stage]} {stage}" for stage in STAGES))


if __name__ == "__main__":
    main()
