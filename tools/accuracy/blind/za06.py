"""Deliver customer data exports; customers get their bucket on the first delivery."""
import csv
import io
import sys
import time
from collections import deque

import boto3
from botocore.exceptions import ClientError

s3 = boto3.client("s3")
CUSTOMERS = ["harbor", "juniper", "kestrel"]
MAX_ROUNDS = 4


def build_export(customer):
    out = io.StringIO()
    writer = csv.writer(out)
    writer.writerow(["id", "customer", "amount"])
    for n in range(1, 40):
        writer.writerow([n, customer, n * 3])
    return out.getvalue().encode()


def bucket_for(customer):
    return f"exports-{customer}"


def deliver(customer, name, body):
    s3.put_object(Bucket=bucket_for(customer), Key=name, Body=body, ContentType="text/csv")


def provision(customers):
    for customer in customers:
        s3.create_bucket(Bucket=bucket_for(customer))
        print(f"created {bucket_for(customer)}")


def main():
    s3.create_bucket(Bucket=bucket_for("harbor"))
    outbox = deque()
    for customer in CUSTOMERS:
        for part in ("orders", "refunds"):
            outbox.append((customer, f"2026-10/{part}.csv", build_export(customer)))

    total = len(outbox)
    for _ in range(MAX_ROUNDS):
        held, new_customers = deque(), set()
        while outbox:
            customer, name, body = outbox.popleft()
            try:
                deliver(customer, name, body)
                print(f"delivered {customer}/{name}")
            except ClientError as exc:
                if exc.response["Error"]["Code"] != "NoSuchBucket":
                    raise
                new_customers.add(customer)
                held.append((customer, name, body))
        if not held:
            break
        provision(sorted(new_customers))
        outbox = held
        time.sleep(0.2)

    if outbox:
        print(f"{len(outbox)} of {total} exports undelivered", file=sys.stderr)
        return 1
    print(f"all {total} exports delivered")
    return 0


if __name__ == "__main__":
    sys.exit(main())
