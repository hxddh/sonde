"""Reserve stock for incoming orders against the warehouse's stock sheet."""
import json
import time
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
STOCK = "warehouse/stock.json"
ATTEMPTS = 4
s3 = boto3.client("s3")

ORDERS = [
    ("A-1", "bolt-m6", 40),
    ("A-2", "bolt-m8", 25),
    ("A-3", "washer", 100),
    ("A-4", "bolt-m6", 10),
    ("A-5", "nut-m8", 60),
    ("A-6", "washer", 20),
]


def load():
    obj = s3.get_object(Bucket=BUCKET, Key=STOCK)
    return json.loads(obj["Body"].read()), obj["ETag"]


def pick_bin(sku):
    time.sleep(0.1)
    return f"{sku[0].upper()}{len(sku)}"


def reserve(order):
    number, sku, qty = order
    stock, etag = load()
    stock[sku]["free"] -= qty
    stock[sku]["reserved"][number] = {"qty": qty, "bin": pick_bin(sku)}
    body = json.dumps(stock).encode()
    for attempt in range(ATTEMPTS):
        try:
            s3.put_object(Bucket=BUCKET, Key=STOCK, Body=body, IfMatch=etag)
            return number
        except ClientError as exc:
            if exc.response["Error"]["Code"] != "PreconditionFailed":
                raise
            time.sleep(0.1 * 2 ** attempt)


def main():
    sheet = {
        sku: {"free": 500, "reserved": {}} for sku in ("bolt-m6", "bolt-m8", "nut-m8", "washer")
    }
    s3.put_object(Bucket=BUCKET, Key=STOCK, Body=json.dumps(sheet).encode())
    with ThreadPoolExecutor(max_workers=3) as pool:
        handled = list(pool.map(reserve, ORDERS))
    print(f"{len(handled)} orders reserved")
    stock, _ = load()
    for sku, row in stock.items():
        print(f"  {sku:8} free {row['free']}")


if __name__ == "__main__":
    main()
