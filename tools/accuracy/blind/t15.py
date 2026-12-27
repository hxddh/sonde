"""Warehouse: several packing stations take orders from one inbox and print a parcel label for each.

A station moves an order from inbox/ to its own claimed/ folder before it works on it. After a
restart it first finishes what is still in that folder.
"""
import json
import random
import threading
import uuid

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"t15/{uuid.uuid4().hex[:8]}/"
INBOX = BASE + "inbox/"
s3 = boto3.client("s3")


def web_shop(count):
    rng = random.Random(31)
    for n in range(count):
        order = {"order": 70_000 + n, "to": f"{rng.randrange(1, 200)} Mill Lane", "kg": rng.randrange(1, 20)}
        s3.put_object(Bucket=BUCKET, Key=f"{INBOX}{order['order']}.json", Body=json.dumps(order))


def keys_under(prefix):
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=prefix)
    return [obj["Key"] for page in pages for obj in page.get("Contents", [])]


class Station:
    def __init__(self, name):
        self.name = name
        self.claimed = f"{BASE}claimed/{name}/"
        self.labels = 0

    def claim(self, key):
        """Move the order to our folder; None if another station has taken it."""
        mine = self.claimed + key.rsplit("/", 1)[1]
        try:
            s3.copy_object(Bucket=BUCKET, Key=mine, CopySource={"Bucket": BUCKET, "Key": key})
        except ClientError as err:
            if err.response["Error"]["Code"] == "NoSuchKey":
                return None
            raise
        s3.delete_object(Bucket=BUCKET, Key=key)
        return mine

    def pack(self, mine):
        order = json.loads(s3.get_object(Bucket=BUCKET, Key=mine)["Body"].read())
        label = f"PARCEL {order['order']}\n{order['to']}\n{order['kg']} kg\nstation {self.name}\n"
        s3.put_object(
            Bucket=BUCKET,
            Key=f"{BASE}printer/{self.name}/{order['order']}.txt",
            Body=label,
            ContentType="text/plain",
        )
        s3.delete_object(Bucket=BUCKET, Key=mine)
        self.labels += 1

    def run(self):
        for mine in keys_under(self.claimed):
            self.pack(mine)
        while waiting := keys_under(INBOX):
            for key in waiting:
                mine = self.claim(key)
                if mine:
                    self.pack(mine)


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    web_shop(40)
    stations = [Station(name) for name in ("east", "west", "south")]
    threads = [threading.Thread(target=station.run) for station in stations]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()
    for station in stations:
        print(f"{station.name:6} {station.labels} labels")


if __name__ == "__main__":
    main()
