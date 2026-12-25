"""Nightly export: stream each table into one CSV object, in parts."""
import json
import random
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
PART = 5 * 1024 * 1024
TABLES = ["accounts", "carts", "devices", "events", "invoices", "payments", "refunds", "users"]
s3 = boto3.client("s3")


def blocks(table):
    rng = random.Random(table)
    pad = "x" * 1000
    for block in range(7):
        rows = [(block * 1000 + n, rng.randint(1, 10_000)) for n in range(1000)]
        if table in ("carts", "refunds") and block == 6:
            rows[500] = (6500, None)
        for row_id, amount in rows:
            if amount is None:
                raise ValueError(f"{table}: row {row_id} has no amount")
        yield "".join(f"{i},{a},{pad}\n" for i, a in rows).encode()


def export(table):
    key = f"q03/export/2024-06-01/{table}.csv"
    upload = s3.create_multipart_upload(Bucket=BUCKET, Key=key, ContentType="text/csv")
    target = {"Bucket": BUCKET, "Key": key, "UploadId": upload["UploadId"]}
    parts, buffer = [], bytearray(b"id,amount,note\n")

    def send():
        number = len(parts) + 1
        done = s3.upload_part(**target, PartNumber=number, Body=bytes(buffer))
        parts.append({"PartNumber": number, "ETag": done["ETag"]})
        buffer.clear()

    for block in blocks(table):
        buffer += block
        if len(buffer) >= PART:
            send()
    if buffer:
        send()
    s3.complete_multipart_upload(**target, MultipartUpload={"Parts": parts})


def run(table):
    try:
        export(table)
        return table, "exported"
    except ValueError as err:
        return table, f"skipped: {err}"


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    with ThreadPoolExecutor(4) as pool:
        report = dict(pool.map(run, TABLES))
    s3.put_object(Bucket=BUCKET, Key="q03/export/2024-06-01.json", Body=json.dumps(report))
    for table, status in report.items():
        print(table, status)


if __name__ == "__main__":
    main()
