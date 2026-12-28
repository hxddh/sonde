"""Copy a court's sound recordings to the long-term archive, year by year.

The recordings of closed years are copied to the archive's folder in a cheaper storage class. The
job may only run in the small hours, so it stops when its time is up and goes on the next night.
When it reports that all years are done, the court clears the originals.
"""
import os
import random
import uuid

import boto3
from botocore.exceptions import ClientError

ENDPOINT = os.environ["AWS_ENDPOINT_URL"]
BUCKET = "demo-bucket"
ROOT = f"y15/{uuid.uuid4().hex[:8]}"
YEARS = {"2021": 18, "2022": 31, "2023": 24, "2024": 27}
A_NIGHT = 40  # recordings that can be copied in the hours the job is given

s3 = boto3.client("s3", endpoint_url=ENDPOINT)


class TimeIsUp(Exception):
    pass


class Night:
    """Counts what the night has room for."""

    def __init__(self, room):
        self.room = room
        self.copied = 0

    def copy(self, source, target):
        if self.copied == self.room:
            raise TimeIsUp
        s3.copy_object(
            Bucket=BUCKET,
            Key=target,
            CopySource={"Bucket": BUCKET, "Key": source},
            StorageClass="GLACIER_IR",
        )
        self.copied += 1


def keys_under(prefix):
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=prefix)
    return [item["Key"] for page in pages for item in page.get("Contents", [])]


def is_archived(year):
    page = s3.list_objects_v2(Bucket=BUCKET, Prefix=f"{ROOT}/archive/{year}/", MaxKeys=1)
    return page["KeyCount"] > 0


def archive_year(year, night):
    source = f"{ROOT}/recordings/{year}/"
    for key in keys_under(source):
        night.copy(key, f"{ROOT}/archive/{year}/{key[len(source):]}")


def run(night):
    """One night's work. True once every year is done."""
    try:
        for year in sorted(YEARS):
            if is_archived(year):
                continue
            archive_year(year, night)
            print(f"  {year} done")
    except TimeIsUp:
        print("  time is up")
        return False
    return True


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError as err:
        if err.response["Error"]["Code"] not in ("BucketAlreadyOwnedByYou", "BucketAlreadyExists"):
            raise
    rng = random.Random(66)
    for year, count in YEARS.items():
        for n in range(count):
            s3.put_object(Bucket=BUCKET, Key=f"{ROOT}/recordings/{year}/case-{n:03d}.ogg", Body=rng.randbytes(6000))

    for number in range(1, 6):
        night = Night(A_NIGHT)
        print("night", number)
        done = run(night)
        print(f"  {night.copied} recordings copied")
        if done:
            print("all years are in the archive")
            break


if __name__ == "__main__":
    main()
