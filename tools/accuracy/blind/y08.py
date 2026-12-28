"""Keep a planetarium's show folder in the bucket up to date.

The domes fetch their films from the bucket. After each edit the folder is gone through and what
is new or has changed is sent. The films are large and the line is slow, so what the bucket already
holds must not be sent again. Files taken out of the folder stay in the bucket on purpose: old
shows are still on tour.
"""
import hashlib
import os
import random
import tempfile
import uuid
from pathlib import Path

import boto3
from boto3.s3.transfer import TransferConfig
from botocore.exceptions import ClientError

ENDPOINT = os.environ["AWS_ENDPOINT_URL"]
BUCKET = "demo-bucket"
PREFIX = f"y08/{uuid.uuid4().hex[:8]}/shows/"
MB = 1024 * 1024
PART = 8 * MB
# Spelled out, not left to the defaults: stored_etag() counts on these very sizes.
TRANSFER = TransferConfig(multipart_threshold=PART, multipart_chunksize=PART, max_concurrency=4)

s3 = boto3.client("s3", endpoint_url=ENDPOINT)


def stored_etag(path):
    """The ETag the file has once TRANSFER has sent it.

    Below the threshold that is its MD5. From there on it is the MD5 of the parts' MD5s, with the
    number of parts behind it.
    """
    if path.stat().st_size < PART:
        return hashlib.md5(path.read_bytes()).hexdigest()
    parts = []
    with path.open("rb") as film:
        while piece := film.read(PART):
            parts.append(hashlib.md5(piece).digest())
    return f"{hashlib.md5(b''.join(parts)).hexdigest()}-{len(parts)}"


def in_bucket():
    etags = {}
    for page in s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=PREFIX):
        for item in page.get("Contents", []):
            etags[item["Key"][len(PREFIX):]] = item["ETag"].strip('"')
    return etags


def update(folder):
    there = in_bucket()
    sent = []
    for path in sorted(p for p in folder.rglob("*") if p.is_file()):
        name = path.relative_to(folder).as_posix()
        if there.get(name) != stored_etag(path):
            s3.upload_file(str(path), BUCKET, PREFIX + name, Config=TRANSFER)
            sent.append(name)
    return sent


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError as err:
        if err.response["Error"]["Code"] not in ("BucketAlreadyOwnedByYou", "BucketAlreadyExists"):
            raise
    rng = random.Random(3)
    with tempfile.TemporaryDirectory() as tmp:
        folder = Path(tmp)
        for name, size in (("saturn/film.bin", 19 * MB), ("comets/film.bin", 8 * MB), ("saturn/sound.bin", 3 * MB)):
            (folder / name).parent.mkdir(exist_ok=True)
            (folder / name).write_bytes(rng.randbytes(size))
        (folder / "saturn/cues.txt").write_text("00:00 stars\n04:10 rings\n")
        print("first:", update(folder))
        print("nothing new:", update(folder))
        (folder / "saturn/cues.txt").write_text("00:00 stars\n04:12 rings\n")
        with (folder / "saturn/film.bin").open("r+b") as film:
            film.seek(9 * MB)
            film.write(b"new scene")
        print("after the edit:", update(folder))


if __name__ == "__main__":
    main()
