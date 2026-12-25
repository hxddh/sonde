"""Price list: publish a full new set on every run, keep the last two sets."""
import json
import random
import time
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
SETS, CURRENT = "q19/sets/", "q19/current.json"
s3 = boto3.client("s3")


def read_current():
    try:
        got = s3.get_object(Bucket=BUCKET, Key=CURRENT)
        return json.loads(got["Body"].read())["sets"], {"IfMatch": got["ETag"]}
    except s3.exceptions.NoSuchKey:
        return [], {"IfNoneMatch": "*"}


def publish(pool):
    known, condition = read_current()
    name = uuid.uuid4().hex

    def write(n):
        prices = {f"item-{n}-{i}": random.randint(100, 9999) for i in range(200)}
        s3.put_object(Bucket=BUCKET, Key=f"{SETS}{name}/{n:03d}.json", Body=json.dumps(prices))

    list(pool.map(write, range(16)))
    keep = [name, *known][:2]
    s3.put_object(Bucket=BUCKET, Key=CURRENT, Body=json.dumps({"sets": keep}), **condition)
    return keep, set(known) - set(keep)


def clean(keep, retired):
    day_ago = time.time() - 86400
    for page in s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=SETS):
        old = []
        for item in page.get("Contents", []):
            name = item["Key"][len(SETS):].split("/")[0]
            if name in retired or (name not in keep and item["LastModified"].timestamp() < day_ago):
                old.append({"Key": item["Key"]})
        if old:
            answer = s3.delete_objects(Bucket=BUCKET, Delete={"Objects": old, "Quiet": True})
            if answer.get("Errors"):
                print("left for the next run:", len(answer["Errors"]))


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    with ThreadPoolExecutor(8) as pool:
        for _ in range(5):
            keep, retired = publish(pool)
            clean(keep, retired)
            print("published", keep[0][:8], "retired", len(retired))


if __name__ == "__main__":
    main()
