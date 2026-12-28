"""Factory gate: the doors note who goes in and out; the porter prints who is inside if there is a fire.

A door controller has no disk, and the list must hold everyone who passed a second ago.
The gate is locked from ten at night, when everyone has left, until five.
Key: events/<day>/<time in ms>-<badge>-<in|out>
"""
import random
import threading
import time
import uuid
from collections import defaultdict
from datetime import datetime, timedelta

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"u09/{uuid.uuid4().hex[:8]}/"
DAY = datetime(2026, 9, 14)
s3 = boto3.client("s3")


def note(when, badge, direction):
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{BASE}events/{when:%Y-%m-%d}/{when:%H%M%S}{when.microsecond // 1000:03}-{badge}-{direction}",
        Body=b"",
    )


def door(number, staff):
    """One door over a morning: its people come, some go out for lunch, some come back."""
    rng = random.Random(number)
    passages = []
    for badge in staff:
        when = DAY + timedelta(hours=6, milliseconds=rng.randrange(7_200_000))
        passages.append((when, badge, "in"))
        if rng.random() < 0.6:
            when += timedelta(hours=5, milliseconds=rng.randrange(1_800_000))
            passages.append((when, badge, "out"))
            if rng.random() < 0.7:
                passages.append((when + timedelta(minutes=rng.randrange(15, 50)), badge, "in"))
    for when, badge, direction in sorted(passages):
        note(when, badge, direction)
        time.sleep(0.002)


def inside(day):
    """The badges inside the building, with the time each last came in."""
    prefix = f"{BASE}events/{day:%Y-%m-%d}/"
    last = {}
    for page in s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=prefix):
        for obj in page.get("Contents", []):
            when, badge, direction = obj["Key"].removeprefix(prefix).split("-")
            last[badge] = (direction, when)
    return {badge: when for badge, (direction, when) in last.items() if direction == "in"}


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    badges = [f"B{n:04}" for n in range(1, 181)]
    doors = [threading.Thread(target=door, args=(n, badges[n::3])) for n in range(3)]
    for thread in doors:
        thread.start()
    for thread in doors:
        thread.join()

    present = inside(DAY)
    by_hour = defaultdict(int)
    for when in present.values():
        by_hour[when[:2]] += 1
    print(f"{len(present)} of {len(badges)} people are inside")
    for hour, count in sorted(by_hour.items()):
        print(f"  came in after {hour}:00  {count}")


if __name__ == "__main__":
    main()
