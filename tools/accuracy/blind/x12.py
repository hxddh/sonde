"""University archive: do the files that institutes hand in have the format their name says?

Every known format can be told by its first bytes. The archivists get a list of the files that are something else
or empty, and settle them with the institute before anything is taken over.
"""
import csv
import io
import random
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"x12/{uuid.uuid4().hex[:8]}/"
HANDED_IN = BASE + "handed-in/"
BEGINNINGS = {
    "pdf": [b"%PDF-"],
    "tif": [b"II*\0", b"MM\0*"],
    "png": [b"\x89PNG\r\n\x1a\n"],
    "jpg": [b"\xff\xd8\xff"],
    "zip": [b"PK\x03\x04", b"PK\x05\x06"],
    "wav": [b"RIFF"],
}
LONGEST = max(len(start) for starts in BEGINNINGS.values() for start in starts)
s3 = boto3.client("s3")


def hand_in():
    """What the institutes have uploaded this month, with the usual slips."""
    rng = random.Random(1386)
    files = []
    for number in range(110):
        kind = real = rng.choice(list(BEGINNINGS))
        if rng.random() < 0.08:
            real = rng.choice(list(BEGINNINGS))
        content = BEGINNINGS[real][0] + rng.randbytes(rng.randrange(30_000, 200_000))
        if rng.random() < 0.05:
            content = b""
        files.append((f"{HANDED_IN}{rng.choice(['physics', 'history', 'law'])}/{number:04}.{kind}", content))
    with ThreadPoolExecutor(8) as pool:
        list(pool.map(lambda file: s3.put_object(Bucket=BUCKET, Key=file[0], Body=file[1]), files))


def handed_in():
    for page in s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=HANDED_IN):
        for obj in page.get("Contents", []):
            yield obj["Key"]


def beginning(key):
    try:
        answer = s3.get_object(Bucket=BUCKET, Key=key, Range=f"bytes=0-{LONGEST - 1}")
    except ClientError as error:
        if error.response["Error"]["Code"] == "InvalidRange":
            return b""
        raise
    return answer["Body"].read()


def examine(key):
    """(key, format by name, format by content)"""
    start = beginning(key)
    named = key.rpartition(".")[2].lower()
    if not start:
        return key, named, "empty"
    for kind, starts in BEGINNINGS.items():
        if start.startswith(tuple(starts)):
            return key, named, kind
    return key, named, "unknown"


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    hand_in()

    with ThreadPoolExecutor(12) as pool:
        examined = list(pool.map(examine, handed_in()))
    doubtful = [row for row in examined if row[1] != row[2]]

    table = io.StringIO()
    writer = csv.writer(table)
    writer.writerow(["file", "by name", "by content"])
    writer.writerows((key.removeprefix(HANDED_IN), named, found) for key, named, found in doubtful)
    s3.put_object(Bucket=BUCKET, Key=BASE + "doubtful.csv", Body=table.getvalue(), ContentType="text/csv")
    print(f"{len(examined)} files examined, {len(doubtful)} doubtful")


if __name__ == "__main__":
    main()
