"""Law firm: read the scanned letters of the day and mark each with the kind of letter it is.

Letters arrive tagged with their client and how long to keep them (retention=2y or 10y); the
bucket's lifecycle rules go by that tag. The search page shows letters by their kind.
"""
import random
import uuid
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from urllib.parse import urlencode

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"t12/{uuid.uuid4().hex[:8]}/letters/2024-10-07/"
KINDS = {
    "invoice": ("amount due", "payment terms"),
    "contract": ("the parties agree", "termination clause"),
    "court": ("case number", "hearing"),
}
s3 = boto3.client("s3")


def scan_station(count):
    """The scanner in the post room: stores text and tags of each letter."""
    rng = random.Random(14)

    def store(n):
        phrases = rng.choice([*KINDS.values(), ("kind regards", "best wishes")])
        words = ["lorem", "ipsum", "dolor", "sit", "amet"] * 60
        words.insert(40, phrases[n % 2])
        s3.put_object(
            Bucket=BUCKET,
            Key=f"{BASE}letter-{n:04d}.txt",
            Body=" ".join(words),
            ContentType="text/plain; charset=utf-8",
            Tagging=urlencode({"client": f"K{n % 9:03d}", "retention": "10y" if n % 3 else "2y"}),
        )

    with ThreadPoolExecutor(6) as pool:
        list(pool.map(store, range(count)))


def kind_of(text):
    for kind, phrases in KINDS.items():
        if any(phrase in text for phrase in phrases):
            return kind
    return "other"


def mark(key):
    text = s3.get_object(Bucket=BUCKET, Key=key)["Body"].read().decode()
    kind = kind_of(text)
    s3.put_object_tagging(
        Bucket=BUCKET,
        Key=key,
        Tagging={"TagSet": [{"Key": "kind", "Value": kind}]},
    )
    return kind


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    scan_station(48)
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=BASE)
    keys = [obj["Key"] for page in pages for obj in page.get("Contents", [])]
    with ThreadPoolExecutor(8) as pool:
        kinds = Counter(pool.map(mark, keys))
    print("marked", len(keys), "letters:", dict(kinds.most_common()))


if __name__ == "__main__":
    main()
