"""Find the scans that were made with an old scanner firmware."""
import os
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
PREFIX = "p06/scans/"
s3 = boto3.client("s3")


def seed(n):
    def put(i):
        s3.put_object(Bucket=BUCKET, Key=f"{PREFIX}{i:05d}.img", Body=os.urandom(30_000),
                      Metadata={"firmware": f"2.{i % 6}", "operator": f"op{i % 4}"})
    with ThreadPoolExecutor(10) as pool:
        list(pool.map(put, range(n)))


def firmware(key):
    head = s3.head_object(Bucket=BUCKET, Key=key)
    return key, head["Metadata"].get("firmware", "0.0")


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    seed(200)
    keys = []
    for page in s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=PREFIX):
        keys += [o["Key"] for o in page.get("Contents", [])]
    with ThreadPoolExecutor(10) as pool:
        old = [key for key, version in pool.map(firmware, keys) if version < "2.2"]
    print(len(old), "of", len(keys), "need a rescan")


main()
