"""Camera import: copy a memory card to the photo library, leaving out what is there already."""
import hashlib
import random
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
LIBRARY = "s18/library/"
s3 = boto3.client("s3")


def photo(n):
    return b"\xff\xd8\xff\xe0" + random.Random(n).randbytes(6000)


def library_key(data):
    """Photos are filed under their content, so a renamed copy is the same photo."""
    return f"{LIBRARY}{hashlib.sha256(data).hexdigest()}.jpg"


def store(data):
    s3.put_object(Bucket=BUCKET, Key=library_key(data), Body=data, ContentType="image/jpeg")


def seed_library(count):
    with ThreadPoolExecutor(10) as pool:
        list(pool.map(store, map(photo, range(count))))


def seed_card(folder):
    for n in range(240, 300):
        (folder / f"DSC{n:05d}.JPG").write_bytes(photo(n))


def in_library(key):
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=LIBRARY)
    for page in pages:
        for obj in page.get("Contents", []):
            if obj["Key"] == key:
                return True
    return False


def import_card(folder):
    copied = skipped = 0
    for path in sorted(folder.glob("*.JPG")):
        data = path.read_bytes()
        if in_library(library_key(data)):
            skipped += 1
            continue
        store(data)
        copied += 1
    return copied, skipped


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    seed_library(280)
    with tempfile.TemporaryDirectory() as tmp:
        card = Path(tmp)
        seed_card(card)
        copied, skipped = import_card(card)
    print(f"imported {copied} photos, {skipped} were there already")


if __name__ == "__main__":
    main()
