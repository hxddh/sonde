"""Town council: bring the public website up to date with what the departments have prepared.

The press office keeps the pages under press/, the clerk keeps minutes and by-laws under clerk/. The web server
serves www/. A page taken out by its department has to go from the website as well.
"""
import random
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"v16/{uuid.uuid4().hex[:8]}/"
DEPARTMENTS = ["press", "clerk"]
SITE = BASE + "www/"
s3 = boto3.client("s3")


def departments_write():
    rng = random.Random(1848)
    pages = [f"press/news/2026-{n:03}.html" for n in range(1, 31)]
    pages += ["press/index.html", "press/contact.html", "press/markets.html"]
    pages += [f"clerk/minutes/2026-{month:02}.html" for month in range(1, 10)]
    pages += [f"clerk/by-laws/{name}.html" for name in ("parking", "noise", "dogs", "trees")]

    def store(page):
        words = " ".join(rng.choice(["council", "square", "notice", "public"]) for _ in range(300))
        s3.put_object(
            Bucket=BUCKET,
            Key=BASE + page,
            Body=f"<!doctype html><title>{page}</title><p>{words}</p>".encode(),
            ContentType="text/html; charset=utf-8",
        )

    with ThreadPoolExecutor(8) as pool:
        list(pool.map(store, pages))


def files_under(folder):
    """Path below the folder and ETag of every file in it."""
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=folder)
    return {
        obj["Key"].removeprefix(folder): obj["ETag"]
        for page in pages
        for obj in page.get("Contents", [])
    }


def bring_up_to_date(source, target):
    """Make the target folder match the source; returns (copied, removed)."""
    wanted, present = files_under(source), files_under(target)
    changed = [path for path, etag in wanted.items() if present.get(path) != etag]
    gone = [path for path in present if path not in wanted]

    def copy(path):
        s3.copy_object(
            Bucket=BUCKET, Key=target + path, CopySource={"Bucket": BUCKET, "Key": source + path}
        )

    with ThreadPoolExecutor(8) as pool:
        list(pool.map(copy, changed))
    for at in range(0, len(gone), 1000):
        answer = s3.delete_objects(
            Bucket=BUCKET,
            Delete={"Objects": [{"Key": target + path} for path in gone[at:at + 1000]], "Quiet": True},
        )
        if answer.get("Errors"):
            raise RuntimeError(f"still on the website: {answer['Errors'][:3]}")
    return len(changed), len(gone)


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    departments_write()

    for department in DEPARTMENTS:
        copied, removed = bring_up_to_date(f"{BASE}{department}/", SITE)
        print(f"{department}: {copied} pages copied, {removed} removed")


if __name__ == "__main__":
    main()
