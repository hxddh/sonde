"""Scooter telemetry: load the ride files that arrived since the last tick into the rides table."""
import hashlib
import json
import random
import threading
import time
import uuid
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"s06/{uuid.uuid4().hex[:8]}/"
STATE = BASE + "state.json"
s3 = boto3.client("s3")


def scooters(stop, sent):
    """The fleet: a file per finished ride."""
    while not stop.is_set():
        ride = uuid.uuid4().hex
        body = json.dumps({"ride": ride, "km": round(random.uniform(0.3, 9), 2)})
        s3.put_object(Bucket=BUCKET, Key=f"{BASE}rides/{ride}.json", Body=body)
        sent.append(ride)
        time.sleep(0.07)


def read(key):
    return s3.get_object(Bucket=BUCKET, Key=key)["Body"].read().decode()


def load_state():
    try:
        return json.loads(read(STATE))
    except s3.exceptions.NoSuchKey:
        return {"newest": "1970-01-01T00:00:00+00:00", "rides": 0}


def tick(pool):
    state = load_state()
    newest = datetime.fromisoformat(state["newest"])
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=f"{BASE}rides/")
    fresh = [o for page in pages for o in page.get("Contents", []) if o["LastModified"] > newest]
    if not fresh:
        return 0
    lines = list(pool.map(read, [o["Key"] for o in fresh]))
    # Named after the state it started from: a tick that is run again replaces its own output.
    name = hashlib.sha1(state["newest"].encode()).hexdigest()[:12]
    s3.put_object(Bucket=BUCKET, Key=f"{BASE}table/{name}.jsonl", Body="\n".join(lines))
    state = {
        "newest": max(o["LastModified"] for o in fresh).isoformat(),
        "rides": state["rides"] + len(fresh),
    }
    s3.put_object(Bucket=BUCKET, Key=STATE, Body=json.dumps(state))
    return len(fresh)


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    stop, sent = threading.Event(), []
    fleet = threading.Thread(target=scooters, args=(stop, sent))
    fleet.start()
    with ThreadPoolExecutor(8) as pool:
        for _ in range(4):
            time.sleep(1.3)
            print("tick:", tick(pool), "rides")
        stop.set()
        fleet.join()
        time.sleep(1.1)
        print("tick:", tick(pool), "rides")
    print("in the table:", load_state()["rides"], "rides; fleet sent", len(sent))


if __name__ == "__main__":
    main()
