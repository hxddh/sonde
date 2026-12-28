"""Notices for the screens in a railway station.

The control room posts notices, the screens show the five newest. A screen asks every few seconds,
and there are some two hundred screens, so a refresh has to stay cheap however many notices the
year has brought.
"""
import json
import os
import random
import uuid
from datetime import datetime, timedelta, timezone

import boto3
from botocore.exceptions import ClientError

ENDPOINT = os.environ["AWS_ENDPOINT_URL"]
BUCKET = "demo-bucket"
PREFIX = f"y02/{uuid.uuid4().hex[:8]}/notices/"
SHOWN = 5
# Milliseconds of the year 2286. Until then every stamp has 13 digits.
END_OF_TIME = 9_999_999_999_999

s3 = boto3.client("s3", endpoint_url=ENDPOINT)


def notice_key(when):
    """S3 lists in name order, so the name counts down: the newer the notice, the smaller its key."""
    left = END_OF_TIME - int(when.timestamp() * 1000)
    return f"{PREFIX}{left:013d}-{uuid.uuid4().hex[:6]}.json"


def post(when, platform, text):
    s3.put_object(
        Bucket=BUCKET,
        Key=notice_key(when),
        Body=json.dumps({"at": when.isoformat(), "platform": platform, "text": text}).encode(),
        ContentType="application/json",
    )


def newest():
    """One listing of five keys. What follows after them is older and not wanted."""
    page = s3.list_objects_v2(Bucket=BUCKET, Prefix=PREFIX, MaxKeys=SHOWN)
    notices = []
    for item in page.get("Contents", []):
        body = s3.get_object(Bucket=BUCKET, Key=item["Key"])["Body"].read()
        notices.append(json.loads(body))
    return notices


def show(notices):
    for notice in notices:
        print(f"  {notice['at'][11:19]}  platform {notice['platform']:>2}  {notice['text']}")


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError as err:
        if err.response["Error"]["Code"] not in ("BucketAlreadyOwnedByYou", "BucketAlreadyExists"):
            raise
    rng = random.Random(9)
    texts = ["delayed by 5 minutes", "now boarding", "platform changed", "lift out of order", "cancelled"]
    when = datetime(2026, 3, 2, 6, 0, tzinfo=timezone.utc)
    for _ in range(60):
        when += timedelta(seconds=rng.randrange(20, 400))
        post(when, rng.randrange(1, 13), rng.choice(texts))
    print("screen at", when.time())
    show(newest())

    when += timedelta(seconds=45)
    post(when, 7, "please keep clear of the edge, a train is passing")
    print("screen at", when.time())
    show(newest())


if __name__ == "__main__":
    main()
