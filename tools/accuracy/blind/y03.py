"""Weekly visitor figures of a swimming hall.

The turnstiles leave one CSV a month with the visitors of each day. The board wants them by
calendar week (Monday to Sunday), one small JSON a week, to lay the years side by side. The whole
span is worked out anew each time, as the turnstile company corrects older months now and then.
"""
import csv
import io
import json
import os
import random
import uuid
from collections import defaultdict
from datetime import date, timedelta

import boto3
from botocore.exceptions import ClientError

ENDPOINT = os.environ["AWS_ENDPOINT_URL"]
BUCKET = "demo-bucket"
ROOT = f"y03/{uuid.uuid4().hex[:8]}"
FIRST, LAST = date(2025, 1, 1), date(2026, 2, 1)

s3 = boto3.client("s3", endpoint_url=ENDPOINT)


def seed():
    rng = random.Random(31)
    months = defaultdict(list)
    day = FIRST
    while day <= LAST:
        base = 900 if day.weekday() >= 5 else 420
        months[f"{day:%Y-%m}"].append((day.isoformat(), base + rng.randrange(-80, 120)))
        day += timedelta(days=1)
    for month, rows in months.items():
        out = io.StringIO()
        writer = csv.writer(out)
        writer.writerow(["day", "visitors"])
        writer.writerows(rows)
        s3.put_object(Bucket=BUCKET, Key=f"{ROOT}/turnstiles/{month}.csv", Body=out.getvalue().encode())


def daily_counts():
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=f"{ROOT}/turnstiles/")
    for page in pages:
        for item in page.get("Contents", []):
            text = s3.get_object(Bucket=BUCKET, Key=item["Key"])["Body"].read().decode()
            for row in csv.DictReader(io.StringIO(text)):
                yield date.fromisoformat(row["day"]), int(row["visitors"])


def by_week():
    weeks = defaultdict(dict)
    for day, visitors in daily_counts():
        weeks[day.strftime("%Y-W%V")][day.isoformat()] = visitors
    return weeks


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError as err:
        if err.response["Error"]["Code"] not in ("BucketAlreadyOwnedByYou", "BucketAlreadyExists"):
            raise
    seed()
    weeks = by_week()
    for week, days in sorted(weeks.items()):
        report = {"week": week, "visitors": sum(days.values()), "days": days}
        s3.put_object(
            Bucket=BUCKET,
            Key=f"{ROOT}/weekly/{week}.json",
            Body=json.dumps(report).encode(),
            ContentType="application/json",
        )
    print(f"{len(weeks)} weekly reports, {min(weeks)} to {max(weeks)}")


if __name__ == "__main__":
    main()
