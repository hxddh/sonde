"""Law firm: file the scanned contracts of closed matters by year of closing instead of by client.

The scans have to be kept for ten years and are hardly ever opened. A scan never changes once stored.
"""
import random
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"u11/{uuid.uuid4().hex[:8]}/"
OLD = BASE + "closed/by-client/"
NEW = BASE + "closed/by-year/"
CLIENTS = ["abbott", "carver", "dunmore", "ellery", "finch"]
s3 = boto3.client("s3")


def archive_of_the_past():
    """The scans as the office has stored them over the years."""
    rng = random.Random(77)
    scans = []
    for client in CLIENTS:
        for matter in range(rng.randrange(8, 16)):
            year = rng.randrange(2017, 2026)
            scans.append((client, year, matter, rng.randrange(180_000, 420_000)))

    def store(scan):
        client, year, matter, size = scan
        s3.put_object(
            Bucket=BUCKET,
            Key=f"{OLD}{client}/{year}-{matter:03}.pdf",
            Body=b"%PDF-1.6\n" + bytes([matter]) * size,
            ContentType="application/pdf",
            Metadata={"client": client, "closed": str(year)},
            StorageClass="GLACIER_IR",
        )

    with ThreadPoolExecutor(8) as pool:
        list(pool.map(store, scans))


def new_key(key):
    client, name = key.removeprefix(OLD).split("/")
    year, matter = name.split("-")
    return f"{NEW}{year}/{client}-{matter}"


def refile(key):
    s3.copy_object(
        Bucket=BUCKET,
        Key=new_key(key),
        CopySource={"Bucket": BUCKET, "Key": key},
    )
    return key


def remove(keys):
    for at in range(0, len(keys), 1000):
        answer = s3.delete_objects(
            Bucket=BUCKET,
            Delete={"Objects": [{"Key": key} for key in keys[at:at + 1000]], "Quiet": True},
        )
        if answer.get("Errors"):
            raise RuntimeError(f"not removed: {answer['Errors'][:3]}")


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    archive_of_the_past()

    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=OLD)
    scans = [obj for page in pages for obj in page.get("Contents", [])]
    with ThreadPoolExecutor(8) as pool:
        refiled = list(pool.map(refile, [obj["Key"] for obj in scans]))
    remove(refiled)

    megabytes = sum(obj["Size"] for obj in scans) / 1e6
    print(f"{len(refiled)} scans ({megabytes:.1f} MB) are now filed by year")


if __name__ == "__main__":
    main()
