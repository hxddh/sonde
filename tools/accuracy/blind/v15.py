"""Street market: cash up the tills of the stalls at the end of the day.

A till numbers its receipts from 1 and stores each as receipts/<till>/<number>.json. Voiding a receipt at the
till takes it out again.
"""
import csv
import io
import itertools
import json
import random
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"v15/{uuid.uuid4().hex[:8]}/"
TILLS = ["bread", "cheese", "fish", "flowers", "honey", "spices"]
s3 = boto3.client("s3")


def receipt_key(till, number):
    return f"{BASE}receipts/{till}/{number:05}.json"


def market_day(till):
    """What one till does between eight and two."""
    rng = random.Random(f"{till} 2090")
    for number in range(1, rng.randrange(28, 45)):
        lines = [round(rng.uniform(1.5, 24), 2) for _ in range(rng.randrange(1, 5))]
        s3.put_object(
            Bucket=BUCKET,
            Key=receipt_key(till, number),
            Body=json.dumps({
                "till": till,
                "number": number,
                "lines": lines,
                "total": round(sum(lines), 2),
                "paid": rng.choice(["cash", "card"]),
            }),
            ContentType="application/json",
        )
        if rng.random() < 0.04:
            s3.delete_object(Bucket=BUCKET, Key=receipt_key(till, number))


def receipts_of(till):
    """All receipts of this till, in order."""
    for number in itertools.count(1):
        try:
            answer = s3.get_object(Bucket=BUCKET, Key=receipt_key(till, number))
        except s3.exceptions.NoSuchKey:
            return
        yield json.loads(answer["Body"].read())


def cash_up(till):
    count, sums = 0, {"cash": 0.0, "card": 0.0}
    for receipt in receipts_of(till):
        count += 1
        sums[receipt["paid"]] += receipt["total"]
    return till, count, sums["cash"], sums["card"]


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    with ThreadPoolExecutor(len(TILLS)) as pool:
        list(pool.map(market_day, TILLS))
        rows = list(pool.map(cash_up, TILLS))

    sheet = io.StringIO()
    out = csv.writer(sheet)
    out.writerow(["till", "receipts", "cash", "card"])
    for till, count, cash, card in rows:
        out.writerow([till, count, f"{cash:.2f}", f"{card:.2f}"])
        print(f"{till:8} {count:3} receipts {cash:8.2f} cash {card:8.2f} card")
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{BASE}cash-up/2026-07-11.csv",
        Body=sheet.getvalue().encode(),
        ContentType="text/csv",
    )
    print(f"takings of the day: {sum(cash + card for _, _, cash, card in rows):.2f}")


if __name__ == "__main__":
    main()
