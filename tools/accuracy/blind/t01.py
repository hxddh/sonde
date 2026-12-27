"""Leisure centre: load a day's turnstile export into S3, then report the visits per gate."""
import csv
import io
import json
import random
import uuid
from collections import Counter
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.config import Config
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"t01/{uuid.uuid4().hex[:8]}/turnstiles/"
DAY = "2024-09-03"
s3 = boto3.client("s3", config=Config(max_pool_connections=16))


def export(entries):
    """The CSV the access control system writes at closing time."""
    rng = random.Random(3)
    out = io.StringIO()
    writer = csv.writer(out)
    writer.writerow(["time", "gate", "card", "direction"])
    seconds = sorted(rng.randrange(6 * 3600, 22 * 3600) for _ in range(entries))
    for s in seconds:
        writer.writerow([
            f"{DAY}T{s // 3600:02d}:{s // 60 % 60:02d}:{s % 60:02d}",
            rng.choice(["pool", "gym", "sauna", "courts"]),
            f"C{rng.randrange(10**6):06d}",
            rng.choice(["in", "in", "out"]),
        ])
    return out.getvalue()


def event_key(number, row):
    return f"{BASE}day={DAY}/gate={row['gate']}/{number:06d}-{row['card']}.json"


def load(text):
    """Store the passages under their day and gate."""
    rows = list(csv.DictReader(io.StringIO(text)))

    def store(item):
        number, row = item
        s3.put_object(
            Bucket=BUCKET,
            Key=event_key(number, row),
            Body=json.dumps(row),
            ContentType="application/json",
        )

    with ThreadPoolExecutor(16) as pool:
        list(pool.map(store, enumerate(rows)))
    return len(rows)


def read(key):
    return json.loads(s3.get_object(Bucket=BUCKET, Key=key)["Body"].read())


def visits(day):
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=f"{BASE}day={day}/")
    keys = [o["Key"] for page in pages for o in page.get("Contents", [])]
    counts = Counter()
    with ThreadPoolExecutor(16) as pool:
        for row in pool.map(read, keys):
            if row["direction"] == "in":
                counts[row["gate"]] += 1
    return counts


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    stored = load(export(360))
    print("stored", stored, "passages")
    for gate, count in visits(DAY).most_common():
        print(f"{gate:8} {count}")


if __name__ == "__main__":
    main()
