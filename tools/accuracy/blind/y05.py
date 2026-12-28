"""Takings of the parking machines, by day.

A machine stores each payment under the day it was made. Some stand in cellars and send late: the
payment company takes a payment up to three days after its day has ended and refuses it from then
on. Every night at half past midnight this job, of which the scheduler runs one at a time, writes
the takings of the days that can still have changed. A day's figure is final after the fourth night.
"""
import json
import os
import random
import uuid
from concurrent.futures import ThreadPoolExecutor
from datetime import date, timedelta

import boto3
import polars as pl
from botocore.exceptions import ClientError

ENDPOINT = os.environ["AWS_ENDPOINT_URL"]
BUCKET = "demo-bucket"
ROOT = f"y05/{uuid.uuid4().hex[:8]}"
OPEN_DAYS = 4  # yesterday and the three days before it, see above
MACHINES = [f"PM{n:02d}" for n in range(1, 9)]

s3 = boto3.client("s3", endpoint_url=ENDPOINT)


def send_payments(sent_on, rng):
    """The machines at work on one day: most payments are of today, the cellar's are older."""
    for machine in MACHINES:
        late = rng.randrange(1, 4) if machine in ("PM03", "PM07") else 0
        paid_on = sent_on - timedelta(days=late)
        for _ in range(2):
            payment = {"id": uuid.uuid4().hex, "machine": machine, "cents": rng.randrange(100, 2400, 10)}
            key = f"{ROOT}/payments/{paid_on}/{payment['id']}.json"
            s3.put_object(Bucket=BUCKET, Key=key, Body=json.dumps(payment).encode())


def payments_of(day):
    keys = [
        item["Key"]
        for page in s3.get_paginator("list_objects_v2").paginate(
            Bucket=BUCKET, Prefix=f"{ROOT}/payments/{day}/"
        )
        for item in page.get("Contents", [])
    ]
    with ThreadPoolExecutor(8) as pool:
        bodies = pool.map(lambda key: s3.get_object(Bucket=BUCKET, Key=key)["Body"].read(), keys)
        return [json.loads(body) for body in bodies]


def settle(day):
    """Always from all payments of the day, so a second time gives the same or a fuller figure."""
    payments = payments_of(day)
    if not payments:
        return 0
    takings = (
        pl.DataFrame(payments)
        .group_by("machine")
        .agg(pl.col("cents").sum(), pl.len().alias("payments"))
        .sort("machine")
    )
    s3.put_object(Bucket=BUCKET, Key=f"{ROOT}/takings/{day}.csv", Body=takings.write_csv().encode())
    return takings["cents"].sum()


def nightly(tonight):
    for back in range(OPEN_DAYS, 0, -1):
        day = tonight - timedelta(days=back)
        print(f"  {day}: {settle(day) / 100:.2f}")


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError as err:
        if err.response["Error"]["Code"] not in ("BucketAlreadyOwnedByYou", "BucketAlreadyExists"):
            raise
    rng = random.Random(12)
    for n in range(6):
        today = date(2026, 9, 1) + timedelta(days=n)
        send_payments(today, rng)
        print("night after", today)
        nightly(today + timedelta(days=1))


if __name__ == "__main__":
    main()
