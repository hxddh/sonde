"""Supplier prices: take each supplier's price list from the inbox and publish it to the shop.

A supplier always sends its complete list, as inbox/<supplier>.csv.
"""
import csv
import io
import json
import threading
import time
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"s09/{uuid.uuid4().hex[:8]}/"
INBOX = BASE + "inbox/"
SHOP = BASE + "shop/"
SUPPLIERS = ["alder", "birch", "cedar", "maple"]
s3 = boto3.client("s3")


def send(supplier, issue):
    out = io.StringIO()
    writer = csv.writer(out)
    writer.writerow(["sku", "price", "issue"])
    for n in range(200):
        writer.writerow([f"{supplier}-{n:04d}", round(3 + n * 0.17 + issue, 2), issue])
    s3.put_object(Bucket=BUCKET, Key=f"{INBOX}{supplier}.csv", Body=out.getvalue())


def supplier_day(supplier, moments):
    start = time.monotonic()
    for issue, moment in enumerate(moments, 1):
        time.sleep(max(0, start + moment - time.monotonic()))
        send(supplier, issue)


def check(rows):
    """Look every article up in the product register."""
    time.sleep(0.6)
    return [r for r in rows if float(r["price"]) > 0]


def take(key):
    supplier = key.removeprefix(INBOX).removesuffix(".csv")
    text = s3.get_object(Bucket=BUCKET, Key=key)["Body"].read().decode()
    rows = check(list(csv.DictReader(io.StringIO(text))))
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{SHOP}{supplier}.json",
        Body=json.dumps(rows),
        ContentType="application/json",
    )
    s3.delete_object(Bucket=BUCKET, Key=key)
    return supplier


def run_inbox(pool):
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=INBOX)
    return list(pool.map(take, [o["Key"] for page in pages for o in page.get("Contents", [])]))


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    plans = {"alder": [0], "birch": [0, 0.8], "cedar": [0, 2.6], "maple": [0, 0.7]}
    threads = [threading.Thread(target=supplier_day, args=p) for p in plans.items()]
    for t in threads:
        t.start()
    with ThreadPoolExecutor(4) as pool:
        for _ in range(4):
            time.sleep(0.4)
            run_inbox(pool)
        for t in threads:
            t.join()
        run_inbox(pool)
    for supplier in SUPPLIERS:
        rows = json.loads(s3.get_object(Bucket=BUCKET, Key=f"{SHOP}{supplier}.json")["Body"].read())
        print(supplier, "issue", rows[0]["issue"], "with", len(rows), "prices")


if __name__ == "__main__":
    main()
