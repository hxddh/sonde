"""Supermarket: publish the shelf prices as a new set of files, and let the shops load the set.

A set is one file per department under its own folder. current.json names the set in force.
"""
import json
import random
import threading
import time
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"t10/{uuid.uuid4().hex[:8]}/prices/"
CURRENT = BASE + "current.json"
DEPARTMENTS = [f"dept-{n:02d}" for n in range(40)]
s3 = boto3.client("s3")


def current():
    return json.loads(s3.get_object(Bucket=BUCKET, Key=CURRENT)["Body"].read())["set"]


def publish(number, previous):
    """Store set `number`, put it in force and clear away the one before."""
    name = f"set-{number:05d}"
    rng = random.Random(number)

    def put(department):
        prices = {f"{department}-{i:03d}": rng.randrange(49, 2999) for i in range(150)}
        s3.put_object(
            Bucket=BUCKET, Key=f"{BASE}{name}/{department}.json", Body=json.dumps(prices)
        )

    with ThreadPoolExecutor(6) as pool:
        list(pool.map(put, DEPARTMENTS))
    s3.put_object(Bucket=BUCKET, Key=CURRENT, Body=json.dumps({"set": name}))
    if previous:
        old = [{"Key": f"{BASE}{previous}/{d}.json"} for d in DEPARTMENTS]
        answer = s3.delete_objects(Bucket=BUCKET, Delete={"Objects": old, "Quiet": True})
        if answer.get("Errors"):
            raise RuntimeError(f"not deleted: {answer['Errors']}")
    return name


class Shop:
    """A shop's server: loads the set in force for its tills."""

    def __init__(self):
        self.prices = {}
        self.loads = 0
        self.failed = 0

    def load(self):
        name = current()

        def fetch(department):
            key = f"{BASE}{name}/{department}.json"
            return json.loads(s3.get_object(Bucket=BUCKET, Key=key)["Body"].read())

        fresh = {}
        with ThreadPoolExecutor(4) as pool:
            for prices in pool.map(fetch, DEPARTMENTS):
                fresh.update(prices)
        self.prices = fresh
        self.loads += 1

    def run(self, closing):
        while not closing.is_set():
            try:
                self.load()
            except ClientError as err:
                self.failed += 1
                print("shop: prices not loaded:", err.response["Error"]["Code"])
            time.sleep(0.05)


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    name = publish(1, None)
    shop, closing = Shop(), threading.Event()
    server = threading.Thread(target=shop.run, args=(closing,))
    server.start()
    for number in range(2, 8):
        time.sleep(0.35)
        name = publish(number, name)
    closing.set()
    server.join()
    print(f"in force: {name}; the shop loaded {shop.loads} times, {len(shop.prices)} prices")


if __name__ == "__main__":
    main()
