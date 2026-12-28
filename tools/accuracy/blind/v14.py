"""Observatory: two control computers, one telescope. Only one of them may move the mount at a time.

The one in charge holds control/lease.json. A session takes twenty minutes at most and a lease is good for an
hour, so a lease past its end belongs to a computer that has gone down.
"""
import json
import threading
import time
import uuid

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"v14/{uuid.uuid4().hex[:8]}/"
LEASE = BASE + "control/lease.json"
TARGETS = ["M13", "M57", "NGC-7000", "M31"]
HOUR = 3600
s3 = boto3.client("s3")


def lease(node, until):
    return json.dumps({"node": node, "token": uuid.uuid4().hex, "until": until})


def take_charge(node):
    """Take the lease; returns its ETag, or None if another computer is in charge."""
    mine = lease(node, time.time() + HOUR)
    try:
        return s3.put_object(Bucket=BUCKET, Key=LEASE, Body=mine, IfNoneMatch="*")["ETag"]
    except ClientError as err:
        if err.response["Error"]["Code"] == "ConditionalRequestConflict":
            return None
        if err.response["Error"]["Code"] != "PreconditionFailed":
            raise
    try:
        answer = s3.get_object(Bucket=BUCKET, Key=LEASE)
    except s3.exceptions.NoSuchKey:
        return None  # just given back; the next session is ours to try for
    held = json.loads(answer["Body"].read())
    if held["token"] == json.loads(mine)["token"]:
        return answer["ETag"]
    if held["until"] > time.time():
        return None
    print(f"{node}: {held['node']} has not given back its lease, taking over")
    return s3.put_object(Bucket=BUCKET, Key=LEASE, Body=mine)["ETag"]


def give_back(etag):
    try:
        s3.delete_object(Bucket=BUCKET, Key=LEASE, IfMatch=etag)
    except ClientError as err:
        if err.response["Error"]["Code"] not in ("PreconditionFailed", "NoSuchKey"):
            raise


def session(node, night):
    """Slew to each target in turn and take a picture of it."""
    for target in TARGETS:
        time.sleep(0.15)  # the mount moves
        s3.put_object(
            Bucket=BUCKET,
            Key=f"{BASE}frames/{night}/{node}/{target}.fits",
            Body=b"SIMPLE  =                    T" + bytes(40_000),
            ContentType="application/fits",
            Metadata={"node": node, "target": target},
        )


def control_computer(node, night, dusk):
    dusk.wait()
    etag = take_charge(node)
    if etag is None:
        print(f"{node}: standing by")
        return
    try:
        session(node, night)
    finally:
        give_back(etag)
    print(f"{node}: {len(TARGETS)} targets done")


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    # Last night east-1 lost its power in the middle of a session.
    s3.put_object(Bucket=BUCKET, Key=LEASE, Body=lease("east-1", time.time() - 20 * HOUR))

    dusk = threading.Barrier(2)
    computers = [
        threading.Thread(target=control_computer, args=(node, "2026-09-12", dusk))
        for node in ("east-1", "west-1")
    ]
    for computer in computers:
        computer.start()
    for computer in computers:
        computer.join()


if __name__ == "__main__":
    main()
