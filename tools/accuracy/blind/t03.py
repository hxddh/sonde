"""Joinery workshop: the office's quotes, numbered in one series and kept as one file each."""
import json
import uuid
from datetime import date

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"t03/{uuid.uuid4().hex[:8]}/quotes/2024/"
s3 = boto3.client("s3")

PRICES = {"door": 480, "window": 390, "stair": 5200, "shelf": 130, "table": 940}


def quote_key(number):
    return f"{BASE}Q-{number:04d}.json"


def next_number():
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=BASE)
    return sum(page["KeyCount"] for page in pages) + 1


def create(customer, items):
    """Price the items, store the quote and return its number."""
    number = next_number()
    lines = [{"item": i, "count": n, "price": PRICES[i] * n} for i, n in items.items()]
    quote = {
        "number": number,
        "customer": customer,
        "date": date(2024, 6, 3).isoformat(),
        "lines": lines,
        "total": sum(line["price"] for line in lines),
    }
    s3.put_object(
        Bucket=BUCKET,
        Key=quote_key(number),
        Body=json.dumps(quote, indent=1),
        ContentType="application/json",
    )
    return number


def withdraw(number):
    """The customer said no before the quote was sent: it is not kept."""
    s3.delete_object(Bucket=BUCKET, Key=quote_key(number))


def book():
    """All open quotes, by number."""
    quotes = []
    for page in s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=BASE):
        for obj in page.get("Contents", []):
            body = s3.get_object(Bucket=BUCKET, Key=obj["Key"])["Body"].read()
            quotes.append(json.loads(body))
    return quotes


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    create("Abel", {"door": 2})
    create("Brandt", {"window": 6, "door": 1})
    cole = create("Cole", {"stair": 1})
    create("Duarte", {"shelf": 9})
    create("Egger", {"table": 1, "shelf": 2})
    withdraw(cole)
    create("Fynn", {"door": 4})
    create("Gallo", {"window": 2})

    quotes = book()
    for quote in quotes:
        print(f"Q-{quote['number']:04d} {quote['customer']:8} {quote['total']:6}")
    print("open quotes worth", sum(q["total"] for q in quotes))


if __name__ == "__main__":
    main()
