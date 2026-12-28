"""Help line: make copies of yesterday's chats without personal details, for the university's study.

The copies go to a folder that the university can read. It starts on a day when it finds READY there.
"""
import json
import random
import re
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"u20/{uuid.uuid4().hex[:8]}/"
DAY = "2026-01-19"
CHATS = f"{BASE}chats/{DAY}/"
STUDY = f"{BASE}study/{DAY}/"

MAIL = re.compile(r"[\w.+-]+@[\w-]+\.[\w.]+")
PHONE = re.compile(r"\+?\d[\d ]{7,}\d")
s3 = boto3.client("s3")


def yesterdays_chats(count):
    rng = random.Random(119)
    small_talk = ["I cannot sleep.", "Thank you for listening.", "It has been a long week.", "Who can I call?"]

    def chat(n):
        lines = [rng.choice(small_talk) for _ in range(rng.randrange(150, 500))]
        lines[3] = f"You can write to me at caller{n}@example.org"
        lines[-2] = f"My number is +44 20 7946 {n:04}"
        return f"{CHATS}{n:05}.json", {"chat": n, "caller": f"Caller {n}", "lines": lines}

    def store(entry):
        key, content = entry
        s3.put_object(Bucket=BUCKET, Key=key, Body=json.dumps(content), ContentType="application/json")

    with ThreadPoolExecutor(8) as pool:
        list(pool.map(store, [chat(n) for n in range(count)]))


def without_details(chat):
    lines = [PHONE.sub("[phone]", MAIL.sub("[mail]", line)) for line in chat["lines"]]
    return {"chat": chat["chat"], "lines": lines}


def make_copy(key):
    """Store the study's copy of one chat. Returns how many lines were changed."""
    chat = json.loads(s3.get_object(Bucket=BUCKET, Key=key)["Body"].read())
    cleaned = without_details(chat)
    s3.put_object(
        Bucket=BUCKET,
        Key=STUDY + key.removeprefix(CHATS),
        Body=json.dumps(cleaned),
        ContentType="application/json",
    )
    return sum(before != after for before, after in zip(chat["lines"], cleaned["lines"]))


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    yesterdays_chats(130)

    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=CHATS)
    keys = [obj["Key"] for page in pages for obj in page.get("Contents", [])]
    with ThreadPoolExecutor(8) as pool:
        changed = list(pool.map(make_copy, keys))
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{STUDY}READY",
        Body=json.dumps({"day": DAY, "chats": len(keys)}),
        ContentType="application/json",
    )
    print(f"{len(keys)} chats copied for the study, {sum(changed)} lines changed")


if __name__ == "__main__":
    main()
