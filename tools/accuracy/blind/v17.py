"""Furniture shop: product pictures in the width a visitor's screen asks for.

The shop's staff replace pictures under originals/ whenever they like; visitors must see the new one at once.
Pictures made to size are kept under sized/, which a lifecycle rule empties after thirty days.
"""
import random
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
import numpy as np
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"v17/{uuid.uuid4().hex[:8]}/"
ORIGINALS = BASE + "originals/"
SIZED = BASE + "sized/"
WIDTHS = [200, 400, 800]
s3 = boto3.client("s3")


def to_pgm(pixels):
    height, width = pixels.shape
    return f"P5 {width} {height} 255\n".encode() + pixels.tobytes()


def from_pgm(data):
    head, pixels = data.split(b"\n", 1)
    _, width, height, _ = head.split()
    return np.frombuffer(pixels, np.uint8).reshape(int(height), int(width))


def staff_store(product, seed):
    pixels = np.random.default_rng(seed).integers(0, 256, (600, 800), np.uint8)
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{ORIGINALS}{product}.pgm",
        Body=to_pgm(pixels),
        ContentType="image/x-portable-graymap",
    )


def make(original, etag, width):
    """This version of the original at the given width; None if that is no longer there."""
    try:
        answer = s3.get_object(Bucket=BUCKET, Key=original, IfMatch=etag)
    except ClientError as err:
        if err.response["Error"]["Code"] in ("PreconditionFailed", "NoSuchKey"):
            return None
        raise
    step = 800 // width
    return to_pgm(from_pgm(answer["Body"].read())[::step, ::step])


def picture(product, width):
    """Answer a visitor's request; None if there is no such product."""
    original = f"{ORIGINALS}{product}.pgm"
    while True:
        try:
            etag = s3.head_object(Bucket=BUCKET, Key=original)["ETag"]
        except ClientError as err:
            if err.response["Error"]["Code"] == "404":
                return None
            raise
        key = f"{SIZED}{product}/{etag.strip(chr(34))}-{width}.pgm"
        try:
            return s3.get_object(Bucket=BUCKET, Key=key)["Body"].read()
        except s3.exceptions.NoSuchKey:
            pass
        data = make(original, etag, width)
        if data is not None:
            s3.put_object(Bucket=BUCKET, Key=key, Body=data, ContentType="image/x-portable-graymap")
            return data


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    products = [f"chair-{n:02}" for n in range(8)]
    for seed, product in enumerate(products):
        staff_store(product, seed)

    rng = random.Random(800)
    visits = [(rng.choice(products), rng.choice(WIDTHS)) for _ in range(120)]
    with ThreadPoolExecutor(6) as pool:
        served = [pool.submit(picture, *visit) for visit in visits[:80]]
        served.append(pool.submit(staff_store, "chair-03", 99))
        served += [pool.submit(picture, *visit) for visit in visits[80:]]
        sent = sum(len(job.result() or b"") for job in served)
    print(f"{len(visits)} pictures served, {sent / 1e6:.1f} MB")


if __name__ == "__main__":
    main()
