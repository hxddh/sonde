"""Load the day's sales of each region into one Iceberg table.

Every region has its own loader, started at the same time; a loader can be
started again for a day it has already loaded.
"""
import datetime as dt
import os
import random
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor

import boto3
import pyarrow as pa
from pyiceberg.catalog.sql import SqlCatalog
from pyiceberg.exceptions import CommitFailedException, ValidationException
from pyiceberg.expressions import And, EqualTo
from pyiceberg.partitioning import PartitionField, PartitionSpec
from pyiceberg.schema import Schema
from pyiceberg.transforms import IdentityTransform
from pyiceberg.types import DateType, DoubleType, LongType, NestedField, StringType

BUCKET = "demo-bucket"
DAY = dt.date(2025, 4, 2)
REGIONS = ["emea", "apac", "amer"]
SCHEMA = Schema(
    NestedField(1, "region", StringType(), required=False),
    NestedField(2, "day", DateType(), required=False),
    NestedField(3, "order_id", LongType(), required=False),
    NestedField(4, "total", DoubleType(), required=False),
)
SPEC = PartitionSpec(
    PartitionField(source_id=1, field_id=1000, transform=IdentityTransform(), name="region")
)


def open_catalog(folder):
    return SqlCatalog(
        "shop",
        **{
            "uri": f"sqlite:///{folder}/catalog.db",
            "warehouse": f"s3://{BUCKET}/w05/warehouse",
            "s3.endpoint": os.environ["AWS_ENDPOINT_URL"],
            "s3.access-key-id": os.environ["AWS_ACCESS_KEY_ID"],
            "s3.secret-access-key": os.environ["AWS_SECRET_ACCESS_KEY"],
            "s3.region": os.environ["AWS_DEFAULT_REGION"],
        },
    )


def sales(region):
    n = 500
    base = REGIONS.index(region) * 100_000
    return pa.table(
        {
            "region": pa.array([region] * n),
            "day": pa.array([DAY] * n, pa.date32()),
            "order_id": pa.array(range(base, base + n), pa.int64()),
            "total": pa.array([round(5 + (i * 3.7) % 200, 2) for i in range(n)]),
        }
    )


def load_region(folder, region):
    rows = sales(region)
    mine = And(EqualTo("region", region), EqualTo("day", DAY.isoformat()))
    for attempt in range(8):
        table = open_catalog(folder).load_table("retail.sales")
        try:
            table.overwrite(rows, overwrite_filter=mine)
            return rows.num_rows
        except (CommitFailedException, ValidationException):
            time.sleep(random.uniform(0.05, 0.2) * (attempt + 1))
    raise RuntimeError(f"{region}: table too busy, nothing loaded")


def main():
    s3 = boto3.client("s3", endpoint_url=os.environ["AWS_ENDPOINT_URL"])
    try:
        s3.create_bucket(Bucket=BUCKET)
    except s3.exceptions.ClientError:
        pass
    with tempfile.TemporaryDirectory() as folder:
        catalog = open_catalog(folder)
        catalog.create_namespace("retail")
        catalog.create_table("retail.sales", schema=SCHEMA, partition_spec=SPEC)
        with ThreadPoolExecutor(max_workers=len(REGIONS)) as pool:
            for region, n in zip(REGIONS, pool.map(lambda r: load_region(folder, r), REGIONS)):
                print(f"{region}: {n} orders")
        load_region(folder, "apac")
        print("table holds", catalog.load_table("retail.sales").scan().to_arrow().num_rows)


if __name__ == "__main__":
    main()
