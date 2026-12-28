"""Bicycle shops: book the vans' transfers of stock from one branch to another.

Each branch has one object, stock/<branch>.json, with the pieces it holds and the ids of the day's bookings.
Tills book sales in the same objects during the day.
"""
import json
import random
import time
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"v05/{uuid.uuid4().hex[:8]}/"
BRANCHES = ["centre", "station", "north", "lakeside"]
ITEMS = ["tyre-28", "chain-9", "lamp-usb", "helmet-m"]
s3 = boto3.client("s3")


class NotEnough(Exception):
    pass


def stock_key(branch):
    return f"{BASE}stock/{branch}.json"


def book(branch, item, change, booking):
    """Add change (may be negative) to what the branch holds; the same booking counts once."""
    while True:
        answer = s3.get_object(Bucket=BUCKET, Key=stock_key(branch))
        stock = json.loads(answer["Body"].read())
        if booking in stock["bookings"]:
            return
        left = stock["pieces"].get(item, 0) + change
        if left < 0:
            raise NotEnough(f"{branch} has too few {item}")
        stock["pieces"][item] = left
        stock["bookings"].append(booking)
        try:
            s3.put_object(
                Bucket=BUCKET,
                Key=stock_key(branch),
                Body=json.dumps(stock),
                ContentType="application/json",
                IfMatch=answer["ETag"],
            )
            return
        except ClientError as err:
            if err.response["Error"]["Code"] not in ("PreconditionFailed", "ConditionalRequestConflict"):
                raise
            time.sleep(random.uniform(0.01, 0.08))


def transfer(slip):
    """Book one van slip; returns why not, or None."""
    try:
        book(slip["from"], slip["item"], -slip["count"], slip["id"])
        book(slip["to"], slip["item"], slip["count"], slip["id"])
    except NotEnough as err:
        return f"{slip['id']}: {err}"
    except s3.exceptions.NoSuchKey:
        return f"{slip['id']}: no such branch ({slip['from']} to {slip['to']})"
    return None


def opening_stock():
    rng = random.Random(28)
    for branch in BRANCHES:
        pieces = {item: rng.randrange(20, 60) for item in ITEMS}
        s3.put_object(
            Bucket=BUCKET,
            Key=stock_key(branch),
            Body=json.dumps({"pieces": pieces, "bookings": []}),
            ContentType="application/json",
        )


def van_slips():
    """The day's slips; the drivers still have the old harbour branch on their pads."""
    rng = random.Random(7)
    for n in range(30):
        source, target = rng.sample(BRANCHES, 2)
        if n % 9 == 4:
            target = "harbour"
        yield {
            "id": f"slip-{n:03}",
            "from": source,
            "to": target,
            "item": rng.choice(ITEMS),
            "count": rng.randrange(1, 12),
        }


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    opening_stock()
    with ThreadPoolExecutor(3) as pool:
        results = list(pool.map(transfer, van_slips()))
    refused = [reason for reason in results if reason]
    print(f"{len(results) - len(refused)} transfers booked, {len(refused)} refused")
    for reason in refused:
        print("  " + reason)


if __name__ == "__main__":
    main()
