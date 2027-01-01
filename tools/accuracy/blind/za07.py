"""Add the day's purchases to the loyalty points ledger."""
import json

import boto3
from botocore.exceptions import ClientError

PRIMARY = "demo-bucket"
REPLICA = "demo-bucket-replica"
LEDGER = "loyalty/points.json"
s3 = boto3.client("s3")

PURCHASES = [
    ("m-1001", 42.10),
    ("m-1002", 9.99),
    ("m-1001", 15.00),
    ("m-1007", 230.45),
]


def seed():
    s3.create_bucket(Bucket=REPLICA)
    opening = {"m-1001": 1840, "m-1002": 310, "m-1003": 9975, "m-1007": 20, "m-1012": 660}
    s3.put_object(Bucket=PRIMARY, Key=LEDGER, Body=json.dumps(opening).encode())
    s3.put_object(
        Bucket=PRIMARY,
        Key="loyalty/purchases/2026-10-14.json",
        Body=json.dumps(PURCHASES).encode(),
    )


def load_ledger():
    try:
        obj = s3.get_object(Bucket=REPLICA, Key=LEDGER)
        return json.loads(obj["Body"].read())
    except ClientError:
        return {}


def save_ledger(points):
    s3.put_object(
        Bucket=PRIMARY,
        Key=LEDGER,
        Body=json.dumps(points, sort_keys=True).encode(),
        ContentType="application/json",
    )


def main():
    seed()
    obj = s3.get_object(Bucket=PRIMARY, Key="loyalty/purchases/2026-10-14.json")
    purchases = json.loads(obj["Body"].read())
    points = load_ledger()
    for member, amount in purchases:
        points[member] = points.get(member, 0) + int(amount)
    save_ledger(points)
    print(f"{len(purchases)} purchases booked, {len(points)} members in the ledger")


if __name__ == "__main__":
    main()
