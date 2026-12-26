"""Append-only table: writers add data files, then record them in a numbered commit log."""
import json
import random
import threading
import time
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
TABLE = f"s01/tables/clicks-{uuid.uuid4().hex[:8]}/"
LOG = TABLE + "_log/"
s3 = boto3.client("s3")


def entry(number):
    return f"{LOG}{number:010d}.json"


def read_entry(number):
    return json.loads(s3.get_object(Bucket=BUCKET, Key=entry(number))["Body"].read())


def last_commit(after=0):
    pages = s3.get_paginator("list_objects_v2").paginate(
        Bucket=BUCKET, Prefix=LOG, StartAfter=entry(after)
    )
    last = after
    for page in pages:
        for obj in page.get("Contents", []):
            last = int(obj["Key"].rsplit("/", 1)[1].split(".")[0])
    return last


class Writer:
    def __init__(self, name):
        self.name = name
        self.seen = 0

    def append(self, rows):
        path = f"{TABLE}data/{uuid.uuid4().hex}.jsonl"
        s3.put_object(Bucket=BUCKET, Key=path, Body="\n".join(map(json.dumps, rows)))
        return self.commit({"txn": uuid.uuid4().hex, "by": self.name, "add": path, "rows": len(rows)})

    def commit(self, action):
        body = json.dumps(action)
        number = last_commit(self.seen) + 1
        while True:
            try:
                s3.put_object(Bucket=BUCKET, Key=entry(number), Body=body, IfNoneMatch="*")
                break
            except ClientError as err:
                code = err.response["Error"]["Code"]
                if code == "ConditionalRequestConflict":
                    time.sleep(random.uniform(0.02, 0.1))
                    continue
                if code != "PreconditionFailed":
                    raise
            # The number is taken: by us, if an answer was lost and the SDK sent it again.
            if read_entry(number)["txn"] == action["txn"]:
                break
            number += 1
        self.seen = number
        return number


def work(writer, batches):
    rng = random.Random(writer.name)
    for _ in range(batches):
        time.sleep(rng.uniform(0.05, 0.3))
        writer.append([{"page": rng.randint(1, 99), "ms": rng.randint(1, 900)} for _ in range(50)])


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    threads = [threading.Thread(target=work, args=(Writer(f"ingest-{n}"), 6)) for n in range(4)]
    for t in threads:
        t.start()
    for t in threads:
        t.join()
    version = last_commit()
    with ThreadPoolExecutor(8) as pool:
        rows = sum(e["rows"] for e in pool.map(read_entry, range(1, version + 1)))
    print(f"table at version {version}, {rows} rows")


if __name__ == "__main__":
    main()
