"""Send the day's results of a water laboratory to the counties.

Each county gets one CSV with every sample measured for it that day. The lab system deletes its
own copy after a month, so the files in the bucket are the record the counties work from: every
measured sample has to be in them.
"""
import csv
import os
import random
import tempfile
import uuid
from datetime import date

import boto3
from botocore.exceptions import ClientError

ENDPOINT = os.environ["AWS_ENDPOINT_URL"]
BUCKET = "demo-bucket"
PREFIX = f"y01/{uuid.uuid4().hex[:8]}/results"
FIELDS = ["sample", "well", "nitrate_mg_l", "ph", "coliforms", "chemist"]
COUNTIES = {"alder": 640, "birch": 415, "cedar": 980, "hazel": 72}

s3 = boto3.client("s3", endpoint_url=ENDPOINT)


def measured(county, count, rng):
    """The samples the lab system holds for a county, in the order they were measured."""
    for n in range(count):
        yield {
            "sample": f"{county[:2].upper()}-{n:05d}",
            "well": f"W{rng.randrange(1, 400):03d}",
            "nitrate_mg_l": round(rng.uniform(0.5, 60), 2),
            "ph": round(rng.gauss(7.2, 0.3), 2),
            "coliforms": rng.choice([0, 0, 0, 0, 1, 3]),
            "chemist": rng.choice(["ik", "mo", "ts"]),
        }


def send(county, samples, day):
    key = f"{PREFIX}/{day:%Y/%m/%d}/{county}.csv"
    with tempfile.NamedTemporaryFile("w", suffix=".csv", newline="", encoding="utf-8") as tmp:
        writer = csv.DictWriter(tmp, FIELDS)
        writer.writeheader()
        count = over_limit = 0
        for sample in samples:
            writer.writerow(sample)
            count += 1
            over_limit += sample["nitrate_mg_l"] > 50
        s3.upload_file(
            tmp.name,
            BUCKET,
            key,
            ExtraArgs={"ContentType": "text/csv; charset=utf-8", "Metadata": {"county": county}},
        )
    return key, count, over_limit


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError as err:
        if err.response["Error"]["Code"] not in ("BucketAlreadyOwnedByYou", "BucketAlreadyExists"):
            raise
    rng = random.Random(4711)
    day = date(2026, 5, 12)
    for county, count in COUNTIES.items():
        key, sent, over_limit = send(county, measured(county, count, rng), day)
        print(f"{county}: {sent} samples, {over_limit} over the nitrate limit -> {key}")


if __name__ == "__main__":
    main()
