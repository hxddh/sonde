"""Housing association: make the monthly statement of each building and file it.

Every statement is stored twice: in the archive under its month, and as current.csv.gz, which the
tenants' portal links to.
"""
import csv
import gzip
import io
import random
import uuid

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"u05/{uuid.uuid4().hex[:8]}/"
MONTH = "2026-02"
BUILDINGS = {"alder-court": 48, "beech-house": 120, "cedar-row": 22, "dogwood-place": 64}
s3 = boto3.client("s3")


def charges(flats, seed):
    """Rent, heating and water for each flat, as the accounts give them."""
    rng = random.Random(seed)
    for flat in range(1, flats + 1):
        yield {
            "flat": flat,
            "rent": rng.randrange(520, 1240),
            "heating": rng.randrange(40, 160),
            "water": rng.randrange(12, 60),
        }


def statement(rows):
    """The statement as a gzipped CSV file in memory, and its total."""
    total = 0
    buffer = io.BytesIO()
    with gzip.GzipFile(fileobj=buffer, mode="wb", mtime=0) as packed:
        with io.TextIOWrapper(packed, encoding="utf-8", newline="") as text:
            writer = csv.writer(text)
            writer.writerow(["flat", "rent", "heating", "water", "sum"])
            for row in rows:
                due = row["rent"] + row["heating"] + row["water"]
                writer.writerow([row["flat"], row["rent"], row["heating"], row["water"], due])
                total += due
    buffer.seek(0)
    return buffer, total


def file_statement(building, buffer):
    headers = {
        "ContentType": "application/gzip",
        "ContentDisposition": f'attachment; filename="{building}-{MONTH}.csv.gz"',
    }
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{BASE}archive/{MONTH}/{building}.csv.gz",
        Body=buffer,
        **headers,
    )
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{BASE}portal/{building}/current.csv.gz",
        Body=buffer,
        CacheControl="no-cache",
        **headers,
    )


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    grand_total = 0
    for seed, (building, flats) in enumerate(BUILDINGS.items()):
        buffer, total = statement(charges(flats, seed))
        file_statement(building, buffer)
        grand_total += total
        print(f"{building:14} {flats:4} flats {total:9} EUR")
    print(f"{MONTH}: {len(BUILDINGS)} statements filed, {grand_total} EUR due")


if __name__ == "__main__":
    main()
