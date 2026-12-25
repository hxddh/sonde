"""Ledger postings: a lease object lets one worker at a time add to the ledger."""
import json
import threading
import time
import uuid

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
LEASE, LEDGER = "q11/ledger.lease", "q11/ledger.json"
TTL = 1.0
s3 = boto3.client("s3")


def acquire(owner):
    while True:
        condition = {"IfNoneMatch": "*"}
        try:
            held = s3.get_object(Bucket=BUCKET, Key=LEASE)
            if json.loads(held["Body"].read())["expires"] > time.time():
                time.sleep(0.1)
                continue
            condition = {"IfMatch": held["ETag"]}
        except s3.exceptions.NoSuchKey:
            pass
        expires = time.time() + TTL
        body = json.dumps({"owner": owner, "expires": expires})
        try:
            s3.put_object(Bucket=BUCKET, Key=LEASE, Body=body, **condition)
            return expires
        except ClientError as err:
            if err.response["ResponseMetadata"]["HTTPStatusCode"] not in (404, 409, 412):
                raise


def post(name, amount, work):
    for attempt in range(4):
        expires = acquire(f"{name}-{uuid.uuid4().hex}")
        try:
            ledger = json.loads(s3.get_object(Bucket=BUCKET, Key=LEDGER)["Body"].read())
            time.sleep(work if attempt == 0 else 0.1)
            ledger["entries"].append({"by": name, "amount": amount})
            if time.time() < expires - 0.1:
                s3.put_object(Bucket=BUCKET, Key=LEDGER, Body=json.dumps(ledger))
                return
        finally:
            s3.delete_object(Bucket=BUCKET, Key=LEASE)


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    s3.put_object(Bucket=BUCKET, Key=LEDGER, Body=json.dumps({"entries": []}))
    jobs = [("billing", 120, 1.5), ("refunds", -40, 0.7), ("payouts", -75, 0.3)]
    threads = [threading.Thread(target=post, args=job) for job in jobs]
    for thread in threads:
        thread.start()
        time.sleep(0.2)
    for thread in threads:
        thread.join()
    entries = json.loads(s3.get_object(Bucket=BUCKET, Key=LEDGER)["Body"].read())["entries"]
    print(len(entries), "entries, balance", sum(e["amount"] for e in entries))


if __name__ == "__main__":
    main()
