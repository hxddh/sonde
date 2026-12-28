"""Flush a greenhouse gateway's sensor readings to a Parquet dataset by day.

The gateway buffers readings and flushes the buffer every few hours; the
agronomists query the dataset with any Parquet reader.
"""
import datetime as dt
import os
from urllib.parse import urlparse

import boto3
import pyarrow as pa
import pyarrow.dataset as ds
from pyarrow import fs

BUCKET = "demo-bucket"
ROOT = f"{BUCKET}/w07/readings"
SCHEMA = pa.schema(
    [
        ("day", pa.string()),
        ("ts", pa.timestamp("s")),
        ("bed", pa.int32()),
        ("temp_c", pa.float64()),
        ("humidity", pa.float64()),
    ]
)


def filesystem():
    endpoint = urlparse(os.environ["AWS_ENDPOINT_URL"])
    return fs.S3FileSystem(
        access_key=os.environ["AWS_ACCESS_KEY_ID"],
        secret_key=os.environ["AWS_SECRET_ACCESS_KEY"],
        region=os.environ["AWS_DEFAULT_REGION"],
        endpoint_override=endpoint.netloc,
        scheme=endpoint.scheme,
    )


def readings(start, hours):
    """One reading per bed and minute."""
    rows = []
    for minute in range(hours * 60):
        ts = start + dt.timedelta(minutes=minute)
        for bed in range(8):
            rows.append(
                {
                    "day": ts.date().isoformat(),
                    "ts": ts,
                    "bed": bed,
                    "temp_c": 18 + bed * 0.3 + (minute % 90) / 30,
                    "humidity": 60 + (minute * 7 + bed) % 20,
                }
            )
    return rows


def flush(buffer, s3):
    ds.write_dataset(
        pa.Table.from_pylist(buffer, schema=SCHEMA),
        ROOT,
        filesystem=s3,
        format="parquet",
        partitioning=ds.partitioning(pa.schema([("day", pa.string())]), flavor="hive"),
        existing_data_behavior="overwrite_or_ignore",
    )


def main():
    client = boto3.client("s3", endpoint_url=os.environ["AWS_ENDPOINT_URL"])
    try:
        client.create_bucket(Bucket=BUCKET)
    except client.exceptions.ClientError:
        pass

    s3 = filesystem()
    clock = dt.datetime(2025, 5, 20, 0, 0)
    for _ in range(8):
        buffer = readings(clock, hours=6)
        flush(buffer, s3)
        clock += dt.timedelta(hours=6)
        print(f"flushed {len(buffer)} readings up to {clock:%Y-%m-%d %H:%M}")


if __name__ == "__main__":
    main()
