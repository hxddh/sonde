"""Hiking club: members send in the pictures of a tour, many of them more than once.

Of pictures with the same content the first one received is kept and the others are removed. Links on the club's
pages go by picture name; the page server looks a missing name up in the lists under same-as/. Pictures are
stored with a plain PUT, at most 5 MB each, and are never changed.
"""
import json
import random
import uuid
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"v11/{uuid.uuid4().hex[:8]}/"
PICTURES = BASE + "pictures/"
s3 = boto3.client("s3")


def members_send():
    rng = random.Random(3798)
    shots = [b"\xff\xd8\xff\xe1" + rng.randbytes(rng.randrange(30_000, 70_000)) for _ in range(60)]

    def send(picture):
        member, number, shot = picture
        s3.put_object(
            Bucket=BUCKET,
            Key=f"{PICTURES}{member}/IMG_{number:04}.jpg",
            Body=shot,
            ContentType="image/jpeg",
        )

    for member in ("aline", "bero", "cem", "dorte"):
        chosen = rng.sample(shots, 35)
        with ThreadPoolExecutor(8) as pool:
            list(pool.map(send, [(member, number, shot) for number, shot in enumerate(chosen)]))


def same_content():
    """Groups of pictures with the same content, the first received in front."""
    groups = defaultdict(list)
    for page in s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=PICTURES):
        for obj in page.get("Contents", []):
            groups[obj["ETag"], obj["Size"]].append(obj)
    for group in groups.values():
        if len(group) > 1:
            yield sorted(group, key=lambda obj: (obj["LastModified"], obj["Key"]))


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
    members_send()

    same_as, saved = {}, 0
    for first, *others in same_content():
        for obj in others:
            same_as[obj["Key"].removeprefix(PICTURES)] = first["Key"].removeprefix(PICTURES)
            saved += obj["Size"]
    if not same_as:
        print("no picture is there twice")
        return
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{BASE}same-as/{uuid.uuid4().hex}.json",
        Body=json.dumps(same_as, indent=1),
        ContentType="application/json",
    )
    remove([PICTURES + name for name in same_as])
    print(f"{len(same_as)} pictures were there already, {saved / 1e6:.1f} MB freed")


if __name__ == "__main__":
    main()
