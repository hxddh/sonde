"""Remove data exports that are past their retention date."""
import random
from concurrent.futures import ThreadPoolExecutor
from datetime import date

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
ROOT = "r11/exports/"
KEEP_FROM = date(2024, 3, 1)
BATCH = 150
s3 = boto3.client("s3")


def seed():
    jobs = [("2024-01-31", n) for n in range(320)]
    jobs += [("2024-02-29", n) for n in range(60)]
    jobs += [("2024-03-31", n) for n in range(40)]

    def put(job):
        day, n = job
        body = random.Random(n).randbytes(300)
        s3.put_object(Bucket=BUCKET, Key=f"{ROOT}{day}/{n:05d}.bin", Body=body)

    with ThreadPoolExecutor(10) as pool:
        list(pool.map(put, jobs))


def export_days():
    days = []
    for page in s3.get_paginator("list_objects_v2").paginate(
        Bucket=BUCKET, Prefix=ROOT, Delimiter="/"
    ):
        days += [p["Prefix"][len(ROOT):-1] for p in page.get("CommonPrefixes", [])]
    return days


def purge(prefix):
    removed = 0
    while True:
        page = s3.list_objects_v2(Bucket=BUCKET, Prefix=prefix, MaxKeys=BATCH)
        if not page.get("Contents"):
            return removed
        answer = s3.delete_objects(
            Bucket=BUCKET,
            Delete={"Objects": [{"Key": o["Key"]} for o in page["Contents"]], "Quiet": True},
        )
        if answer.get("Errors"):
            first = answer["Errors"][0]
            raise RuntimeError(f"cannot delete {first['Key']}: {first['Code']}")
        removed += len(page["Contents"])


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    seed()
    for day in export_days():
        if date.fromisoformat(day) < KEEP_FROM:
            print(day, "removed,", purge(f"{ROOT}{day}/"), "files")
        else:
            print(day, "kept")


if __name__ == "__main__":
    main()
