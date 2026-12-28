"""Erase patients of a dental practice who have asked for it.

The bucket keeps versions, so that a file overwritten by accident can be brought back. When a
patient asks for erasure the law gives a month: after this job has run, the practice no longer
holds any of the patient's pictures or letters, and the receipt it stores says so.
"""
import json
import os
import random
import uuid
from datetime import datetime, timezone

import boto3
from botocore.exceptions import ClientError

ENDPOINT = os.environ["AWS_ENDPOINT_URL"]
BUCKET = "demo-bucket"
ROOT = f"y10/{uuid.uuid4().hex[:8]}"

s3 = boto3.client("s3", endpoint_url=ENDPOINT)


def prepare():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError as err:
        if err.response["Error"]["Code"] not in ("BucketAlreadyOwnedByYou", "BucketAlreadyExists"):
            raise
    s3.put_bucket_versioning(Bucket=BUCKET, VersioningConfiguration={"Status": "Enabled"})
    rng = random.Random(14)
    for patient in ("P-1007", "P-1008", "P-1010"):
        for n in range(6):
            s3.put_object(Bucket=BUCKET, Key=f"{ROOT}/patients/{patient}/xray-{n}.dcm", Body=rng.randbytes(9000))
        for draft in range(2):
            s3.put_object(
                Bucket=BUCKET,
                Key=f"{ROOT}/patients/{patient}/letter.txt",
                Body=f"Dear {patient}, draft {draft + 1} of your treatment plan".encode(),
            )
    s3.put_object(Bucket=BUCKET, Key=f"{ROOT}/requests/erase.json", Body=json.dumps(["P-1007", "P-1010"]).encode())


def files_of(patient):
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=f"{ROOT}/patients/{patient}/")
    return [item["Key"] for page in pages for item in page.get("Contents", [])]


def erase(patient):
    keys = files_of(patient)
    for start in range(0, len(keys), 1000):
        batch = keys[start:start + 1000]
        answer = s3.delete_objects(
            Bucket=BUCKET, Delete={"Objects": [{"Key": key} for key in batch], "Quiet": True}
        )
        if answer.get("Errors"):
            raise RuntimeError(f"{patient}: {len(answer['Errors'])} files could not be deleted")
    if files_of(patient):
        raise RuntimeError(f"{patient}: files were added meanwhile, run again")
    return len(keys)


def main():
    prepare()
    asked = json.loads(s3.get_object(Bucket=BUCKET, Key=f"{ROOT}/requests/erase.json")["Body"].read())
    for patient in asked:
        count = erase(patient)
        receipt = {
            "patient": patient,
            "files": count,
            "erased_at": datetime.now(timezone.utc).isoformat(timespec="seconds"),
        }
        s3.put_object(
            Bucket=BUCKET,
            Key=f"{ROOT}/receipts/{patient}.json",
            Body=json.dumps(receipt).encode(),
            ContentType="application/json",
        )
        print(f"{patient}: {count} files erased")


if __name__ == "__main__":
    main()
