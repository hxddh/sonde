"""Fleet report: mean speed by vehicle class over a year of wide telemetry files."""
import io
from concurrent.futures import ThreadPoolExecutor

import boto3
import numpy as np
import polars as pl
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
SENSORS = 40
ROWS = 12_000
s3 = boto3.client("s3")


def seed(month):
    rng = np.random.default_rng(month)
    columns = {"vehicle_class": rng.choice(["van", "truck", "bike"], ROWS)}
    columns["speed"] = rng.gamma(4.0, 12.0, ROWS)
    for n in range(SENSORS):
        columns[f"sensor_{n:02d}"] = rng.normal(size=ROWS)
    out = io.BytesIO()
    pl.DataFrame(columns).write_parquet(out, row_group_size=6_000)
    s3.put_object(
        Bucket=BUCKET, Key=f"q16/telemetry/month={month:02d}/data.parquet", Body=out.getvalue()
    )


def report():
    return (
        pl.scan_parquet(f"s3://{BUCKET}/q16/telemetry/**/*.parquet", hive_partitioning=True)
        .group_by("vehicle_class")
        .agg(pl.col("speed").mean().round(2).alias("mean_speed"), pl.len().alias("rows"))
        .sort("vehicle_class")
        .collect()
    )


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    with ThreadPoolExecutor(4) as pool:
        list(pool.map(seed, range(1, 13)))

    table = report()
    s3.put_object(Bucket=BUCKET, Key="q16/reports/2024.csv", Body=table.write_csv().encode())
    for row in table.iter_rows(named=True):
        print(row["vehicle_class"], row["mean_speed"], row["rows"])


if __name__ == "__main__":
    main()
