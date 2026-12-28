"""Bakery chain: every hour the tills send their sales, which are added to one Parquet dataset per shop."""
import os
import random
import uuid
from datetime import datetime, timedelta
from urllib.parse import urlsplit

import boto3
import pyarrow as pa
import pyarrow.compute as pc
import pyarrow.dataset as ds
from botocore.exceptions import ClientError
from pyarrow import fs

BUCKET = "demo-bucket"
BASE = f"u01/{uuid.uuid4().hex[:8]}"
SHOPS = ["harbour", "market", "station", "west-end"]
PRODUCTS = ["rye", "baguette", "croissant", "pretzel", "seed roll"]
OPENING = datetime(2026, 4, 11, 7, 0)
HOURS = 6

PARTITIONING = ds.partitioning(pa.schema([("shop", pa.string())]), flavor="hive")


def open_store():
    endpoint = os.environ.get("AWS_ENDPOINT_URL")
    if not endpoint:
        return fs.S3FileSystem(allow_delayed_open=True)
    url = urlsplit(endpoint)
    return fs.S3FileSystem(allow_delayed_open=True, endpoint_override=url.netloc, scheme=url.scheme)


def till_export(hour_start, rng):
    """The rows that the tills of all shops hand over for one hour."""
    rows = rng.randrange(6_000, 9_000)
    return pa.table({
        "shop": [rng.choice(SHOPS) for _ in range(rows)],
        "sold_at": [hour_start + timedelta(seconds=rng.randrange(3600)) for _ in range(rows)],
        "product": [rng.choice(PRODUCTS) for _ in range(rows)],
        "cents": pa.array([rng.randrange(80, 900) for _ in range(rows)], pa.int32()),
    })


def append_hour(table, store):
    """Add one hour of sales to the dataset."""
    ds.write_dataset(
        table.sort_by("sold_at"),
        f"{BUCKET}/{BASE}/sales",
        filesystem=store,
        format="parquet",
        partitioning=PARTITIONING,
        existing_data_behavior="overwrite_or_ignore",
        create_dir=False,
    )


def takings_by_shop(store):
    sales = ds.dataset(f"{BUCKET}/{BASE}/sales", filesystem=store, partitioning=PARTITIONING)
    table = sales.to_table(columns=["shop", "cents"])
    totals = table.group_by("shop").aggregate([("cents", "sum"), ("cents", "count")])
    return sorted(totals.to_pylist(), key=lambda row: row["shop"])


def main():
    try:
        boto3.client("s3").create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    store = open_store()
    rng = random.Random(411)

    for n in range(HOURS):
        hour_start = OPENING + timedelta(hours=n)
        table = till_export(hour_start, rng)
        append_hour(table, store)
        euros = pc.sum(table["cents"]).as_py() / 100
        print(f"{hour_start:%H:%M}  {table.num_rows} sales, {euros:.2f} EUR loaded")

    print("\ntakings of the day")
    for row in takings_by_shop(store):
        print(f"{row['shop']:10} {row['cents_count']:7} sales {row['cents_sum'] / 100:12.2f} EUR")


if __name__ == "__main__":
    main()
