"""Ship greenhouse sensor readings in small batches, one bucket per month."""
import datetime as dt
import json
import logging
import random

import boto3
from botocore.exceptions import ClientError

logging.basicConfig(level=logging.INFO, format="%(levelname)s %(message)s")
log = logging.getLogger("greenhouse")
s3 = boto3.client("s3")
BATCH = 20


def month_bucket(ts):
    return f"greenhouse-{ts:%Y-%m}"


def readings(start, count):
    rng = random.Random(3)
    for n in range(count):
        ts = start + dt.timedelta(minutes=6 * n)
        yield {
            "ts": ts.isoformat(),
            "bay": n % 4,
            "temp": round(rng.gauss(21, 1.5), 2),
            "humidity": round(rng.gauss(64, 4), 1),
        }


class Shipper:
    def __init__(self, start):
        self.buffer = []
        self.seen = 0
        s3.create_bucket(Bucket=month_bucket(start))

    def add(self, reading):
        self.buffer.append(reading)
        self.seen += 1
        if len(self.buffer) >= BATCH:
            self.flush()

    def flush(self):
        if not self.buffer:
            return
        first = dt.datetime.fromisoformat(self.buffer[0]["ts"])
        body = "\n".join(json.dumps(r) for r in self.buffer).encode()
        try:
            s3.put_object(
                Bucket=month_bucket(first),
                Key=f"{first:%d/%H%M}.jsonl",
                Body=body,
                ContentType="application/x-ndjson",
            )
        except ClientError as exc:
            log.warning("batch %s: %s", first.isoformat(), exc)
        self.buffer = []


def main():
    start = dt.datetime(2026, 10, 31, 12, 0)
    shipper = Shipper(start)
    for reading in readings(start, 300):
        shipper.add(reading)
    shipper.flush()
    log.info("stopped after %d readings", shipper.seen)


if __name__ == "__main__":
    main()
