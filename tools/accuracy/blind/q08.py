"""Mirror a local folder to a bucket on every run, sending the files that changed."""
import hashlib
import random
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
PREFIX = "q08/mirror/"
s3 = boto3.client("s3")


def make_folder(folder):
    rng = random.Random(5)
    for n in range(20):
        (folder / f"notes-{n:02d}.md").write_bytes(rng.randbytes(3000))
    for name in ("embeddings.bin", "index.bin", "vocab.bin"):
        (folder / name).write_bytes(rng.randbytes(9 * 1024 * 1024))


def remote_state():
    state = {}
    for page in s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=PREFIX):
        for item in page.get("Contents", []):
            state[item["Key"][len(PREFIX):]] = item["ETag"].strip('"')
    return state


def digest(path):
    with path.open("rb") as handle:
        return hashlib.file_digest(handle, "md5").hexdigest()


def mirror(folder):
    remote = remote_state()
    changed = [p for p in sorted(folder.iterdir()) if remote.get(p.name) != digest(p)]
    with ThreadPoolExecutor(4) as pool:
        list(pool.map(lambda p: s3.upload_file(str(p), BUCKET, PREFIX + p.name), changed))
    return len(changed), sum(p.stat().st_size for p in changed)


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    with tempfile.TemporaryDirectory() as tmp:
        folder = Path(tmp)
        make_folder(folder)
        for run in range(3):
            if run:
                (folder / "notes-00.md").write_text(f"edited before run {run}\n")
            files, size = mirror(folder)
            print("run", run, "sent", files, "files", size, "bytes")


if __name__ == "__main__":
    main()
