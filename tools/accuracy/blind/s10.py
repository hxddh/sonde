"""Roll a closed day of audit events, one small object each, into one compressed archive."""
import gzip
import json
import random
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.config import Config
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
DAYS = ["2024-05-12", "2024-05-13"]
s3 = boto3.client("s3", config=Config(max_pool_connections=12))
pool = ThreadPoolExecutor(12)


def emit(day, n):
    """The services: each event is written once, under an id of its own."""
    rng = random.Random(f"{day}{n}")
    event = {"actor": f"u{rng.randint(1, 40)}", "action": rng.choice(["login", "read", "grant"]), "n": n}
    name = uuid.uuid5(uuid.NAMESPACE_OID, f"{day}/{n}").hex
    s3.put_object(Bucket=BUCKET, Key=f"s10/events/{day}/{name}.json", Body=json.dumps(event))


def list_events(day):
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=f"s10/events/{day}/")
    return [o["Key"] for page in pages for o in page.get("Contents", [])]


def fetch(key):
    try:
        return s3.get_object(Bucket=BUCKET, Key=key)["Body"].read()
    except s3.exceptions.NoSuchKey:
        return None  # another run has archived it meanwhile


def read_archive(key):
    body = fetch(key)
    if body is None:
        return None
    return [json.loads(line) for line in gzip.decompress(body).splitlines()]


def write_archive(key, events):
    lines = [json.dumps({"from": k, "event": json.loads(b)}) for k, b in events if b is not None]
    try:
        s3.put_object(
            Bucket=BUCKET,
            Key=key,
            Body=gzip.compress("\n".join(lines).encode()),
            ContentType="application/gzip",
            IfNoneMatch="*",
        )
    except ClientError as err:
        if err.response["Error"]["Code"] != "PreconditionFailed":
            raise


def roll(day):
    archive = f"s10/archive/{day}.jsonl.gz"
    stored = read_archive(archive)
    if stored is None:
        keys = list_events(day)
        if not keys:
            return 0, 0
        write_archive(archive, zip(keys, pool.map(fetch, keys)))
        stored = read_archive(archive)

    # Only what the stored archive holds may go; an event that came late stays where it is.
    held = {line["from"] for line in stored}
    present = list_events(day)
    gone = [k for k in present if k in held]
    for i in range(0, len(gone), 1000):
        batch = [{"Key": k} for k in gone[i:i + 1000]]
        answer = s3.delete_objects(Bucket=BUCKET, Delete={"Objects": batch, "Quiet": True})
        if answer.get("Errors"):
            raise RuntimeError(f"not deleted: {answer['Errors'][:3]}")
    return len(gone), len(present) - len(gone)


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    list(pool.map(lambda i: emit(*i), [(d, n) for d in DAYS for n in range(90)]))
    for day in DAYS:
        rolled, late = roll(day)
        print(f"{day}: {rolled} events rolled up, {late} late ones left in place")
    pool.shutdown()


if __name__ == "__main__":
    main()
