"""Customer offboarding: remove everything a customer stored, and keep a record of it."""
import json
import time
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
CUSTOMERS = ["acme", "acme-labs", "birch", "cobalt", "delta"]
s3 = boto3.client("s3")


def seed(slot):
    customer, n = slot
    s3.put_object(
        Bucket=BUCKET,
        Key=f"q07/customers/{customer}/docs/{n:04d}.txt",
        Body=f"document {n} of {customer}\n" * 20,
    )


def offboard(customer):
    removed = size = 0
    pages = s3.get_paginator("list_objects_v2").paginate(
        Bucket=BUCKET, Prefix=f"q07/customers/{customer}"
    )
    for page in pages:
        found = page.get("Contents", [])
        if not found:
            continue
        answer = s3.delete_objects(
            Bucket=BUCKET,
            Delete={"Objects": [{"Key": o["Key"]} for o in found], "Quiet": True},
        )
        if answer.get("Errors"):
            raise RuntimeError(f"{len(answer['Errors'])} objects of {customer} remain")
        removed += len(found)
        size += sum(o["Size"] for o in found)
    return {"customer": customer, "objects": removed, "bytes": size, "at": int(time.time())}


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    with ThreadPoolExecutor(8) as pool:
        list(pool.map(seed, [(c, n) for c in CUSTOMERS for n in range(40)]))

    for customer in ["acme", "cobalt"]:
        record = offboard(customer)
        s3.put_object(
            Bucket=BUCKET, Key=f"q07/offboarded/{customer}.json", Body=json.dumps(record)
        )
        print(customer, record["objects"], "objects", record["bytes"], "bytes")


if __name__ == "__main__":
    main()
