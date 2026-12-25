"""Log shipper: each app host buffers its lines and flushes them to S3 as gzip files."""
import gzip
import json
import random
import threading
from datetime import datetime, timezone

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
FLUSH_LINES = 40
LEVELS = ["INFO", "INFO", "INFO", "WARN", "ERROR"]
s3 = boto3.client("s3")


class Shipper:
    def __init__(self, host):
        self.host = host
        self.buffer = []
        self.lines = 0
        self.batches = 0

    def log(self, level, message):
        self.buffer.append({
            "ts": datetime.now(timezone.utc).isoformat(),
            "host": self.host,
            "level": level,
            "message": message,
        })
        if len(self.buffer) >= FLUSH_LINES:
            self.flush()

    def flush(self):
        if not self.buffer:
            return
        now = datetime.now(timezone.utc)
        key = f"r01/logs/{now:%Y/%m/%d}/{self.host}-{now:%H%M%S}.json.gz"
        text = "\n".join(json.dumps(line) for line in self.buffer)
        s3.put_object(
            Bucket=BUCKET,
            Key=key,
            Body=gzip.compress(text.encode()),
            ContentType="application/gzip",
        )
        self.lines += len(self.buffer)
        self.batches += 1
        self.buffer = []


def serve(shipper, requests):
    rng = random.Random(shipper.host)
    for n in range(requests):
        took = rng.randint(2, 900)
        shipper.log(rng.choice(LEVELS), f"GET /orders/{rng.randint(1, 9999)} {took}ms")
    shipper.flush()


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    shippers = [Shipper(f"web-{n}") for n in range(1, 5)]
    threads = [threading.Thread(target=serve, args=(s, 1000)) for s in shippers]
    for t in threads:
        t.start()
    for t in threads:
        t.join()
    print("shipped", sum(s.lines for s in shippers), "lines in",
          sum(s.batches for s in shippers), "batches")


if __name__ == "__main__":
    main()
