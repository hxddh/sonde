"""Bring back the photos a newspaper's clean-up has deleted by mistake.

The clean-up of the picture desk ran with the wrong list. It notes in its log when it began and
when it ended; nobody else works in the archive at that hour. The bucket keeps versions, so what
it deleted can be had back. Pictures the desk itself had deleted before stay deleted.
"""
import json
import os
import random
import time
import uuid

import boto3
from botocore.exceptions import ClientError

ENDPOINT = os.environ["AWS_ENDPOINT_URL"]
BUCKET = "demo-bucket"
ROOT = f"y14/{uuid.uuid4().hex[:8]}"
PHOTOS = f"{ROOT}/photos/"

s3 = boto3.client("s3", endpoint_url=ENDPOINT)


def note(name):
    s3.put_object(Bucket=BUCKET, Key=f"{ROOT}/log/{name}.json", Body=json.dumps({"job": "clean-up"}).encode())


def photos():
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=PHOTOS)
    return [item["Key"] for page in pages for item in page.get("Contents", [])]


def the_day_before():
    """The archive, two pictures the desk takes out itself, and then the clean-up."""
    rng = random.Random(90)
    for n in range(40):
        s3.put_object(Bucket=BUCKET, Key=f"{PHOTOS}2026/{n:04d}.jpg", Body=rng.randbytes(4000))
    for n in (3, 21):
        s3.delete_object(Bucket=BUCKET, Key=f"{PHOTOS}2026/{n:04d}.jpg")
    time.sleep(2)
    note("began")
    for key in photos()[5:30]:
        s3.delete_object(Bucket=BUCKET, Key=key)
    note("ended")
    time.sleep(2)


def noted_at(name):
    """The store's own clock, the same that stamps the deletions."""
    return s3.head_object(Bucket=BUCKET, Key=f"{ROOT}/log/{name}.json")["LastModified"]


def bring_back():
    """Under versioning a delete only lays a marker over the photo. Without the marker it is back."""
    began, ended = noted_at("began"), noted_at("ended")
    markers = [
        {"Key": marker["Key"], "VersionId": marker["VersionId"]}
        for page in s3.get_paginator("list_object_versions").paginate(Bucket=BUCKET, Prefix=PHOTOS)
        for marker in page.get("DeleteMarkers", [])
        if began <= marker["LastModified"] <= ended
    ]
    for start in range(0, len(markers), 1000):
        answer = s3.delete_objects(
            Bucket=BUCKET, Delete={"Objects": markers[start:start + 1000], "Quiet": True}
        )
        if answer.get("Errors"):
            raise RuntimeError(f"not all brought back, run again: {answer['Errors'][:3]}")
    return len(markers)


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError as err:
        if err.response["Error"]["Code"] not in ("BucketAlreadyOwnedByYou", "BucketAlreadyExists"):
            raise
    s3.put_bucket_versioning(Bucket=BUCKET, VersioningConfiguration={"Status": "Enabled"})
    the_day_before()
    print("photos in the archive this morning:", len(photos()))
    print("brought back:", bring_back())
    print("photos in the archive now:", len(photos()))


if __name__ == "__main__":
    main()
