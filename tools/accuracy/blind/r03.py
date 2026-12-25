"""Nightly close: add the day's payments to the running balance of every account."""
import json
import random
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BALANCES = "r03/ledger/balances.json"
DAYS = [f"2024-06-{d:02d}" for d in range(1, 9)]
s3 = boto3.client("s3")


def seed(job):
    day, till = job
    rng = random.Random(f"{day}{till}")
    payments = [
        {"account": f"acc-{rng.randint(1, 40):03d}", "cents": rng.randint(-5000, 9000)}
        for _ in range(60)
    ]
    s3.put_object(
        Bucket=BUCKET, Key=f"r03/payments/{day}/till-{till:02d}.json", Body=json.dumps(payments)
    )


def load_balances():
    try:
        body = s3.get_object(Bucket=BUCKET, Key=BALANCES)["Body"].read()
        return json.loads(body)
    except ClientError:
        return {"closed": [], "accounts": {}}


def read_payments(key):
    return json.loads(s3.get_object(Bucket=BUCKET, Key=key)["Body"].read())


def close_day(day, pool):
    ledger = load_balances()
    if day in ledger["closed"]:
        return ledger
    keys = []
    for page in s3.get_paginator("list_objects_v2").paginate(
        Bucket=BUCKET, Prefix=f"r03/payments/{day}/"
    ):
        keys += [o["Key"] for o in page.get("Contents", [])]

    accounts = defaultdict(int, ledger["accounts"])
    for payments in pool.map(read_payments, keys):
        for p in payments:
            accounts[p["account"]] += p["cents"]

    ledger = {"closed": ledger["closed"] + [day], "accounts": dict(accounts)}
    s3.put_object(Bucket=BUCKET, Key=BALANCES, Body=json.dumps(ledger, sort_keys=True))
    return ledger


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    with ThreadPoolExecutor(8) as pool:
        list(pool.map(seed, [(day, till) for day in DAYS for till in range(10)]))
        for day in DAYS:
            ledger = close_day(day, pool)
    total = sum(ledger["accounts"].values())
    print(f"{len(ledger['closed'])} days closed, {len(ledger['accounts'])} accounts, "
          f"{total / 100:.2f} in all")


if __name__ == "__main__":
    main()
