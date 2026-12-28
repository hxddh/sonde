"""Museum: how much room do the scans of each department take, and which are the largest?

Scans lie under scans/<department>/<inventory number>.tif. The figures go into the yearly report.
"""
import heapq
import json
import random
import uuid
from collections import Counter
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"x07/{uuid.uuid4().hex[:8]}/"
SCANS = BASE + "scans/"
DEPARTMENTS = {"coins": 260, "prints": 210, "textiles": 140, "maps": 90}
s3 = boto3.client("s3")
bucket = boto3.resource("s3").Bucket(BUCKET)


def digitise():
    """The scans the photographers have delivered so far."""
    rng = random.Random(1897)
    scans = [
        (f"{SCANS}{department}/{rng.randrange(1870, 1990)}.{number:04}.tif", rng.randrange(400, 9_000))
        for department, count in DEPARTMENTS.items()
        for number in range(count)
    ]

    def store(scan):
        key, size = scan
        s3.put_object(Bucket=BUCKET, Key=key, Body=b"II*\0" + bytes(size), ContentType="image/tiff")

    with ThreadPoolExecutor(8) as pool:
        list(pool.map(store, scans))


def take_stock():
    """Number and bytes of the scans by department, and the ten largest."""
    count, size = Counter(), Counter()
    largest = []
    for scan in bucket.objects.filter(Prefix=SCANS).page_size(20):
        name = scan.key.removeprefix(SCANS)
        department = name.split("/")[0]
        count[department] += 1
        size[department] += scan.size
        heapq.heappush(largest, (scan.size, name))
        if len(largest) > 10:
            heapq.heappop(largest)
    return count, size, sorted(largest, reverse=True)


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    digitise()

    count, size, largest = take_stock()
    report = {
        "departments": {name: {"scans": count[name], "bytes": size[name]} for name in sorted(count)},
        "largest": [{"scan": name, "bytes": number} for number, name in largest],
    }
    bucket.put_object(
        Key=BASE + "report-2026.json",
        Body=json.dumps(report, indent=1).encode(),
        ContentType="application/json",
    )
    for name, figures in report["departments"].items():
        print(f"{name:<9} {figures['scans']:4} scans {figures['bytes'] / 1e6:7.2f} MB")


if __name__ == "__main__":
    main()
