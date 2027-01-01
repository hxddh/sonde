"""Publish the shop's price list each morning for the tills to pick up."""
import datetime as dt
import json

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
CURRENT = "pricelist/current.json"
s3 = boto3.client("s3")

BASE = {"espresso": 2.40, "filter": 2.10, "croissant": 1.90, "bagel": 3.20}


def price_list(day):
    uplift = 1 + 0.02 * (day.day - 12)
    return {
        "valid_from": day.isoformat(),
        "prices": {item: round(price * uplift, 2) for item, price in BASE.items()},
    }


def put_once(key, document):
    try:
        s3.put_object(
            Bucket=BUCKET,
            Key=key,
            Body=json.dumps(document, sort_keys=True).encode(),
            ContentType="application/json",
            IfNoneMatch="*",
        )
        return True
    except ClientError as exc:
        if exc.response["Error"]["Code"] == "PreconditionFailed":
            return False
        raise


def publish(day):
    document = price_list(day)
    put_once(f"pricelist/history/{day.isoformat()}.json", document)
    if put_once(CURRENT, document):
        print(f"{day}: price list published")
    else:
        print(f"{day}: price list already published")


def till_price(item):
    obj = s3.get_object(Bucket=BUCKET, Key=CURRENT)
    return json.loads(obj["Body"].read())["prices"][item]


def main():
    first = dt.date(2026, 10, 12)
    for offset in range(4):
        publish(first + dt.timedelta(days=offset))
        print(f"  espresso at the till: {till_price('espresso'):.2f}")


if __name__ == "__main__":
    main()
