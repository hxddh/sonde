"""Stock levels: three order workers take units off shared product records."""
import json
import random
import time
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
SKUS = [f"sku-{n}" for n in range(4)]
s3 = boto3.client("s3")


def stock_key(sku):
    return f"q02/stock/{sku}.json"


def take(order):
    key = stock_key(order["sku"])
    while True:
        got = s3.get_object(Bucket=BUCKET, Key=key)
        record = json.loads(got["Body"].read())
        if order["id"] in record["orders"]:
            return record["units"]
        record["units"] -= order["units"]
        record["orders"].append(order["id"])
        try:
            s3.put_object(
                Bucket=BUCKET, Key=key, Body=json.dumps(record), IfMatch=got["ETag"]
            )
            return record["units"]
        except ClientError as err:
            if err.response["ResponseMetadata"]["HTTPStatusCode"] not in (409, 412):
                raise
            time.sleep(random.uniform(0.01, 0.08))


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    for sku in SKUS:
        s3.put_object(
            Bucket=BUCKET, Key=stock_key(sku), Body=json.dumps({"units": 500, "orders": []})
        )

    rng = random.Random(7)
    orders = [
        {"id": f"o-{n:04d}", "sku": rng.choice(SKUS), "units": rng.randint(1, 5)}
        for n in range(48)
    ]
    with ThreadPoolExecutor(3) as pool:
        list(pool.map(take, orders))

    left = {}
    for sku in SKUS:
        left[sku] = json.loads(
            s3.get_object(Bucket=BUCKET, Key=stock_key(sku))["Body"].read()
        )["units"]
    print("sold", sum(o["units"] for o in orders), "left", left)


if __name__ == "__main__":
    main()
