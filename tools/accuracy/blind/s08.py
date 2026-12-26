"""Retention: drop the preview images of days that are past the retention period."""
import random
from concurrent.futures import ThreadPoolExecutor
from datetime import date, timedelta

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
ROOT = "s08/previews/"
KEEP_DAYS = 2

s3 = boto3.resource("s3")
bucket = s3.Bucket(BUCKET)


def seed(today, days=5, per_day=45):
    def put(item):
        day, n = item
        body = random.Random(n).randbytes(900)
        bucket.put_object(Key=f"{ROOT}{day}/{n:05d}.webp", Body=body, ContentType="image/webp")

    items = [(today - timedelta(days=d), n) for d in range(days) for n in range(per_day)]
    with ThreadPoolExecutor(10) as pool:
        list(pool.map(put, items))


def stored_days():
    pages = s3.meta.client.get_paginator("list_objects_v2").paginate(
        Bucket=BUCKET, Prefix=ROOT, Delimiter="/"
    )
    for page in pages:
        for folder in page.get("CommonPrefixes", []):
            yield date.fromisoformat(folder["Prefix"].removeprefix(ROOT).rstrip("/"))


def expire(today):
    oldest_kept = today - timedelta(days=KEEP_DAYS - 1)
    removed = 0
    for day in stored_days():
        if day >= oldest_kept:
            continue
        freed = 0
        for preview in bucket.objects.filter(Prefix=f"{ROOT}{day}/"):
            freed += preview.size
            preview.delete()
            removed += 1
        print(f"{day}: freed {freed / 1024:.0f} KB")
    return removed


def main():
    try:
        bucket.create()
    except ClientError:
        pass
    today = date.today()
    seed(today)
    print("removed", expire(today), "previews")


if __name__ == "__main__":
    main()
