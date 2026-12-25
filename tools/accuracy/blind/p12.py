"""Storage report: bytes and newest file for every team."""
import os
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
PREFIX = "p12/teams/"
TEAMS = ["billing", "growth", "infra", "ml", "search"]
s3 = boto3.client("s3")
pool = ThreadPoolExecutor(10)


def seed():
    def put(i):
        team = TEAMS[i % len(TEAMS)]
        s3.put_object(Bucket=BUCKET, Key=f"{PREFIX}{team}/file-{i:04d}.bin", Body=os.urandom(500 + i * 37))
    list(pool.map(put, range(250)))


def describe(key):
    info = s3.head_object(Bucket=BUCKET, Key=key)
    return key, info["ContentLength"], info["LastModified"]


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    seed()
    keys = []
    for page in s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=PREFIX):
        keys.extend(o["Key"] for o in page.get("Contents", []))
    size, newest = defaultdict(int), {}
    for key, length, modified in pool.map(describe, keys):
        team = key[len(PREFIX):].split("/")[0]
        size[team] += length
        newest[team] = max(newest.get(team, modified), modified)
    for team in sorted(size):
        print(f"{team:10} {size[team]:>10} {newest[team]:%Y-%m-%d %H:%M}")


main()
