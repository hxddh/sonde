"""Transit agency: publish the departures of every stop as JSON for the website.

The browser fetches stops/<number>.json straight from the bucket, so the files are stored compressed and the
browser unpacks them by itself. A stop where nothing runs today still has its file. Runs every ten minutes.
"""
import gzip
import json
import random
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"x06/{uuid.uuid4().hex[:8]}/"
LINES = ["4", "7", "11", "N2", "S1"]
s3 = boto3.client("s3")


def departures():
    """What the control room knows about the next hours, by stop."""
    rng = random.Random(64)
    stops = {}
    for number in range(100, 220):
        if rng.random() < 0.2:
            stops[number] = []
            continue
        minute, found = 0, []
        while minute < 180:
            minute += rng.randrange(1, 14)
            found.append({
                "line": rng.choice(LINES),
                "in_minutes": minute,
                "late": rng.choice([0, 0, 0, 1, 2, 5]),
                "platform": rng.choice("AB"),
            })
        stops[number] = found
    return stops


def pack(data):
    """Compress, unless that makes it larger."""
    packed = gzip.compress(data, mtime=0)
    return packed if len(packed) < len(data) else data


def publish(stop):
    number, rows = stop
    plain = json.dumps(rows, separators=(",", ":")).encode()
    body = pack(plain)
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{BASE}stops/{number}.json",
        Body=body,
        ContentType="application/json",
        ContentEncoding="gzip",
        CacheControl="public, max-age=60",
    )
    return len(plain), len(body)


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    stops = departures()
    with ThreadPoolExecutor(8) as pool:
        sizes = list(pool.map(publish, stops.items()))
    plain = sum(size for size, _ in sizes)
    stored = sum(size for _, size in sizes)
    print(f"{len(sizes)} stops published, {plain / 1000:.0f} KB as {stored / 1000:.0f} KB")


if __name__ == "__main__":
    main()
