"""Make the renditions of newly uploaded product photos."""
import hashlib
from concurrent.futures import ThreadPoolExecutor, wait

import boto3

ORIGINALS = "demo-bucket"
RENDITIONS = {
    "thumb": ("demo-bucket", 16),
    "web": ("demo-bucket", 4),
    "print": ("demo-bucket-print", 1),
}
s3 = boto3.client("s3")


def seed():
    for n in range(1, 7):
        pixels = hashlib.sha256(str(n).encode()).digest() * 1024
        s3.put_object(
            Bucket=ORIGINALS,
            Key=f"photos/original/P{n:04d}.raw",
            Body=pixels,
            ContentType="application/octet-stream",
        )


def downsample(pixels, step):
    return pixels[::step]


def render(key, label):
    bucket, step = RENDITIONS[label]
    pixels = s3.get_object(Bucket=ORIGINALS, Key=key)["Body"].read()
    name = key.rsplit("/", 1)[-1]
    s3.put_object(
        Bucket=bucket,
        Key=f"photos/{label}/{name}",
        Body=downsample(pixels, step),
        ContentType="application/octet-stream",
        CacheControl="max-age=86400",
    )


def main():
    seed()
    listing = s3.list_objects_v2(Bucket=ORIGINALS, Prefix="photos/original/")
    photos = [item["Key"] for item in listing.get("Contents", [])]
    jobs = []
    with ThreadPoolExecutor(max_workers=4) as pool:
        for key in photos:
            for label in RENDITIONS:
                jobs.append(pool.submit(render, key, label))
        wait(jobs)
    print(f"{len(photos)} photos, {len(jobs)} renditions made")


if __name__ == "__main__":
    main()
