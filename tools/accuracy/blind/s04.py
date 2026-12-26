"""Attachment scanner: sweep the day's uploads and tag each one clean or infected.

The download endpoint serves an attachment only when it carries scan=clean.
"""
import hashlib
import random
import uuid
from collections import Counter
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.config import Config
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
UPLOADS = "s04/uploads/2024-05-14/"
SIGNATURES = [b"X5O!P%@AP", b"MZ\x90\x00evil"]
s3 = boto3.client("s3", config=Config(max_pool_connections=16))


def upload(n):
    """What the web back end does: every attachment gets a fresh id and is written once."""
    rng = random.Random(n)
    body = rng.randbytes(rng.randint(20_000, 60_000))
    if n % 17 == 5:
        body = body[:9000] + SIGNATURES[n % 2] + body[9000:]
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{UPLOADS}{uuid.uuid4().hex}",
        Body=body,
        ContentType="application/octet-stream",
        Tagging=f"tenant=t{n % 4}",
    )


def scan(body):
    return "infected" if any(sig in body for sig in SIGNATURES) else "clean"


def sweep_one(key):
    tags = {
        t["Key"]: t["Value"]
        for t in s3.get_object_tagging(Bucket=BUCKET, Key=key)["TagSet"]
    }
    if "scan" in tags:
        return "done before"
    body = s3.get_object(Bucket=BUCKET, Key=key)["Body"].read()
    tags["scan"] = scan(body)
    tags["sha1"] = hashlib.sha1(body).hexdigest()
    s3.put_object_tagging(
        Bucket=BUCKET,
        Key=key,
        Tagging={"TagSet": [{"Key": k, "Value": v} for k, v in tags.items()]},
    )
    return tags["scan"]


def sweep(pool):
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=UPLOADS)
    keys = [o["Key"] for page in pages for o in page.get("Contents", [])]
    return Counter(pool.map(sweep_one, keys))


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    with ThreadPoolExecutor(12) as pool:
        list(pool.map(upload, range(40)))
        print("morning sweep:", dict(sweep(pool)))
        list(pool.map(upload, range(40, 60)))
        print("noon sweep:", dict(sweep(pool)))


if __name__ == "__main__":
    main()
