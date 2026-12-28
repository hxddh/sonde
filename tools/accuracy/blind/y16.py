"""Book the tills of a cinema chain into the sales table.

The till server numbers its files without gaps, stores the next one only when the last has arrived
and never changes one. The loader adds each file to the table once. It keeps no notes of its own:
the number of the last file booked is part of the very commit that adds the file's rows, so it can
be stopped at any point and simply started again.
"""
import json
import os
import random
import uuid

import boto3
import pyarrow as pa
from botocore.exceptions import ClientError
from deltalake import CommitProperties, DeltaTable, Transaction, write_deltalake

ENDPOINT = os.environ["AWS_ENDPOINT_URL"]
BUCKET = "demo-bucket"
ROOT = f"y16/{uuid.uuid4().hex[:8]}"
TABLE = f"s3://{BUCKET}/{ROOT}/sales"
OPTIONS = {"AWS_ENDPOINT_URL": ENDPOINT, "AWS_ALLOW_HTTP": "true"}
LOADER = "till-loader"
SCHEMA = pa.schema([("cinema", pa.string()), ("film", pa.string()), ("seats", pa.int32()), ("cents", pa.int64())])

s3 = boto3.client("s3", endpoint_url=ENDPOINT)


def till_file(number, rng):
    sales = []
    for _ in range(50):
        seats = rng.randrange(1, 6)
        sales.append(
            {
                "cinema": rng.choice(["Rex", "Lux", "Apollo"]),
                "film": rng.choice(["The Lighthouse Keeper", "Two Rivers", "Snow in May"]),
                "seats": seats,
                "cents": seats * 1150,
            }
        )
    s3.put_object(Bucket=BUCKET, Key=f"{ROOT}/tills/{number:08d}.json", Body=json.dumps(sales).encode())


def numbers():
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=f"{ROOT}/tills/")
    return [int(item["Key"][-13:-5]) for page in pages for item in page.get("Contents", [])]


def load(stop_after=None):
    """Book what is new. stop_after plays the machine that is switched off half-way."""
    booked = 0
    for number in sorted(numbers()):
        table = DeltaTable(TABLE, storage_options=OPTIONS)
        if number <= (table.transaction_version(LOADER) or 0):
            continue
        body = s3.get_object(Bucket=BUCKET, Key=f"{ROOT}/tills/{number:08d}.json")["Body"].read()
        # Written against the version just looked at. If another loader books the same number in
        # between, Delta refuses this commit, as both carry a transaction of the same name.
        write_deltalake(
            table,
            pa.Table.from_pylist(json.loads(body), schema=SCHEMA),
            mode="append",
            commit_properties=CommitProperties(app_transactions=[Transaction(LOADER, number)]),
        )
        booked += 1
        if booked == stop_after:
            break
    return booked


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError as err:
        if err.response["Error"]["Code"] not in ("BucketAlreadyOwnedByYou", "BucketAlreadyExists"):
            raise
    rng = random.Random(35)
    write_deltalake(TABLE, SCHEMA.empty_table(), storage_options=OPTIONS)
    for number in range(1, 7):
        till_file(number, rng)
    print("booked before the power cut:", load(stop_after=4))
    print("booked after it:", load())
    till_file(7, rng)
    print("booked in the evening:", load())
    print("sales in the table:", DeltaTable(TABLE, storage_options=OPTIONS).to_pyarrow_table().num_rows)


if __name__ == "__main__":
    main()
