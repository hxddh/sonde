"""Community centre: the front desk, the phone line and the website book rooms by the quarter of an hour.

A booking is one object, rooms/<room>/<day>/<from>-<to>.json, with times in minutes since midnight.
"""
import json
import random
import threading
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"u03/{uuid.uuid4().hex[:8]}/"
ROOMS = ["hall", "studio", "kitchen"]
DAY = "2026-05-16"
s3 = boto3.client("s3")


def clock(minutes):
    return f"{minutes // 60:02}:{minutes % 60:02}"


def bookings(room, day):
    """The (start, end) pairs already booked in this room on this day."""
    prefix = f"{BASE}rooms/{room}/{day}/"
    taken = []
    for page in s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=prefix):
        for obj in page.get("Contents", []):
            start, end = obj["Key"].removeprefix(prefix).removesuffix(".json").split("-")
            taken.append((int(start), int(end)))
    return sorted(taken)


def book(room, day, start, end, name):
    """Book the room; False if it is taken for any part of that time."""
    for other_start, other_end in bookings(room, day):
        if start < other_end and other_start < end:
            return False
    key = f"{BASE}rooms/{room}/{day}/{start:04}-{end:04}.json"
    ticket = uuid.uuid4().hex
    try:
        s3.put_object(
            Bucket=BUCKET,
            Key=key,
            Body=json.dumps({"ticket": ticket, "name": name, "from": clock(start), "to": clock(end)}),
            ContentType="application/json",
            IfNoneMatch="*",
        )
    except ClientError as err:
        if err.response["Error"]["Code"] == "ConditionalRequestConflict":
            return False
        if err.response["Error"]["Code"] != "PreconditionFailed":
            raise
        # Ours after all if the answer to a first attempt was lost on the way.
        return json.loads(s3.get_object(Bucket=BUCKET, Key=key)["Body"].read())["ticket"] == ticket
    return True


def channel(label, seed, together):
    """One way in for customers; all three open at nine."""
    rng = random.Random(seed)
    confirmed = refused = 0
    together.wait()
    for n in range(14):
        start = rng.randrange(8 * 4, 20 * 4) * 15
        end = start + rng.choice([45, 60, 90, 120])
        if book(rng.choice(ROOMS), DAY, start, end, f"{label}-{n}"):
            confirmed += 1
        else:
            refused += 1
    return label, confirmed, refused


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    together = threading.Barrier(3)
    with ThreadPoolExecutor(3) as pool:
        jobs = [
            pool.submit(channel, label, seed, together)
            for label, seed in (("desk", 5), ("phone", 6), ("web", 7))
        ]
        for job in jobs:
            print("{:6} {} confirmed, {} refused".format(*job.result()))
    for room in ROOMS:
        plan = ", ".join(f"{clock(start)}-{clock(end)}" for start, end in bookings(room, DAY))
        print(f"{room}: {plan}")


if __name__ == "__main__":
    main()
