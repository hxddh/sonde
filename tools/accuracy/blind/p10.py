"""Load inbox batches into a table, with a checkpoint so a restart carries on."""
import json
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
CHECKPOINT = "p10/checkpoint.json"
BATCHES, GROUP = 64, 8
s3 = boto3.client("s3")
pool = ThreadPoolExecutor(8)


class Preempted(Exception):
    """The spot machine under the loader went away."""


def read_json(key):
    return json.loads(s3.get_object(Bucket=BUCKET, Key=key)["Body"].read())


def load_batch(n):
    orders = read_json(f"p10/inbox/batch-{n:04d}.json")
    rows = [{**o, "cents": round(o["amount"] * 100)} for o in orders]
    s3.put_object(Bucket=BUCKET, Key=f"p10/orders/part-{uuid.uuid4()}.json", Body=json.dumps(rows))


def run(machine):
    start = read_json(CHECKPOINT)["next"]
    for first in range(start, BATCHES, GROUP):
        list(pool.map(load_batch, range(first, first + GROUP)))
        if machine < 2 and first == (machine + 1) * 2 * GROUP:
            raise Preempted
        s3.put_object(Bucket=BUCKET, Key=CHECKPOINT, Body=json.dumps({"next": first + GROUP}))


def report():
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix="p10/orders/")
    keys = [o["Key"] for page in pages for o in page.get("Contents", [])]
    rows = [r for part in pool.map(read_json, keys) for r in part]
    print(len(rows), "orders,", sum(r["cents"] for r in rows) / 100, "in total")


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    list(pool.map(lambda n: s3.put_object(
        Bucket=BUCKET, Key=f"p10/inbox/batch-{n:04d}.json",
        Body=json.dumps([{"id": n * 100 + i, "amount": 1.25 * i} for i in range(100)])), range(BATCHES)))
    s3.put_object(Bucket=BUCKET, Key=CHECKPOINT, Body=json.dumps({"next": 0}))
    for machine in range(3):
        try:
            run(machine)
            break
        except Preempted:
            print("machine", machine, "gone, starting another")
    report()


main()
