"""Water board: river probes drop one small file per reading; a job folds them into the table of the day.

The job is the only one that writes the table. A reading has an id, so folding it in twice does no harm.
"""
import json
import random
import threading
import time
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"u07/{uuid.uuid4().hex[:8]}/"
INBOX = BASE + "inbox/"
TABLE = BASE + "tables/2026-03-08.json"
PROBES = ["weir", "old-bridge", "mill", "estuary"]
s3 = boto3.client("s3")
bucket = boto3.resource("s3").Bucket(BUCKET)


def probe(name, readings):
    """A probe in the river, which sends a reading whenever it has one."""
    rng = random.Random(name)
    for n in range(readings):
        reading = {"id": f"{name}-{n:05}", "level_cm": rng.randrange(80, 240), "ph": round(rng.uniform(6.8, 8.1), 2)}
        s3.put_object(Bucket=BUCKET, Key=f"{INBOX}{reading['id']}.json", Body=json.dumps(reading))
        time.sleep(rng.uniform(0.01, 0.04))


def load_table():
    try:
        return json.loads(s3.get_object(Bucket=BUCKET, Key=TABLE)["Body"].read())
    except s3.exceptions.NoSuchKey:
        return {}


def read_reading(obj):
    return json.loads(s3.get_object(Bucket=BUCKET, Key=obj.key)["Body"].read())


def fold_inbox():
    """Move what lies in the inbox into the table. Returns how many readings that were."""
    waiting = list(bucket.objects.filter(Prefix=INBOX))
    if not waiting:
        return 0
    with ThreadPoolExecutor(8) as pool:
        readings = list(pool.map(read_reading, waiting))

    table = load_table()
    for reading in readings:
        table[reading["id"]] = {"level_cm": reading["level_cm"], "ph": reading["ph"]}
    s3.put_object(Bucket=BUCKET, Key=TABLE, Body=json.dumps(table), ContentType="application/json")

    for answer in bucket.objects.filter(Prefix=INBOX).delete():
        if answer.get("Errors"):
            raise RuntimeError(f"inbox not emptied: {answer['Errors'][:3]}")
    return len(readings)


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    probes = [threading.Thread(target=probe, args=(name, 60)) for name in PROBES]
    for thread in probes:
        thread.start()
    rounds = 0
    while any(thread.is_alive() for thread in probes):
        time.sleep(0.5)
        rounds += 1
        print(f"round {rounds}: {fold_inbox()} readings")
    print(f"last round: {fold_inbox()} readings")
    print("table of the day:", len(load_table()), "rows")


if __name__ == "__main__":
    main()
