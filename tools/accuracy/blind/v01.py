"""Hosting company: store tonight's database dumps and thin out the old ones.

Four databases are dumped each night to dumps/<database>/<date>.sql.gz. A week of dumps is kept.
"""
import gzip
import random
import uuid
from concurrent.futures import ThreadPoolExecutor
from datetime import date, timedelta

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"v01/{uuid.uuid4().hex[:8]}/"
DUMPS = BASE + "dumps/"
DATABASES = ["billing", "customers", "mailboxes", "tickets"]
KEEP_NIGHTS = 7
TONIGHT = date(2026, 3, 19)
s3 = boto3.client("s3")


def dump(database, night):
    """The SQL text of one database, as the dump tool prints it."""
    rng = random.Random(f"{database}{night}")
    rows = [
        f"INSERT INTO {database} VALUES ({n}, '{rng.getrandbits(64):016x}', {rng.randrange(10**6)});"
        for n in range(rng.randrange(400, 900))
    ]
    return "\n".join([f"-- {database}, {night}", "BEGIN;", *rows, "COMMIT;", ""])


def store(job):
    database, night = job
    body = gzip.compress(dump(database, night).encode(), mtime=0)
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{DUMPS}{database}/{night}.sql.gz",
        Body=body,
        ContentType="application/gzip",
    )
    return len(body)


def store_night(night):
    with ThreadPoolExecutor(len(DATABASES)) as pool:
        return sum(pool.map(store, [(database, night) for database in DATABASES]))


def stored_dumps():
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=DUMPS)
    return [obj["Key"] for page in pages for obj in page.get("Contents", [])]


def thin_out():
    """Remove all but the newest dumps; returns (kept, removed)."""
    keep = KEEP_NIGHTS * len(DATABASES)
    dumps = sorted(stored_dumps(), reverse=True)
    old = dumps[keep:]
    for at in range(0, len(old), 1000):
        answer = s3.delete_objects(
            Bucket=BUCKET,
            Delete={"Objects": [{"Key": key} for key in old[at:at + 1000]], "Quiet": True},
        )
        if answer.get("Errors"):
            raise RuntimeError(f"could not remove {answer['Errors'][:3]}")
    return len(dumps) - len(old), len(old)


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    # The nights since the clean-up last ran.
    for ago in range(11, 0, -1):
        store_night(TONIGHT - timedelta(days=ago))

    size = store_night(TONIGHT)
    print(f"{TONIGHT}: {len(DATABASES)} dumps stored, {size / 1024:.0f} KB")
    kept, removed = thin_out()
    print(f"{kept} dumps kept, {removed} old ones removed")


if __name__ == "__main__":
    main()
