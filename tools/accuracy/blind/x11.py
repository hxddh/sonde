"""Photo studio: give an album another name when the customer changes their mind.

An album is a folder, albums/<name>/, and renaming it touches every picture in it. The job runs on the studio's
one office computer, which is switched off at closing time whatever it is doing, so each renaming is first noted
under renaming/ and struck off when it is through. Only albums that are finished are renamed.
"""
import json
import random
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"x11/{uuid.uuid4().hex[:8]}/"
NOTES = BASE + "renaming/"
s3 = boto3.client("s3")


def album(name):
    return f"{BASE}albums/{name}/"


def studio_so_far():
    """Three albums, and a renaming that yesterday's closing time cut short."""
    rng = random.Random(30)
    pictures = [
        (name, number, b"\xff\xd8\xff\xe0" + rng.randbytes(rng.randrange(20_000, 60_000)))
        for name, count in (("wedding-k", 24), ("newborn-07", 11), ("team-2026", 17))
        for number in range(1, count + 1)
    ]

    def store(picture):
        name, number, content = picture
        s3.put_object(Bucket=BUCKET, Key=f"{album(name)}{number:03}.jpg", Body=content, ContentType="image/jpeg")

    with ThreadPoolExecutor(8) as pool:
        list(pool.map(store, pictures))
    s3.put_object(Bucket=BUCKET, Key=NOTES + "newborn-07.json", Body=json.dumps({"from": "newborn-07", "to": "ida"}))
    for number in range(1, 5):
        source = {"Bucket": BUCKET, "Key": f"{album('newborn-07')}{number:03}.jpg"}
        s3.copy_object(Bucket=BUCKET, Key=f"{album('ida')}{number:03}.jpg", CopySource=source)


def listing(prefix):
    keys = []
    for page in s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=prefix):
        keys += [obj["Key"] for obj in page.get("Contents", [])]
    return keys


def carry_out(note):
    """Do, or do the rest of, the renaming in a note."""
    names = json.loads(s3.get_object(Bucket=BUCKET, Key=note)["Body"].read())
    old, new = album(names["from"]), album(names["to"])
    keys = listing(old)

    def copy(key):
        s3.copy_object(Bucket=BUCKET, Key=new + key.removeprefix(old), CopySource={"Bucket": BUCKET, "Key": key})

    with ThreadPoolExecutor(8) as pool:
        list(pool.map(copy, keys))
    for at in range(0, len(keys), 1000):
        answer = s3.delete_objects(
            Bucket=BUCKET, Delete={"Objects": [{"Key": key} for key in keys[at:at + 1000]], "Quiet": True}
        )
        if answer.get("Errors"):
            raise RuntimeError(f"still in {old}: {answer['Errors'][:3]}")
    s3.delete_object(Bucket=BUCKET, Key=note)
    print(f"{names['from']} is now {names['to']} ({len(keys)} pictures moved)")


def rename(old, new):
    if s3.list_objects_v2(Bucket=BUCKET, Prefix=album(new), MaxKeys=1)["KeyCount"]:
        raise ValueError(f"there is an album {new} already")
    note = f"{NOTES}{old}.json"
    s3.put_object(Bucket=BUCKET, Key=note, Body=json.dumps({"from": old, "to": new}), ContentType="application/json")
    carry_out(note)


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    studio_so_far()

    for note in listing(NOTES):
        carry_out(note)
    rename("wedding-k", "wedding-kowalski")
    rename("team-2026", "fire-brigade-2026")


if __name__ == "__main__":
    main()
