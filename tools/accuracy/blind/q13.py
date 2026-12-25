"""Photo intake: catalogue the uploads and make a review sheet of the unreviewed ones."""
import json
import random
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.config import Config
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
PREFIX = "q13/photos/"
WORKERS = 16
s3 = boto3.client("s3", config=Config(max_pool_connections=WORKERS))


def seed(n):
    rng = random.Random(n)
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{PREFIX}{n:04d}.jpg",
        Body=rng.randbytes(150_000),
        ContentType="image/jpeg",
        Metadata={
            "camera": rng.choice(["north", "south", "gate"]),
            "reviewed": "no" if n % 12 == 0 else "yes",
        },
    )


def describe(item):
    head = s3.head_object(Bucket=BUCKET, Key=item["Key"])
    return {"key": item["Key"], "size": item["Size"], **head["Metadata"]}


def thumbnail(row):
    body = s3.get_object(Bucket=BUCKET, Key=row["key"])["Body"].read()
    return {"key": row["key"], "camera": row["camera"], "tone": sum(body) // len(body)}


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    with ThreadPoolExecutor(WORKERS) as pool:
        list(pool.map(seed, range(120)))

        items = []
        for page in s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=PREFIX):
            items += page.get("Contents", [])
        catalogue = list(pool.map(describe, items))
        waiting = [row for row in catalogue if row["reviewed"] == "no"]
        sheet = list(pool.map(thumbnail, waiting))

    s3.put_object(Bucket=BUCKET, Key="q13/catalogue.json", Body=json.dumps(catalogue))
    s3.put_object(Bucket=BUCKET, Key="q13/review.json", Body=json.dumps(sheet))
    print(len(catalogue), "photos,", len(sheet), "to review")


if __name__ == "__main__":
    main()
