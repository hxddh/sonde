"""Internet provider: follow the log of a customer's router and count what goes wrong on the line.

The router stores its whole log under one key every few moments, always in full lines. The collector
reads on from where it was. The router keeps the log of one day; the day before is in router.log.1.
"""
import random
import threading
import time
import uuid
from collections import Counter

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"u12/{uuid.uuid4().hex[:8]}/"
LOG = BASE + "routers/4471/router.log"
EVENTS = ["link up", "link down", "auth failed", "dhcp renew", "crc error", "ntp sync"]
s3 = boto3.client("s3")


class Router(threading.Thread):
    def __init__(self):
        super().__init__()
        self.written = 0

    def run(self):
        rng = random.Random(4471)
        for day, stores in (("08-01", 14), ("08-02", 16)):
            lines = []
            for n in range(stores):
                for _ in range(rng.randrange(20, 60) if n else 700):
                    lines.append(f"{day} {len(lines):06} {rng.choice(EVENTS)}\n")
                    self.written += 1
                s3.put_object(Bucket=BUCKET, Key=LOG, Body="".join(lines), ContentType="text/plain")
                time.sleep(0.1)
            s3.put_object(Bucket=BUCKET, Key=LOG + ".1", Body="".join(lines), ContentType="text/plain")


class Collector:
    def __init__(self, key):
        self.key = key
        self.offset = 0
        self.lines = 0
        self.events = Counter()

    def poll(self):
        """Take in what was added to the log since the last time."""
        try:
            answer = s3.get_object(Bucket=BUCKET, Key=self.key, Range=f"bytes={self.offset}-")
        except ClientError as err:
            if err.response["Error"]["Code"] in ("InvalidRange", "NoSuchKey"):
                return 0
            raise
        added = answer["Body"].read()
        self.offset += len(added)
        lines = added.decode().splitlines()
        for line in lines:
            self.events[line[13:]] += 1
        self.lines += len(lines)
        return len(lines)


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    router = Router()
    collector = Collector(LOG)
    router.start()
    while router.is_alive():
        time.sleep(0.25)
        collector.poll()
    collector.poll()
    print(f"{collector.lines} lines read from router 4471")
    for event in ("link down", "auth failed", "crc error"):
        print(f"  {event:12} {collector.events[event]}")


if __name__ == "__main__":
    main()
