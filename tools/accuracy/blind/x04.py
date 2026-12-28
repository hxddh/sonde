"""Court registry: filed documents go through two checks before a clerk may open them.

One check looks for harmful content, the other whether the text can be read by a screen reader. They are services
of two different makers, start on a document as soon as it is filed, and note their verdict as a tag on it, next
to the tags it was filed with. A document with both verdicts is released.
"""
import random
import time
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"x04/{uuid.uuid4().hex[:8]}/"
FILED = BASE + "filed/"
s3 = boto3.client("s3")


def file_documents():
    rng = random.Random(12)
    keys = []
    for n in range(40):
        key = f"{FILED}2026-{n:05}.pdf"
        s3.put_object(
            Bucket=BUCKET,
            Key=key,
            Body=b"%PDF-1.7\n" + rng.randbytes(rng.randrange(5_000, 40_000)),
            ContentType="application/pdf",
            Tagging=f"chamber={rng.randrange(1, 9)}&retention=30y",
        )
        keys.append(key)
    return keys


def tags_of(key):
    answer = s3.get_object_tagging(Bucket=BUCKET, Key=key)
    return {tag["Key"]: tag["Value"] for tag in answer["TagSet"]}


def note(key, name, verdict):
    """Add a verdict to the tags the document has."""
    tags = tags_of(key)
    tags[name] = verdict
    s3.put_object_tagging(
        Bucket=BUCKET,
        Key=key,
        Tagging={"TagSet": [{"Key": k, "Value": v} for k, v in tags.items()]},
    )


def check_harmful(key):
    content = s3.get_object(Bucket=BUCKET, Key=key)["Body"].read()
    time.sleep(len(content) / 4_000_000)
    note(key, "harmful", "yes" if b"/JavaScript" in content else "no")


def check_readable(key):
    content = s3.get_object(Bucket=BUCKET, Key=key)["Body"].read()
    time.sleep(len(content) / 3_000_000)
    note(key, "readable", "yes" if content.startswith(b"%PDF-1.7") else "no")


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    keys = file_documents()

    with ThreadPoolExecutor(8) as pool:
        running = []
        for key in keys:
            running.append(pool.submit(check_harmful, key))
            running.append(pool.submit(check_readable, key))
        for check in running:
            check.result()

        tagged = dict(zip(keys, pool.map(tags_of, keys)))
    released = [key for key, tags in tagged.items() if tags.get("harmful") == "no" and "readable" in tags]
    print(f"{len(keys)} documents checked, {len(released)} released to the clerks")


if __name__ == "__main__":
    main()
