"""Write each shop its own weekly sales sheet out of the chain's sales lines."""
import os

import boto3
import numpy as np
import polars as pl

BUCKET = "demo-bucket"
LINES = f"s3://{BUCKET}/w08/lines/*.parquet"
SHOPS = [f"shop-{n:02d}" for n in range(24)]
DAYS = 7
OPTIONS = {
    "aws_endpoint_url": os.environ["AWS_ENDPOINT_URL"],
    "aws_access_key_id": os.environ["AWS_ACCESS_KEY_ID"],
    "aws_secret_access_key": os.environ["AWS_SECRET_ACCESS_KEY"],
    "aws_region": os.environ["AWS_DEFAULT_REGION"],
    "aws_allow_http": "true",
}


def seed():
    """The tills' exports: one file a day with the lines of all the shops."""
    s3 = boto3.client("s3", endpoint_url=os.environ["AWS_ENDPOINT_URL"])
    try:
        s3.create_bucket(Bucket=BUCKET)
    except s3.exceptions.ClientError:
        pass
    size = 40_000
    for day in range(DAYS):
        rng = np.random.default_rng(day)
        pl.DataFrame(
            {
                "shop": rng.choice(SHOPS, size),
                "day": np.full(size, day + 1),
                "article": rng.integers(1, 5000, size),
                "quantity": rng.integers(1, 6, size),
                "price": rng.uniform(0.5, 90.0, size).round(2),
            }
        ).write_parquet(f"s3://{BUCKET}/w08/lines/2025-06-0{day + 1}.parquet", storage_options=OPTIONS)


def weekly_sheet(shop):
    return (
        pl.scan_parquet(LINES, storage_options=OPTIONS)
        .filter(pl.col("shop") == shop)
        .with_columns(revenue=pl.col("quantity") * pl.col("price"))
        .group_by("article")
        .agg(pl.col("quantity").sum(), pl.col("revenue").sum().round(2))
        .sort("revenue", descending=True)
        .collect()
    )


def main():
    seed()
    for shop in SHOPS:
        sheet = weekly_sheet(shop)
        sheet.write_parquet(
            f"s3://{BUCKET}/w08/sheets/2025-W23/{shop}.parquet", storage_options=OPTIONS
        )
        print(f"{shop}: {sheet.height} articles, {sheet['revenue'].sum():.2f} revenue")


if __name__ == "__main__":
    main()
