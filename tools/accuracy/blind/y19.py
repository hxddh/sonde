"""Water levels of a river, kept by the four districts along it.

Each district sends the full set of its gauges' levels for the season, and again whenever it has
corrected something. The table is partitioned by district, and a district's new set takes the
place of its old one. The flood model reads the table for the whole river.
"""
import json
import os
import random
import uuid
from datetime import date, timedelta

import boto3
import pandas as pd
from botocore.exceptions import ClientError
from deltalake import DeltaTable, write_deltalake

ENDPOINT = os.environ["AWS_ENDPOINT_URL"]
BUCKET = "demo-bucket"
ROOT = f"y19/{uuid.uuid4().hex[:8]}"
TABLE = f"s3://{BUCKET}/{ROOT}/levels"
OPTIONS = {"AWS_ENDPOINT_URL": ENDPOINT, "AWS_ALLOW_HTTP": "true"}
GAUGES = {"upper": ["Kirchau", "Moos"], "gorge": ["Klamm"], "middle": ["Neuhof", "Brueck", "Werd"], "delta": ["Sand"]}

s3 = boto3.client("s3", endpoint_url=ENDPOINT)


def send(district, rng, correction=0):
    """A district's delivery: one JSON with the levels of all its gauges."""
    levels = [
        {
            "gauge": gauge,
            "day": (date(2026, 3, 1) + timedelta(days=n)).isoformat(),
            "cm": rng.randrange(80, 420) + correction,
        }
        for gauge in GAUGES[district]
        for n in range(60)
    ]
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{ROOT}/deliveries/{district}.json",
        Body=json.dumps({"district": district, "levels": levels}).encode(),
        ContentType="application/json",
    )


def take_in(district):
    answer = s3.get_object(Bucket=BUCKET, Key=f"{ROOT}/deliveries/{district}.json")
    delivery = json.loads(answer["Body"].read())
    frame = pd.DataFrame(delivery["levels"])
    frame["day"] = pd.to_datetime(frame["day"]).dt.date
    frame.insert(0, "district", delivery["district"])
    write_deltalake(
        TABLE,
        frame,
        mode="overwrite",
        partition_by=["district"],
        storage_options=OPTIONS,
    )
    return len(frame)


def highest():
    """What the flood model starts from: the highest level of each gauge."""
    frame = DeltaTable(TABLE, storage_options=OPTIONS).to_pandas()
    return frame.groupby(["district", "gauge"])["cm"].max()


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError as err:
        if err.response["Error"]["Code"] not in ("BucketAlreadyOwnedByYou", "BucketAlreadyExists"):
            raise
    rng = random.Random(1501)
    for district in GAUGES:
        send(district, rng)
        print(f"{district}: {take_in(district)} levels taken in")
    send("middle", rng, correction=4)
    print(f"middle, corrected: {take_in('middle')} levels taken in")
    print(highest().to_string())


if __name__ == "__main__":
    main()
