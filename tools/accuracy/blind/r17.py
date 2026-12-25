"""A key-value store's log in S3: the primary appends segments, a replica follows them."""
import json
import random
import threading
import time
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
SEGMENTS = 60


class Primary:
    """The only writer of its log: a segment is sent when the one before it is stored."""

    def __init__(self, base):
        self.s3 = boto3.client("s3")
        self.base = base
        self.id = uuid.uuid4().hex
        self.seq = 0
        self.table = {}

    def commit(self, changes):
        key = f"{self.base}wal/{self.seq:012d}.json"
        body = json.dumps({"writer": self.id, "seq": self.seq, "changes": changes}).encode()
        try:
            self.s3.put_object(Bucket=BUCKET, Key=key, Body=body, IfNoneMatch="*")
        except ClientError as err:
            if err.response["ResponseMetadata"]["HTTPStatusCode"] != 412:
                raise
            # a retry of our own request finds the segment it stored the first time
            if self.s3.get_object(Bucket=BUCKET, Key=key)["Body"].read() != body:
                raise RuntimeError("another primary has taken over this log") from err
        self.seq += 1
        self.table.update(changes)


class Replica:
    def __init__(self, base):
        self.s3 = boto3.client("s3")
        self.base = base
        self.state = {"last": None, "next": 0, "table": {}}
        try:
            self.state = json.loads(self.read(f"{base}replica/snapshot.json"))
        except ClientError as err:
            if err.response["Error"]["Code"] != "NoSuchKey":
                raise

    def read(self, key):
        return self.s3.get_object(Bucket=BUCKET, Key=key)["Body"].read()

    def follow(self):
        args = {"Bucket": BUCKET, "Prefix": f"{self.base}wal/"}
        if self.state["last"]:
            args["StartAfter"] = self.state["last"]
        keys = []
        for page in self.s3.get_paginator("list_objects_v2").paginate(**args):
            keys += [o["Key"] for o in page.get("Contents", [])]
        if not keys:
            return
        with ThreadPoolExecutor(6) as pool:
            for key, body in zip(keys, pool.map(self.read, keys)):
                segment = json.loads(body)
                if segment["seq"] != self.state["next"]:
                    raise RuntimeError(f"segment {self.state['next']} is missing")
                self.state["table"].update(segment["changes"])
                self.state["next"] += 1
                self.state["last"] = key
        self.s3.put_object(
            Bucket=BUCKET, Key=f"{self.base}replica/snapshot.json", Body=json.dumps(self.state)
        )


def write_load(primary):
    rng = random.Random(17)
    for _ in range(SEGMENTS):
        primary.commit({f"user:{rng.randint(1, 200)}": rng.randint(0, 999) for _ in range(5)})
        time.sleep(0.05)


def main():
    base = f"r17/db-{uuid.uuid4().hex[:8]}/"
    try:
        boto3.client("s3").create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    primary = Primary(base)
    writer = threading.Thread(target=write_load, args=(primary,))
    writer.start()
    replica, rounds = Replica(base), 0
    while writer.is_alive():
        time.sleep(0.8)
        replica.follow()
        rounds += 1
        if rounds == 3:
            replica = Replica(base)  # the replica is restarted
    writer.join()
    replica.follow()
    print(f"{primary.seq} segments, replica has {len(replica.state['table'])} rows, "
          f"same as primary: {replica.state['table'] == primary.table}")


if __name__ == "__main__":
    main()
