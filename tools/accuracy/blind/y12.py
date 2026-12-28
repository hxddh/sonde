"""Join the day files of the harbour ferries into one file a month.

Each ferry's logger stores a Parquet file a day. The environment office is sent the month as one
file, with everything the loggers have measured, sorted by ferry and time.
"""
import os
import random
import uuid
from datetime import datetime, timedelta

import boto3
import pyarrow as pa
import pyarrow.dataset as ds
import pyarrow.parquet as pq
from botocore.exceptions import ClientError
from pyarrow import fs

ENDPOINT = os.environ["AWS_ENDPOINT_URL"]
BUCKET = "demo-bucket"
ROOT = f"{BUCKET}/y12/{uuid.uuid4().hex[:8]}"
FERRIES = ["Eider", "Gannet", "Tern"]
# On this day the loggers got a new version, with a sensor for nitrogen oxides in the funnel.
NOX_SINCE = datetime(2026, 4, 9)


def open_store():
    scheme, host = ENDPOINT.split("://")
    return fs.S3FileSystem(endpoint_override=host, scheme=scheme)


def log_day(store, ferry, day, rng):
    times = [day + timedelta(minutes=10 * n) for n in range(6 * 24)]
    columns = {
        "ferry": pa.array([ferry] * len(times)),
        "at": pa.array(times, pa.timestamp("s")),
        "knots": pa.array([round(rng.uniform(0, 14), 1) for _ in times]),
        "diesel_l": pa.array([round(rng.uniform(2, 60), 1) for _ in times]),
    }
    if day >= NOX_SINCE:
        columns["nox_g"] = pa.array([round(rng.uniform(5, 420), 1) for _ in times])
    pq.write_table(pa.table(columns), f"{ROOT}/days/{day:%Y-%m-%d}/{ferry}.parquet", filesystem=store)


def join_month(store, month):
    """Write the month's file and return the table in it."""
    selector = fs.FileSelector(f"{ROOT}/days", recursive=True)
    files = [
        info.path
        for info in store.get_file_info(selector)
        if info.is_file and info.path.split("/")[-2].startswith(month)
    ]
    table = ds.dataset(sorted(files), filesystem=store, format="parquet").to_table()
    table = table.sort_by([("ferry", "ascending"), ("at", "ascending")])
    pq.write_table(table, f"{ROOT}/months/{month}.parquet", filesystem=store, compression="zstd")
    return len(files), table


def main():
    try:
        boto3.client("s3", endpoint_url=ENDPOINT).create_bucket(Bucket=BUCKET)
    except ClientError as err:
        if err.response["Error"]["Code"] not in ("BucketAlreadyOwnedByYou", "BucketAlreadyExists"):
            raise
    store = open_store()
    rng = random.Random(60)
    for n in range(14):
        for ferry in FERRIES:
            log_day(store, ferry, datetime(2026, 4, 1) + timedelta(days=n), rng)
    count, table = join_month(store, "2026-04")
    print(f"2026-04: {count} day files, {table.num_rows} rows")
    print("diesel, litres:", round(sum(table["diesel_l"].to_pylist())))


if __name__ == "__main__":
    main()
