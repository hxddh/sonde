"""Send shelf labels to the shops of a supermarket chain.

Head office keeps one small file per article with the text and the price as the label shows them.
The labels in the shops fetch their file from the bucket. Prices change several times a day, and
this job then brings the bucket in line with the folder, sending only the files that differ.
"""
import os
import random
import tempfile
import uuid
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import boto3
from botocore.exceptions import ClientError

ENDPOINT = os.environ["AWS_ENDPOINT_URL"]
BUCKET = "demo-bucket"
PREFIX = f"y09/{uuid.uuid4().hex[:8]}/labels/"
ARTICLES = ["oat milk 1 l", "rye bread 750 g", "butter 250 g", "pears 1 kg", "espresso 500 g", "soap", "rice 1 kg"]

s3 = boto3.client("s3", endpoint_url=ENDPOINT)


def write_label(folder, number, text, cents):
    (folder / f"{number:06d}.lbl").write_text(f"{text:<24}|{cents // 100:>4}.{cents % 100:02d} EUR\n")


def on_shelf():
    """What the bucket holds: name and size of each label file."""
    return {
        item["Key"][len(PREFIX):]: item["Size"]
        for page in s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=PREFIX)
        for item in page.get("Contents", [])
    }


def send(path):
    s3.put_object(
        Bucket=BUCKET,
        Key=PREFIX + path.name,
        Body=path.read_bytes(),
        ContentType="text/plain; charset=utf-8",
        CacheControl="no-cache",
    )


def bring_in_line(folder):
    there = on_shelf()
    local = {path.name: path for path in folder.glob("*.lbl")}
    changed = [path for name, path in local.items() if there.get(name) != path.stat().st_size]
    gone = [name for name in there if name not in local]
    with ThreadPoolExecutor(8) as pool:
        list(pool.map(send, changed))
    for name in gone:
        s3.delete_object(Bucket=BUCKET, Key=PREFIX + name)
    return len(changed), len(gone)


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError as err:
        if err.response["Error"]["Code"] not in ("BucketAlreadyOwnedByYou", "BucketAlreadyExists"):
            raise
    rng = random.Random(5)
    with tempfile.TemporaryDirectory() as tmp:
        folder = Path(tmp)
        for number in range(80):
            write_label(folder, number, ARTICLES[number % len(ARTICLES)], rng.randrange(89, 1499))
        print("morning: %d sent, %d removed" % bring_in_line(folder))

        # The offers of the afternoon: new prices, one article new, one no longer sold.
        for number in range(0, 80, 6):
            write_label(folder, number, ARTICLES[number % len(ARTICLES)], rng.randrange(59, 899))
        write_label(folder, 80, "strawberries 500 g", 349)
        (folder / "000017.lbl").unlink()
        print("afternoon: %d sent, %d removed" % bring_in_line(folder))


if __name__ == "__main__":
    main()
