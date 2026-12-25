"""Mirror a local folder to S3; run by cron every few minutes."""
import hashlib
import os
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
PREFIX = "p04/mirror/"
s3 = boto3.client("s3")


def remote_state():
    state = {}
    for page in s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=PREFIX):
        for obj in page.get("Contents", []):
            state[obj["Key"][len(PREFIX):]] = obj["ETag"].strip('"')
    return state


def md5(path):
    with open(path, "rb") as f:
        return hashlib.file_digest(f, "md5").hexdigest()


def sync(folder):
    remote = remote_state()
    changed = [p for p in sorted(folder.iterdir()) if remote.get(p.name) != md5(p)]
    with ThreadPoolExecutor(4) as pool:
        list(pool.map(lambda p: s3.upload_file(str(p), BUCKET, PREFIX + p.name), changed))
    return [p.name for p in changed]


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    with tempfile.TemporaryDirectory() as tmp:
        folder = Path(tmp)
        for i in range(3):
            (folder / f"video-{i}.bin").write_bytes(os.urandom(9_500_000))
        for i in range(15):
            (folder / f"note-{i:02d}.txt").write_bytes(os.urandom(20_000))
        for run in range(5):
            # someone edits one note between runs
            (folder / f"note-{run:02d}.txt").write_text(f"edited before run {run}\n" * 50)
            print("run", run, "sent", sync(folder))


main()
