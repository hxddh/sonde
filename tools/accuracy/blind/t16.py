"""Geocoding: put a long customer list through the geocoder in batches, on a machine that may be taken away.

One such job runs at a time. When it is started again it goes on from its progress file.
"""
import json
import random
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"t16/{uuid.uuid4().hex[:8]}/"
SOURCE = BASE + "customers.csv"
PROGRESS = BASE + "progress.json"
BATCH = 150
s3 = boto3.client("s3")


class MachineTaken(Exception):
    pass


def make_customers(count):
    rng = random.Random(4)
    lines = [f"{n},{rng.randrange(1, 250)} {rng.choice(['High St', 'Quay', 'Park Rd'])}" for n in range(count)]
    s3.put_object(Bucket=BUCKET, Key=SOURCE, Body="\n".join(lines), ContentType="text/csv")


def geocode(address):
    """Stands in for the geocoder, which gives the same answer for the same address."""
    rng = random.Random(address)
    return round(rng.uniform(47, 55), 5), round(rng.uniform(6, 15), 5)


def load_progress():
    """The number of batches done; 0 when the job has never run."""
    try:
        body = s3.get_object(Bucket=BUCKET, Key=PROGRESS)["Body"].read()
    except s3.exceptions.NoSuchKey:
        return 0
    return json.loads(body)["batches"]


def save_progress(batches):
    s3.put_object(Bucket=BUCKET, Key=PROGRESS, Body=json.dumps({"batches": batches}))


def run(taken_after=None):
    done = load_progress()
    lines = s3.get_object(Bucket=BUCKET, Key=SOURCE)["Body"].read().decode().splitlines()
    total = -(-len(lines) // BATCH)
    for number in range(done, total):
        rows = []
        for line in lines[number * BATCH:(number + 1) * BATCH]:
            customer, address = line.split(",", 1)
            lat, lon = geocode(address)
            rows.append(json.dumps({"customer": int(customer), "lat": lat, "lon": lon}))
        s3.put_object(
            Bucket=BUCKET,
            Key=f"{BASE}located/batch-{number:05d}.jsonl",
            Body="\n".join(rows) + "\n",
            ContentType="application/x-ndjson",
        )
        if number == taken_after:
            raise MachineTaken(number)
        save_progress(number + 1)
    return total


def count_lines(key):
    return s3.get_object(Bucket=BUCKET, Key=key)["Body"].read().count(b"\n")


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    make_customers(4100)
    for taken_after in (7, 7, 19, None):
        try:
            print("all", run(taken_after), "batches done")
        except MachineTaken as err:
            print("machine taken during batch", err)
    keys = []
    for page in s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=BASE + "located/"):
        keys += [obj["Key"] for obj in page.get("Contents", [])]
    with ThreadPoolExecutor(8) as pool:
        located = sum(pool.map(count_lines, keys))
    print("located", located, "customers")


if __name__ == "__main__":
    main()
