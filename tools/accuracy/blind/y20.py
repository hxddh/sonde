"""Shipping list of a flower wholesaler's cold store.

Orders come from the shop system, pallets from the packing line. A pallet is known by its SSCC,
the 18-digit number on its label. Before the lorries leave, this job joins the two and stores the
list the drivers' scanners check the labels against. Orders not packed yet have pallet 0.
"""
import io
import json
import os
import random
import uuid

import boto3
import pandas as pd
from botocore.exceptions import ClientError

ENDPOINT = os.environ["AWS_ENDPOINT_URL"]
BUCKET = "demo-bucket"
ROOT = f"y20/{uuid.uuid4().hex[:8]}"
FLOWERS = ["tulips", "ranunculus", "freesias", "roses", "anemones"]

s3 = boto3.client("s3", endpoint_url=ENDPOINT)


def put_json(name, rows):
    body = "\n".join(json.dumps(row) for row in rows).encode()
    s3.put_object(Bucket=BUCKET, Key=f"{ROOT}/{name}", Body=body, ContentType="application/x-ndjson")


def get_json(name):
    body = s3.get_object(Bucket=BUCKET, Key=f"{ROOT}/{name}")["Body"].read()
    return pd.DataFrame([json.loads(line) for line in body.splitlines()])


def seed():
    rng = random.Random(400)
    orders = [
        {
            "order": 70000 + n,
            "florist": f"F{rng.randrange(1, 90):03d}",
            "flowers": rng.choice(FLOWERS),
            "bunches": rng.randrange(10, 200, 10),
        }
        for n in range(120)
    ]
    packed = [order for order in orders if rng.random() < 0.9]
    pallets = [
        {"order": order["order"], "sscc": 340123450000000000 + rng.randrange(10**9), "dock": rng.randrange(1, 7)}
        for order in packed
    ]
    put_json("orders/2026-02-13.jsonl", orders)
    put_json("pallets/2026-02-13.jsonl", pallets)


def shipping_list(day):
    orders = get_json(f"orders/{day}.jsonl")
    pallets = get_json(f"pallets/{day}.jsonl")
    ship = orders.merge(pallets, on="order", how="left", validate="one_to_one")
    ship[["sscc", "dock"]] = ship[["sscc", "dock"]].fillna(0).astype("int64")
    return ship.sort_values(["dock", "florist", "order"])


def store(ship, day):
    out = io.BytesIO()
    ship.to_parquet(out, index=False)
    s3.put_object(Bucket=BUCKET, Key=f"{ROOT}/shipping/{day}.parquet", Body=out.getvalue())


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError as err:
        if err.response["Error"]["Code"] not in ("BucketAlreadyOwnedByYou", "BucketAlreadyExists"):
            raise
    seed()
    day = "2026-02-13"
    ship = shipping_list(day)
    store(ship, day)
    waiting = int((ship["sscc"] == 0).sum())
    print(f"{day}: {len(ship)} orders, {len(ship) - waiting} on pallets, {waiting} not packed yet")
    print(ship[ship["dock"] > 0].groupby("dock")["bunches"].sum().to_string())


if __name__ == "__main__":
    main()
