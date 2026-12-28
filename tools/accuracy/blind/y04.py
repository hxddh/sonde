"""Energy use of the ovens in a bakery, from the logs of the oven gateway.

The gateway packs its readings every quarter of an hour and adds the pack to the shift's log, so
a log grows by one gzip pack at a time and is sent when the shift is over. This job reads a shift's
log as a stream, as those of the big sites do not fit in memory, and stores the kWh of each oven.
"""
import gzip
import json
import os
import random
import uuid
import zlib
from collections import defaultdict

import boto3
from botocore.exceptions import ClientError

ENDPOINT = os.environ["AWS_ENDPOINT_URL"]
BUCKET = "demo-bucket"
ROOT = f"y04/{uuid.uuid4().hex[:8]}"
SHIFTS = ["2026-04-07-early", "2026-04-07-late", "2026-04-07-night"]
OVENS = [f"oven-{n}" for n in range(1, 7)]

s3 = boto3.client("s3", endpoint_url=ENDPOINT)


def gateway_log(rng):
    """What the gateway sends for one shift: 32 packs of 15 minutes, one after the other."""
    log = bytearray()
    for quarter in range(32):
        lines = [
            json.dumps({"min": quarter * 15 + minute, "oven": oven, "kw": round(rng.uniform(8, 31), 2)})
            for minute in range(15)
            for oven in OVENS
        ]
        log += gzip.compress(("\n".join(lines) + "\n").encode())
    return bytes(log)


def readings(key):
    """The readings of a log, line by line, without holding the whole log."""
    body = s3.get_object(Bucket=BUCKET, Key=key)["Body"]
    unpack = zlib.decompressobj(wbits=31)
    rest = b""
    for chunk in body.iter_chunks(16 * 1024):
        *lines, rest = (rest + unpack.decompress(chunk)).split(b"\n")
        for line in lines:
            yield json.loads(line)
    if rest:
        yield json.loads(rest)


def energy(key):
    """Each reading is the mean power over one minute."""
    kwh = defaultdict(float)
    for reading in readings(key):
        kwh[reading["oven"]] += reading["kw"] / 60
    return {oven: round(value, 1) for oven, value in sorted(kwh.items())}


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError as err:
        if err.response["Error"]["Code"] not in ("BucketAlreadyOwnedByYou", "BucketAlreadyExists"):
            raise
    rng = random.Random(77)
    for shift in SHIFTS:
        s3.put_object(Bucket=BUCKET, Key=f"{ROOT}/logs/{shift}.jsonl.gz", Body=gateway_log(rng))

    for shift in SHIFTS:
        used = energy(f"{ROOT}/logs/{shift}.jsonl.gz")
        s3.put_object(
            Bucket=BUCKET,
            Key=f"{ROOT}/energy/{shift}.json",
            Body=json.dumps({"shift": shift, "kwh": used}).encode(),
            ContentType="application/json",
        )
        print(shift, used)


if __name__ == "__main__":
    main()
