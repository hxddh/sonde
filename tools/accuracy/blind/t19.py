"""Library website: count the loans per branch over several web servers, with the totals in S3.

Every server has a name of its own (its host name) and runs one counter. A total on the page may
lag by one save, and a server that crashes may lose the loans since its last one.
"""
import json
import random
import threading
import time
import uuid
from collections import Counter
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"t19/{uuid.uuid4().hex[:8]}/loans/"
BRANCHES = ["central", "docks", "hill", "west"]
SAVE_EVERY = 0.4
s3 = boto3.client("s3")


def read_counts(key):
    try:
        return Counter(json.loads(s3.get_object(Bucket=BUCKET, Key=key)["Body"].read()))
    except s3.exceptions.NoSuchKey:
        return Counter()


class LoanCounter:
    """The loans this server has seen since it was first set up."""

    def __init__(self, server):
        self.key = f"{BASE}{server}.json"
        self.counts = read_counts(self.key)
        self.changed = False
        self.saved_at = time.monotonic()

    def add(self, branch):
        self.counts[branch] += 1
        self.changed = True
        if time.monotonic() - self.saved_at >= SAVE_EVERY:
            self.save()

    def save(self):
        if self.changed:
            s3.put_object(Bucket=BUCKET, Key=self.key, Body=json.dumps(self.counts))
            self.changed = False
        self.saved_at = time.monotonic()


def web_server(name, loans):
    """One life of a server process; it saves once more when it is told to stop."""
    rng = random.Random(f"{name}{loans}")
    counter = LoanCounter(name)
    for _ in range(loans):
        counter.add(rng.choice(BRANCHES))
        time.sleep(0.004)
    counter.save()


def totals():
    keys = []
    for page in s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=BASE):
        keys += [obj["Key"] for obj in page.get("Contents", [])]
    with ThreadPoolExecutor(4) as pool:
        return sum(pool.map(read_counts, keys), Counter())


def serve(loans):
    servers = [threading.Thread(target=web_server, args=(f"web-{n}", loans)) for n in range(1, 5)]
    for server in servers:
        server.start()
    for server in servers:
        server.join()


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    serve(300)
    print("before the update:", sum(totals().values()), "loans")
    serve(180)
    counts = totals()
    print("after the update:", sum(counts.values()), "loans")
    for branch in BRANCHES:
        print(f"  {branch:8} {counts[branch]}")


if __name__ == "__main__":
    main()
