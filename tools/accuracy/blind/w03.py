"""Hourly average power per turbine for one closed day of wind-farm telemetry.

Each telemetry file has a few dozen signals; the report needs three of them.
"""
import io
import os
from urllib.parse import urlparse

import boto3
import duckdb
import numpy as np
import pyarrow as pa
import pyarrow.parquet as pq

BUCKET = "demo-bucket"
DAY = "2025-02-11"
SITES = ("north", "ridge", "shore")
SIGNALS = 36
ROWS = 60_000


def upload_telemetry(s3):
    for n, site in enumerate(SITES):
        rng = np.random.default_rng(n)
        start = np.datetime64(f"{DAY}T00:00:00", "ms")
        columns = {
            "ts": start + (np.arange(ROWS) * 1440).astype("timedelta64[ms]"),
            "turbine": pa.array([f"{site}-{i % 12:02d}" for i in range(ROWS)]),
            "power_kw": rng.gamma(4.0, 300.0, ROWS),
        }
        for i in range(SIGNALS):
            columns[f"signal_{i:02d}"] = rng.normal(size=ROWS)
        buf = io.BytesIO()
        pq.write_table(pa.table(columns), buf, row_group_size=20_000)
        s3.put_object(Bucket=BUCKET, Key=f"w03/telemetry/{DAY}/{site}.parquet", Body=buf.getvalue())


def connect():
    endpoint = urlparse(os.environ["AWS_ENDPOINT_URL"])
    con = duckdb.connect()
    con.execute("INSTALL httpfs")
    con.execute("LOAD httpfs")
    con.execute(
        f"""
        CREATE SECRET lake (
            TYPE s3,
            KEY_ID '{os.environ["AWS_ACCESS_KEY_ID"]}',
            SECRET '{os.environ["AWS_SECRET_ACCESS_KEY"]}',
            REGION '{os.environ["AWS_DEFAULT_REGION"]}',
            ENDPOINT '{endpoint.netloc}',
            URL_STYLE 'path',
            USE_SSL {str(endpoint.scheme == "https").lower()}
        )
        """
    )
    return con


def main():
    s3 = boto3.client("s3", endpoint_url=os.environ["AWS_ENDPOINT_URL"])
    try:
        s3.create_bucket(Bucket=BUCKET)
    except s3.exceptions.ClientError:
        pass
    upload_telemetry(s3)

    con = connect()
    files = [f"s3://{BUCKET}/w03/telemetry/{DAY}/{site}.parquet" for site in SITES]
    report = f"s3://{BUCKET}/w03/reports/hourly_power_{DAY}.parquet"
    con.execute(
        f"""
        COPY (
            SELECT turbine,
                   date_trunc('hour', ts) AS hour,
                   round(avg(power_kw), 3) AS avg_kw,
                   count(*) AS samples
            FROM read_parquet({files})
            GROUP BY ALL
            ORDER BY turbine, hour
        ) TO '{report}' (FORMAT parquet, COMPRESSION zstd)
        """
    )
    rows, samples = con.execute(f"SELECT count(*), sum(samples) FROM '{report}'").fetchone()
    print(f"{report}: {rows} rows from {samples} samples")


if __name__ == "__main__":
    main()
