"""Backup of two similar hosts into one chunk store: a chunk is kept once, under its hash."""
import hashlib
import json
import random
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timezone

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
CHUNK = 128 * 1024
s3 = boto3.client("s3")


def chunk_key(digest):
    return f"r02/chunks/{digest[:2]}/{digest}"


def disk(host, day):
    """Files of a host: the system files are the same everywhere, home changes a little."""
    files = {}
    for n in range(3):
        files[f"/usr/lib/part{n}.so"] = random.Random(n).randbytes(12 * CHUNK)
    home = bytearray(random.Random(host).randbytes(8 * CHUNK))
    for d in range(day):
        home[d * CHUNK:d * CHUNK + 16] = random.Random(f"{host}{d}").randbytes(16)
    files["/home/data.db"] = bytes(home)
    return files


def last_snapshot(host):
    keys = []
    for page in s3.get_paginator("list_objects_v2").paginate(
        Bucket=BUCKET, Prefix=f"r02/snapshots/{host}/"
    ):
        keys += [o["Key"] for o in page.get("Contents", [])]
    if not keys:
        return {"files": {}}
    return json.loads(s3.get_object(Bucket=BUCKET, Key=max(keys))["Body"].read())


def store(item):
    digest, data = item
    try:
        s3.head_object(Bucket=BUCKET, Key=chunk_key(digest))
        return 0
    except ClientError as err:
        if err.response["ResponseMetadata"]["HTTPStatusCode"] != 404:
            raise
    s3.put_object(Bucket=BUCKET, Key=chunk_key(digest), Body=data)
    return len(data)


def backup(host, files):
    known = {d for digests in last_snapshot(host)["files"].values() for d in digests}
    listing, wanted = {}, {}
    for path, data in files.items():
        listing[path] = []
        for at in range(0, len(data), CHUNK):
            piece = data[at:at + CHUNK]
            digest = hashlib.sha256(piece).hexdigest()
            listing[path].append(digest)
            if digest not in known:
                wanted[digest] = piece
    with ThreadPoolExecutor(8) as pool:
        sent = sum(pool.map(store, wanted.items()))
    taken = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S.%fZ")
    s3.put_object(
        Bucket=BUCKET,
        Key=f"r02/snapshots/{host}/{taken}.json",
        Body=json.dumps({"host": host, "taken": taken, "files": listing}),
    )
    return sent


def restore(host, path):
    digests = last_snapshot(host)["files"][path]

    def fetch(digest):
        data = s3.get_object(Bucket=BUCKET, Key=chunk_key(digest))["Body"].read()
        if hashlib.sha256(data).hexdigest() != digest:
            raise ValueError(f"chunk {digest} is damaged")
        return data

    with ThreadPoolExecutor(8) as pool:
        return b"".join(pool.map(fetch, digests))


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    sent = []
    for day in range(3):
        for host in ("db1", "db2"):
            sent.append(backup(host, disk(host, day)))
    assert restore("db2", "/home/data.db") == disk("db2", 2)["/home/data.db"]
    print("KB sent by each backup:", [n // 1024 for n in sent])


if __name__ == "__main__":
    main()
