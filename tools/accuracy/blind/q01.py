"""Order revenue: one figure a day, then one for the month so far."""
import json
import random
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
ROOT = "q01/orders/2024-05"
DAYS = ["01", "02", "03"]
s3 = boto3.client("s3")


def seed(slot):
    day, hour = slot
    rng = random.Random(f"{day}{hour}")
    row = {"orders": rng.randint(5, 40), "revenue": rng.randint(200, 4000)}
    s3.put_object(Bucket=BUCKET, Key=f"{ROOT}/{day}/{hour:02d}.json", Body=json.dumps(row))


def read(key):
    return json.loads(s3.get_object(Bucket=BUCKET, Key=key)["Body"].read())


def total(prefix, pool):
    keys = []
    for page in s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=prefix):
        keys += [o["Key"] for o in page.get("Contents", []) if o["Key"].endswith(".json")]
    rows = list(pool.map(read, keys))
    return {
        "orders": sum(r["orders"] for r in rows),
        "revenue": sum(r["revenue"] for r in rows),
    }


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    with ThreadPoolExecutor(8) as pool:
        list(pool.map(seed, [(d, h) for d in DAYS for h in range(24)]))

        for day in DAYS:
            figures = total(f"{ROOT}/{day}/", pool)
            s3.put_object(
                Bucket=BUCKET,
                Key=f"{ROOT}/{day}/day.json",
                Body=json.dumps(figures),
                ContentType="application/json",
            )
            print(day, figures["orders"], figures["revenue"])

        month = total(f"{ROOT}/", pool)
    s3.put_object(Bucket=BUCKET, Key="q01/reports/2024-05.json", Body=json.dumps(month))
    print("month to date", month["orders"], month["revenue"])


if __name__ == "__main__":
    main()
