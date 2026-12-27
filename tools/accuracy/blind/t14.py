"""Parking sensors: an append-only table in S3, with a nightly sweep of files no commit refers to.

A writer stores a data file, then adds its name to table.json. A writer that dies in between leaves
a file nobody uses. Files are only ever added to the table. A writer is stopped after ten minutes.
"""
import json
import random
import threading
import uuid
from datetime import datetime, timedelta, timezone

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"t14/{uuid.uuid4().hex[:8]}/parking/"
TABLE = BASE + "table.json"
DATA = BASE + "data/"
GRACE = timedelta(hours=24)
s3 = boto3.client("s3")


def read_table():
    response = s3.get_object(Bucket=BUCKET, Key=TABLE)
    return json.loads(response["Body"].read()), response["ETag"]


def commit(key, rows):
    while True:
        table, etag = read_table()
        if any(f["key"] == key for f in table["files"]):
            return  # an earlier try did get through
        table["files"].append({"key": key, "rows": rows})
        try:
            s3.put_object(Bucket=BUCKET, Key=TABLE, Body=json.dumps(table), IfMatch=etag)
            return
        except ClientError as err:
            if err.response["Error"]["Code"] not in ("PreconditionFailed", "ConditionalRequestConflict"):
                raise


def write(street, batches, dies_at=None):
    rng = random.Random(street)
    for batch in range(batches):
        rows = [{"bay": bay, "taken": rng.random() < 0.7} for bay in range(200)]
        key = f"{DATA}{street}-{uuid.uuid4().hex}.jsonl"
        s3.put_object(Bucket=BUCKET, Key=key, Body="\n".join(map(json.dumps, rows)))
        if batch == dies_at:
            return
        commit(key, len(rows))


def sweep(now):
    """Delete the data files that are in no commit and too old to be on their way into one."""
    old = []
    for page in s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=DATA):
        old += [o["Key"] for o in page.get("Contents", []) if o["LastModified"] < now - GRACE]
    used = {f["key"] for f in read_table()[0]["files"]}
    orphans = [{"Key": key} for key in old if key not in used]
    failed = 0
    for at in range(0, len(orphans), 1000):
        answer = s3.delete_objects(Bucket=BUCKET, Delete={"Objects": orphans[at:at + 1000]})
        for error in answer.get("Errors", []):
            print("left for the next night:", error["Key"], error["Code"])
            failed += 1
    return len(orphans) - failed


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    s3.put_object(Bucket=BUCKET, Key=TABLE, Body=json.dumps({"files": []}), IfNoneMatch="*")
    writers = [
        threading.Thread(target=write, args=("main-street", 8)),
        threading.Thread(target=write, args=("harbour", 8, 5)),
        threading.Thread(target=write, args=("station", 8, 6)),
    ]
    for writer in writers:
        writer.start()
    now = datetime.now(timezone.utc)
    print("tonight:", sweep(now), "swept")
    for writer in writers:
        writer.join()
    print("two nights on:", sweep(now + timedelta(hours=48)), "swept")
    print("rows in the table:", sum(f["rows"] for f in read_table()[0]["files"]))


if __name__ == "__main__":
    main()
