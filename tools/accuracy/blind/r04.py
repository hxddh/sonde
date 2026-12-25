"""File approved uploads into the media library under year/month/album."""
import random
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
ALBUMS = ["harbour", "wedding", "alps"]

s3 = boto3.resource("s3")
bucket = s3.Bucket(BUCKET)


def seed(n):
    rng = random.Random(n)
    bucket.put_object(
        Key=f"r04/uploads/IMG_{n:04d}.jpg",
        Body=b"\xff\xd8\xff\xe0" + rng.randbytes(rng.randint(500, 800) * 1024),
        ContentType="image/jpeg",
        Metadata={
            "album": ALBUMS[n % 3],
            "taken": f"2024-{1 + n % 6:02d}-{1 + n % 27:02d}",
            "approved": "yes" if n % 6 else "no",
        },
    )


def file_away(summary):
    photo = summary.Object()
    meta = photo.metadata
    if meta["approved"] != "yes":
        return None
    year, month, _ = meta["taken"].split("-")
    name = photo.key.rsplit("/", 1)[1]
    target = bucket.Object(f"r04/library/{year}/{month}/{meta['album']}/{name}")
    data = photo.get()["Body"].read()
    target.put(Body=data, ContentType=photo.content_type, Metadata=meta)
    photo.delete()
    return target.key


def main():
    try:
        bucket.create()
    except ClientError:
        pass
    with ThreadPoolExecutor(6) as pool:
        list(pool.map(seed, range(30)))
        waiting = list(bucket.objects.filter(Prefix="r04/uploads/"))
        filed = [key for key in pool.map(file_away, waiting) if key]
    print(f"{len(filed)} of {len(waiting)} uploads filed, e.g. {filed[0]}")


if __name__ == "__main__":
    main()
