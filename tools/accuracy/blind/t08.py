"""Bank files: post the payments that partners drop in the inbox, then file the originals away.

A partner never sends a file name twice; the payment's id is the name of the file. The job is
started by cron every few minutes and does whatever is in the inbox.
"""
import json
import random
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"t08/{uuid.uuid4().hex[:8]}/"
INBOX = BASE + "inbox/"
s3 = boto3.client("s3")


class Killed(Exception):
    pass


def partners(count):
    rng = random.Random(5)
    for _ in range(count):
        ident = uuid.UUID(int=rng.getrandbits(128)).hex
        payment = {
            "id": ident,
            "iban": f"DE{rng.randrange(10**20):020d}",
            "cents": rng.randrange(100, 900_000),
            "ordered": f"2024-04-{rng.randrange(1, 29):02d}",
        }
        s3.put_object(Bucket=BUCKET, Key=f"{INBOX}{ident}.json", Body=json.dumps(payment))


def handle(key, killed=False):
    """Post one payment and file it. Returns its amount, or 0 if another run was faster."""
    name = key.removeprefix(INBOX)
    try:
        payment = json.loads(s3.get_object(Bucket=BUCKET, Key=key)["Body"].read())
        entry = {"payment": payment["id"], "cents": payment["cents"], "value": payment["ordered"]}
        s3.put_object(
            Bucket=BUCKET, Key=f"{BASE}ledger/{name}", Body=json.dumps(entry, sort_keys=True)
        )
        if killed:
            raise Killed(name)
        s3.copy_object(
            Bucket=BUCKET, Key=f"{BASE}filed/{name}", CopySource={"Bucket": BUCKET, "Key": key}
        )
    except ClientError as err:
        if err.response["Error"]["Code"] == "NoSuchKey":
            return 0
        raise
    s3.delete_object(Bucket=BUCKET, Key=key)
    return payment["cents"]


def run(kill_after=None):
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=INBOX)
    keys = [obj["Key"] for page in pages for obj in page.get("Contents", [])]
    with ThreadPoolExecutor(8) as pool:
        jobs = [pool.submit(handle, key, n == kill_after) for n, key in enumerate(keys)]
    amounts = [job.result() for job in jobs]
    return len(amounts), sum(amounts)


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    partners(30)
    try:
        run(kill_after=11)
    except Killed as err:
        print("stopped at", err)
    count, cents = run()
    print(f"took up {count} left over, {cents / 100:.2f}")
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=BASE + "ledger/")
    print("ledger entries:", sum(page["KeyCount"] for page in pages))


if __name__ == "__main__":
    main()
