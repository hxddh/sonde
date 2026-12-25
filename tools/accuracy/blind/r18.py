"""Right to erasure: remove everything a person has stored and keep a receipt of it."""
import json
import random
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timezone

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
KINDS = ["avatar", "message", "invoice", "location"]
s3 = boto3.client("s3")


def seed(person):
    rng = random.Random(person)

    def put(n):
        s3.put_object(
            Bucket=BUCKET,
            Key=f"r18/people/{person}/{rng.choice(KINDS)}/{n:04d}.bin",
            Body=random.Random(n).randbytes(400),
        )

    with ThreadPoolExecutor(8) as pool:
        list(pool.map(put, range(70)))
    s3.put_object(
        Bucket=BUCKET, Key=f"r18/requests/{person}.json", Body=json.dumps({"person": person})
    )


def erase(person):
    removed = 0
    pages = s3.get_paginator("list_objects_v2").paginate(
        Bucket=BUCKET, Prefix=f"r18/people/{person}/"
    )
    for page in pages:
        keys = [{"Key": o["Key"]} for o in page.get("Contents", [])]
        if not keys:
            continue
        s3.delete_objects(Bucket=BUCKET, Delete={"Objects": keys, "Quiet": True})
        removed += len(keys)
    return removed


def handle(request_key):
    request = json.loads(s3.get_object(Bucket=BUCKET, Key=request_key)["Body"].read())
    person = request["person"]
    removed = erase(person)
    receipt = {
        "person": person,
        "objects": removed,
        "erased": datetime.now(timezone.utc).isoformat(),
    }
    s3.put_object(Bucket=BUCKET, Key=f"r18/receipts/{person}.json", Body=json.dumps(receipt))
    s3.delete_object(Bucket=BUCKET, Key=request_key)
    return receipt


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    for person in ("p-1041", "p-2207", "p-3318"):
        seed(person)

    requests = []
    for page in s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix="r18/requests/"):
        requests += [o["Key"] for o in page.get("Contents", [])]
    for key in requests:
        receipt = handle(key)
        print(receipt["person"], "erased,", receipt["objects"], "objects")


if __name__ == "__main__":
    main()
