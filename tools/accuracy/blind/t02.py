"""River gauges: follow the level files as they arrive and keep the day's highest level per gauge.

A gauge names its file by the minute of the reading. Without a signal it keeps the file and
sends it later, but never one older than ten minutes: those it throws away itself.
"""
import json
import threading
import time
import uuid
from datetime import datetime, timedelta, timezone

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"t02/{uuid.uuid4().hex[:8]}/levels/"
START = datetime(2024, 11, 5, 8, 0, tzinfo=timezone.utc)
STAMP = "%Y%m%dT%H%M"
OVERLAP = timedelta(minutes=15)
s3 = boto3.client("s3")


def send(gauge, minute):
    at = START + timedelta(minutes=minute)
    level = 210 + minute * 3 + (95 if (gauge, minute) == ("weir", 17) else 0)
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{BASE}{at.strftime(STAMP)}-{gauge}.json",
        Body=json.dumps({"gauge": gauge, "at": at.isoformat(), "cm": level}),
    )


def gauges(minutes, tick):
    """The gauges in the field; the weir loses its signal now and then."""
    held = []
    for minute in range(minutes):
        send("bridge", minute)
        send("mill", minute)
        held.append(minute)
        if minute % 9 == 8:
            for late in held:
                send("weir", late)
            held = []
        time.sleep(tick)
    for late in held:
        send("weir", late)


class Follower:
    """Starts from the day's first file each time it is started, so it needs no saved state."""

    def __init__(self):
        self.newest = START
        self.done = set()
        self.highest = {}

    def poll(self):
        after = BASE + max(START, self.newest - OVERLAP).strftime(STAMP)
        pages = s3.get_paginator("list_objects_v2").paginate(
            Bucket=BUCKET, Prefix=BASE, StartAfter=after
        )
        for page in pages:
            for obj in page.get("Contents", []):
                if obj["Key"] not in self.done:
                    self.take(obj["Key"])

    def take(self, key):
        row = json.loads(s3.get_object(Bucket=BUCKET, Key=key)["Body"].read())
        self.highest[row["gauge"]] = max(row["cm"], self.highest.get(row["gauge"], 0))
        self.newest = max(self.newest, datetime.fromisoformat(row["at"]))
        self.done.add(key)


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    field = threading.Thread(target=gauges, args=(40, 0.08))
    field.start()
    follower = Follower()
    while field.is_alive():
        follower.poll()
        time.sleep(0.5)
    follower.poll()
    print("read", len(follower.done), "files")
    for gauge, cm in sorted(follower.highest.items()):
        print(f"{gauge:8} {cm} cm")


if __name__ == "__main__":
    main()
