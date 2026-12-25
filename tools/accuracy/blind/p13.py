"""Publish hourly partitions; downstream jobs start on a partition's _SUCCESS file."""
import json
import os
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
ROOT = "p13/events"
PARTS = 20
s3 = boto3.client("s3")


def write_part(hour, n):
    s3.put_object(Bucket=BUCKET, Key=f"{ROOT}/hour={hour:02d}/part-{n:03d}.bin", Body=os.urandom(150_000))


def publish(pool, hour):
    futures = [pool.submit(write_part, hour, n) for n in range(PARTS)]
    s3.put_object(Bucket=BUCKET, Key=f"{ROOT}/hour={hour:02d}/_SUCCESS",
                  Body=json.dumps({"parts": PARTS}))
    return futures


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    pending = []
    with ThreadPoolExecutor(8) as pool:
        for hour in range(10):
            pending += publish(pool, hour)
        for f in pending:
            f.result()
    print("published", len(pending), "parts")


main()
