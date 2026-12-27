"""Bakery chain: work out the energy use per shop from the ovens' monthly sensor tables."""
import io
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
import numpy as np
import pandas as pd
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"t09/{uuid.uuid4().hex[:8]}/ovens/"
MONTHS = ["2024-01", "2024-02", "2024-03", "2024-04"]
SHOPS = ["market", "station", "north", "riverside", "mall"]
SENSORS = 36
ROWS = 12_000
s3 = boto3.client("s3")


def make_month(month):
    """The table the oven supplier delivers each month: one row per oven and five minutes."""
    rng = np.random.default_rng(int(month[-2:]))
    table = pd.DataFrame({
        "shop": rng.choice(SHOPS, ROWS),
        "oven": rng.integers(1, 5, ROWS),
        "minute": np.arange(ROWS) * 5,
        "kwh": rng.gamma(2.0, 0.6, ROWS).round(3),
    })
    probes = pd.DataFrame(
        rng.normal(210, 12, (ROWS, SENSORS)).astype("float32"),
        columns=[f"probe_{n:02d}" for n in range(SENSORS)],
    )
    body = io.BytesIO()
    pd.concat([table, probes], axis=1).to_parquet(body, index=False)
    s3.put_object(Bucket=BUCKET, Key=f"{BASE}{month}.parquet", Body=body.getvalue())


def energy(month):
    """kWh per shop in one month."""
    response = s3.get_object(Bucket=BUCKET, Key=f"{BASE}{month}.parquet")
    table = pd.read_parquet(io.BytesIO(response["Body"].read()))
    return table.groupby("shop")["kwh"].sum().rename(month)


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    for month in MONTHS:
        make_month(month)

    with ThreadPoolExecutor(4) as pool:
        report = pd.concat(pool.map(energy, MONTHS), axis=1)
    report["total"] = report.sum(axis=1)
    print(report.round(0).astype(int).to_string())
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{BASE}reports/energy.csv",
        Body=report.to_csv(),
        ContentType="text/csv",
    )


if __name__ == "__main__":
    main()
