"""Label printer: a spool folder in S3 holds the jobs; print each, store the PDF, drop the job."""
import json
import random
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.config import Config
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
SPOOL = "s07/spool/"
LABELS = "s07/labels/"
s3 = boto3.client("s3", config=Config(max_pool_connections=12))


def submit(n):
    """The shop: one job per parcel, under an id of its own."""
    rng = random.Random(n)
    job = {
        "parcel": f"PX{n:08d}",
        "to": f"{rng.randint(1, 200)} Mill Lane, Leeds",
        "grams": rng.randint(80, 9000),
    }
    s3.put_object(Bucket=BUCKET, Key=f"{SPOOL}{uuid.uuid4().hex}.json", Body=json.dumps(job))


def render(job):
    text = f"({job['parcel']}) Tj ({job['to']}) Tj ({job['grams']} g) Tj"
    return f"%PDF-1.4\n1 0 obj <</Length {len(text)}>> stream\n{text}\nendstream endobj\n%%EOF\n".encode()


def handle(key):
    try:
        job = json.loads(s3.get_object(Bucket=BUCKET, Key=key)["Body"].read())
    except s3.exceptions.NoSuchKey:
        return 0  # printed and dropped by another printer since the listing
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{LABELS}{job['parcel']}.pdf",
        Body=render(job),
        ContentType="application/pdf",
    )
    s3.delete_object(Bucket=BUCKET, Key=key)
    return 1


def drain(pool):
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=SPOOL)
    keys = [o["Key"] for page in pages for o in page.get("Contents", [])]
    return sum(pool.map(handle, keys))


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    printed = 0
    with ThreadPoolExecutor(10) as pool:
        for shift in range(2):
            list(pool.map(submit, range(shift * 45, shift * 45 + 45)))
            printed += drain(pool)
    print("printed", printed, "labels")


if __name__ == "__main__":
    main()
