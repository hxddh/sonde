"""Total the day's receipts."""
import json
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
PREFIX = "p20/receipts/2024-06-14/"
s3 = boto3.client("s3")
pool = ThreadPoolExecutor(10)


def seed():
    def put(i):
        s3.put_object(Bucket=BUCKET, Key=f"{PREFIX}till-{i % 9}/{i:05d}.json",
                      Body=json.dumps({"receipt": i, "cents": 199 + i * 7 % 5000}))
    list(pool.map(put, range(430)))


def receipts():
    listing = s3.list_objects_v2(Bucket=BUCKET, Prefix=PREFIX, MaxKeys=250)
    return [obj["Key"] for obj in listing.get("Contents", [])]


def cents(key):
    return json.loads(s3.get_object(Bucket=BUCKET, Key=key)["Body"].read())["cents"]


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    seed()
    keys = receipts()
    total = sum(pool.map(cents, keys))
    s3.put_object(Bucket=BUCKET, Key="p20/totals/2024-06-14.json",
                  Body=json.dumps({"receipts": len(keys), "cents": total}))
    print(len(keys), "receipts,", total / 100)


main()
