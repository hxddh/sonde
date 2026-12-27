"""Bird cameras: make a half-size preview of every picture in a session's folder.

Pictures are plain 8-bit PGM files. The viewer shows previews at up to 80 pixels as they are.
"""
import random
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
SESSION = f"t17/{uuid.uuid4().hex[:8]}/sessions/heron-nest/"
SMALL_ENOUGH = 80
PAGE = 25
s3 = boto3.client("s3")


def pgm(width, height, pixels):
    return b"P5 %d %d 255\n" % (width, height) + pixels


def camera(count):
    """The pictures of one session, as the camera names them."""
    rng = random.Random(6)

    def store(n):
        s3.put_object(
            Bucket=BUCKET,
            Key=f"{SESSION}IMG_{n:04d}.pgm",
            Body=pgm(320, 240, rng.randbytes(320 * 240)),
            ContentType="image/x-portable-graymap",
        )

    with ThreadPoolExecutor(4) as pool:
        list(pool.map(store, range(count)))


def halve(data):
    """Half the size in both directions; None if the picture is small enough already."""
    header, pixels = data.split(b"\n", 1)
    width, height = map(int, header.split()[1:3])
    if width <= SMALL_ENOUGH:
        return None
    rows = (pixels[y * width:(y + 1) * width:2] for y in range(0, height, 2))
    return pgm(width // 2, height // 2, b"".join(rows))


def preview(key):
    folder, name = key.rsplit("/", 1)
    small = halve(s3.get_object(Bucket=BUCKET, Key=key)["Body"].read())
    if small is None:
        return 0
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{folder}/preview_{name}",
        Body=small,
        ContentType="image/x-portable-graymap",
    )
    return 1


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    camera(70)
    pages = s3.get_paginator("list_objects_v2").paginate(
        Bucket=BUCKET, Prefix=SESSION, PaginationConfig={"PageSize": PAGE}
    )
    made = 0
    with ThreadPoolExecutor(8) as pool:
        for page in pages:
            made += sum(pool.map(preview, [obj["Key"] for obj in page.get("Contents", [])]))
            print("previews made:", made)


if __name__ == "__main__":
    main()
