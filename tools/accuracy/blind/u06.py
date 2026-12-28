"""Courier: every depot makes the day's parcel labels, with numbers that must never be used twice in the company.

The depots take numbers from one shared counter. Numbers may be left out; the customs office only
asks that none comes up twice.
"""
import json
import random
import time
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"u06/{uuid.uuid4().hex[:8]}/"
COUNTER = BASE + "counter.json"
FIRST_NUMBER = 5_000_000
BLOCK = 100
s3 = boto3.client("s3")


def read_counter():
    """The next free number and the condition under which it may be moved on."""
    try:
        answer = s3.get_object(Bucket=BUCKET, Key=COUNTER)
    except s3.exceptions.NoSuchKey:
        return FIRST_NUMBER, {"IfNoneMatch": "*"}
    return json.loads(answer["Body"].read())["next"], {"IfMatch": answer["ETag"]}


def take_block():
    """Reserve BLOCK numbers and return the first of them."""
    for attempt in range(40):
        first, condition = read_counter()
        try:
            s3.put_object(
                Bucket=BUCKET,
                Key=COUNTER,
                Body=json.dumps({"next": first + BLOCK, "by": uuid.uuid4().hex}),
                ContentType="application/json",
                **condition,
            )
            return first
        except ClientError as err:
            if err.response["Error"]["Code"] not in ("PreconditionFailed", "ConditionalRequestConflict"):
                raise
            time.sleep(random.uniform(0, min(1.0, 0.02 * 2 ** attempt)))
    raise RuntimeError("the counter could not be moved on")


class Depot:
    def __init__(self, name, parcels):
        self.name = name
        self.parcels = parcels
        self.free = iter(())
        self.labels = []

    def next_number(self):
        number = next(self.free, None)
        if number is None:
            first = take_block()
            self.free = iter(range(first, first + BLOCK))
            number = next(self.free)
        return number

    def day(self):
        rng = random.Random(self.name)
        for _ in range(self.parcels):
            self.labels.append(f"{self.next_number()},{self.name},{rng.randrange(1, 30)}")
            if rng.random() < 0.05:
                time.sleep(0.01)
        first = self.labels[0].split(",")[0]
        s3.put_object(
            Bucket=BUCKET,
            Key=f"{BASE}labels/2026-06-02/{self.name}-{first}.csv",
            Body="number,depot,kg\n" + "\n".join(self.labels),
            ContentType="text/csv",
        )
        return self.labels


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    depots = [Depot("north", 420), Depot("south", 310), Depot("airport", 760), Depot("river", 95)]
    with ThreadPoolExecutor(len(depots)) as pool:
        days = list(pool.map(Depot.day, depots))
    for depot, labels in zip(depots, days):
        print(f"{depot.name:8} {len(labels)} labels, first {labels[0].split(',')[0]}")
    print("counter now at", read_counter()[0])


if __name__ == "__main__":
    main()
