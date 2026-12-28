"""Film production: put the raw footage of finished shoots into the cheaper storage class.

Footage lies under footage/<day of shooting>/<camera>/<clip>.mxf. A clip is never changed once stored and is
at most 2 GB. After ninety days it is hardly ever opened again, but it must be kept for seven years, under the
same name, as the edit lists refer to it.
"""
import random
import uuid
from concurrent.futures import ThreadPoolExecutor
from datetime import date, timedelta

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"v03/{uuid.uuid4().hex[:8]}/"
FOOTAGE = BASE + "footage/"
TODAY = date(2026, 10, 1)
COLD_AFTER = timedelta(days=90)
SMALLEST = 128 * 1024
s3 = boto3.client("s3")


def shoots():
    """What the camera teams have stored since spring."""
    rng = random.Random(35)

    def store(clip):
        day, camera, number, size = clip
        s3.put_object(
            Bucket=BUCKET,
            Key=f"{FOOTAGE}{day}/{camera}/C{number:04}.mxf",
            Body=bytes([number]) * size,
            ContentType="application/mxf",
            Metadata={"camera": camera, "fps": "25", "reel": f"{camera}{number // 4:02}"},
        )

    clips = [
        (day, camera, number, rng.choice([90_000, 900_000, 1_400_000, 2_100_000]))
        for day in (date(2026, 4, 14), date(2026, 5, 6), date(2026, 6, 23), date(2026, 9, 17))
        for camera in ("A", "B")
        for number in range(1, 7)
    ]
    with ThreadPoolExecutor(6) as pool:
        list(pool.map(store, clips))


def cold_clips():
    """Clips old and large enough that are still in the standard class."""
    for page in s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=FOOTAGE):
        for obj in page.get("Contents", []):
            day = date.fromisoformat(obj["Key"].removeprefix(FOOTAGE).split("/")[0])
            if TODAY - day < COLD_AFTER or obj["Size"] < SMALLEST:
                continue
            if obj.get("StorageClass", "STANDARD") == "STANDARD":
                yield obj


def make_cold(obj):
    s3.copy_object(
        Bucket=BUCKET,
        Key=obj["Key"],
        CopySource={"Bucket": BUCKET, "Key": obj["Key"]},
        CopySourceIfMatch=obj["ETag"],
        StorageClass="GLACIER_IR",
    )
    return obj["Size"]


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    shoots()

    with ThreadPoolExecutor(8) as pool:
        sizes = list(pool.map(make_cold, cold_clips()))
    print(f"{len(sizes)} clips, {sum(sizes) / 1e6:.1f} MB, now in the archive class")


if __name__ == "__main__":
    main()
