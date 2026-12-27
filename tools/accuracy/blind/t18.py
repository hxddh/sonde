"""Lift controllers: store firmware builds, move old ones to cheaper storage, install the newest."""
import hashlib
import random
import time
import uuid

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"t18/{uuid.uuid4().hex[:8]}/firmware/"
VERSIONS = ["2.7.0", "2.8.0", "2.8.1", "2.9.0", "2.10.0"]
KEEP_HOT = 2
s3 = boto3.client("s3")


def release(version):
    """The build server stores one build."""
    image = random.Random(version).randbytes(300_000)
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{BASE}lift-{version}.bin",
        Body=image,
        ContentType="application/octet-stream",
        Metadata={"version": version, "sha256": hashlib.sha256(image).hexdigest()},
    )


def builds():
    """The stored builds, oldest first."""
    found = []
    for page in s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=BASE + "lift-"):
        found += page.get("Contents", [])
    return sorted(found, key=lambda obj: obj["LastModified"])


def cool_down():
    """Monthly: all but the newest builds are rarely asked for and go to infrequent access."""
    moved = 0
    for obj in builds()[:-KEEP_HOT]:
        if obj["StorageClass"] == "STANDARD":
            s3.copy_object(
                Bucket=BUCKET,
                Key=obj["Key"],
                CopySource={"Bucket": BUCKET, "Key": obj["Key"]},
                StorageClass="STANDARD_IA",
            )
            moved += 1
    return moved


def install():
    """What a controller does at night: fetch the newest build and check it."""
    newest = builds()[-1]
    response = s3.get_object(Bucket=BUCKET, Key=newest["Key"])
    image = response["Body"].read()
    if hashlib.sha256(image).hexdigest() != response["Metadata"]["sha256"]:
        raise RuntimeError(f"{newest['Key']} is damaged")
    return response["Metadata"]["version"]


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    for version in VERSIONS:
        release(version)
        time.sleep(1.1)
    print("moved", cool_down(), "builds to infrequent access")
    print("installed firmware", install())


if __name__ == "__main__":
    main()
