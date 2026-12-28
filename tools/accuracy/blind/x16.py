"""Second-hand shop: remove what is left of articles that were sold or withdrawn.

An article's photo is photos/<article>.jpg. The image server makes previews from it when a page first asks for
them, in the sizes and formats below, for articles on sale only. Article numbers are never given out again.
"""
import json
import random
import uuid
from concurrent.futures import ThreadPoolExecutor
from itertools import product

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"x16/{uuid.uuid4().hex[:8]}/"
WIDTHS = (160, 480, 1200)
FORMATS = ("jpg", "webp", "avif")
GONE = BASE + "gone/2026-11-20.json"
s3 = boto3.client("s3")


def photo(article):
    return f"{BASE}photos/{article}.jpg"


def previews(article):
    return [f"{BASE}previews/{width}/{article}.{kind}" for width, kind in product(WIDTHS, FORMATS)]


def shop_so_far():
    """Photos, the previews visitors have caused, and today's list from the till."""
    rng = random.Random(400)
    articles = [f"a{number:06}" for number in rng.sample(range(100_000), 180)]
    objects = []
    for article in articles:
        objects.append((photo(article), rng.randrange(20_000, 50_000)))
        for key in previews(article):
            if rng.random() < 0.3:
                objects.append((key, rng.randrange(1_000, 9_000)))
    with ThreadPoolExecutor(8) as pool:
        list(pool.map(lambda new: s3.put_object(Bucket=BUCKET, Key=new[0], Body=bytes(new[1])), objects))
    s3.put_object(
        Bucket=BUCKET,
        Key=GONE,
        Body=json.dumps(rng.sample(articles, 130)),
        ContentType="application/json",
    )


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
    shop_so_far()

    gone = json.loads(s3.get_object(Bucket=BUCKET, Key=GONE)["Body"].read())
    keys = []
    for article in gone:
        keys.append(photo(article))
        keys += previews(article)
    remove(keys)
    print(f"{len(gone)} articles cleared, up to {len(keys)} files")


if __name__ == "__main__":
    main()
