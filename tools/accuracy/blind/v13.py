"""Water board: monthly consumption per district from the meter export.

The export of all meters is one CSV file, in some months larger than the memory of the small machine this runs
on, so it is read as a stream and never held as a whole.
"""
import io
import random
import uuid
from collections import Counter

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"v13/{uuid.uuid4().hex[:8]}/"
EXPORT = BASE + "exports/meters-2026-08.csv"
s3 = boto3.client("s3")


class S3File(io.RawIOBase):
    """An object in S3 as a file to read from."""

    def __init__(self, key):
        head = s3.head_object(Bucket=BUCKET, Key=key)
        self.key = key
        self.size = head["ContentLength"]
        self.etag = head["ETag"]
        self.at = 0

    def readable(self):
        return True

    def readinto(self, buffer):
        if self.at >= self.size:
            return 0
        last = min(self.at + len(buffer), self.size) - 1
        answer = s3.get_object(
            Bucket=BUCKET, Key=self.key, Range=f"bytes={self.at}-{last}", IfMatch=self.etag
        )
        data = answer["Body"].read()
        buffer[:len(data)] = data
        self.at += len(data)
        return len(data)


def lines_of(key):
    with io.BufferedReader(S3File(key)) as file:
        for line in file:
            yield line.decode().rstrip("\r\n")


def export():
    """The file as the metering system delivers it."""
    rng = random.Random(1)
    out = io.StringIO()
    out.write("meter,district,day,litres\n")
    for _ in range(60_000):
        meter = rng.randrange(10_000, 99_999)
        out.write(f"{meter},D{meter % 7},2026-08-{rng.randrange(1, 32):02},{rng.randrange(40, 900)}\n")
    s3.put_object(Bucket=BUCKET, Key=EXPORT, Body=out.getvalue().encode(), ContentType="text/csv")


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    export()

    litres, readings = Counter(), 0
    lines = lines_of(EXPORT)
    next(lines)
    for line in lines:
        _, district, _, amount = line.split(",")
        litres[district] += int(amount)
        readings += 1

    report = ["district,cubic_metres"]
    report += [f"{district},{amount / 1000:.1f}" for district, amount in sorted(litres.items())]
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{BASE}reports/2026-08.csv",
        Body="\n".join(report).encode(),
        ContentType="text/csv",
    )
    print(f"{readings} readings, {sum(litres.values()) / 1000:.0f} cubic metres in {len(litres)} districts")


if __name__ == "__main__":
    main()
