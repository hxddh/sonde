"""Restaurant: book the delivery notes that suppliers drop into the inbox.

Each note is a small CSV file with a name of its own. It is booked as JSON under the same name; notes that cannot
be read are named at the end, so that the kitchen can have a look at them. Afterwards the inbox is cleared.
"""
import csv
import io
import json
import os
import random
import uuid

import boto3
import s3fs
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"x14/{uuid.uuid4().hex[:8]}"
INBOX = f"{BUCKET}/{BASE}/inbox"
BOOKED = f"{BUCKET}/{BASE}/booked"
GOODS = {"flour": "kg", "butter": "kg", "lemons": "pcs", "trout": "pcs", "cream": "l", "thyme": "bunch"}
s3 = boto3.client("s3")


def deliveries():
    """This morning's notes, as different as the suppliers' programs."""
    rng = random.Random(9)
    for number in range(1, 33):
        rows = [
            [article, f"{rng.uniform(1, 30):.1f}", GOODS[article], f"{rng.uniform(2, 90):.2f}"]
            for article in rng.sample(sorted(GOODS), rng.randrange(2, 6))
        ]
        if number % 9 == 0:
            rows[-1][1] = "1,5"
        if number % 13 == 0:
            rows[0].pop()
        text = io.StringIO()
        csv.writer(text).writerows([["article", "amount", "unit", "price"], *rows])
        s3.put_object(
            Bucket=BUCKET,
            Key=f"{BASE}/inbox/{rng.choice(['mill', 'dairy', 'market'])}-{number:04}.csv",
            Body=text.getvalue(),
        )


def parse(content):
    rows = []
    for row in csv.DictReader(io.StringIO(content.decode())):
        rows.append({
            "article": row["article"],
            "amount": float(row["amount"]),
            "unit": row["unit"],
            "price": float(row["price"]),
        })
    return rows


def book(fs, path):
    name = path.rpartition("/")[2].removesuffix(".csv")
    rows = parse(fs.cat_file(path))
    note = {"note": name, "rows": rows, "total": round(sum(row["price"] for row in rows), 2)}
    fs.pipe_file(f"{BOOKED}/{name}.json", json.dumps(note).encode())
    return note["total"]


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    deliveries()

    fs = s3fs.S3FileSystem(client_kwargs={"endpoint_url": os.environ["AWS_ENDPOINT_URL"]})
    notes = fs.ls(INBOX, detail=False)
    total, unreadable = 0.0, []
    for path in notes:
        try:
            total += book(fs, path)
        except (ValueError, TypeError, KeyError) as error:
            unreadable.append(f"{path.rpartition('/')[2]} ({error})")
    if notes:
        fs.rm(notes)

    print(f"{len(notes) - len(unreadable)} delivery notes booked, {total:.2f} in all")
    for line in unreadable:
        print("please look at", line)


if __name__ == "__main__":
    main()
