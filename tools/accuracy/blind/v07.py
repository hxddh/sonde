"""Community radio: record what goes on air, straight from the studio feed to the archive.

The recorder is a small box without a disk, one for each studio. A recording that was cut off, by a power cut
say, is kept as far as it goes.
"""
import time
import uuid

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"v07/{uuid.uuid4().hex[:8]}/"
STUDIO = "studio-1"
PART = 5 * 1024 * 1024
s3 = boto3.client("s3")


def feed(seconds, rate=4_000_000, step=0.05):
    """Sound from the desk, as it comes."""
    block = bytes(range(256)) * int(rate * step / 256)
    for _ in range(int(seconds / step)):
        time.sleep(step)
        yield block


def finish(key, upload):
    """Make an object of the parts that S3 holds for this upload."""
    pages = s3.get_paginator("list_parts").paginate(Bucket=BUCKET, Key=key, UploadId=upload)
    parts = [
        {"PartNumber": part["PartNumber"], "ETag": part["ETag"]}
        for page in pages
        for part in page.get("Parts", [])
    ]
    if not parts:
        s3.abort_multipart_upload(Bucket=BUCKET, Key=key, UploadId=upload)
        return 0
    s3.complete_multipart_upload(
        Bucket=BUCKET, Key=key, UploadId=upload, MultipartUpload={"Parts": parts}
    )
    return len(parts)


def finish_cut_off():
    """Close what this studio's recorder had open when it stopped."""
    pages = s3.get_paginator("list_multipart_uploads").paginate(
        Bucket=BUCKET, Prefix=f"{BASE}{STUDIO}/"
    )
    for upload in [upload for page in pages for upload in page.get("Uploads", [])]:
        parts = finish(upload["Key"], upload["UploadId"])
        print(f"{upload['Key'].removeprefix(BASE)}: cut off, {parts} parts kept")


def begin(start):
    key = f"{BASE}{STUDIO}/{start}.pcm"
    answer = s3.create_multipart_upload(
        Bucket=BUCKET, Key=key, ContentType="audio/L16", Metadata={"studio": STUDIO, "start": start}
    )
    return key, answer["UploadId"]


def send(key, upload, number, data):
    s3.upload_part(Bucket=BUCKET, Key=key, UploadId=upload, PartNumber=number, Body=data)


def record(start, sound):
    key, upload = begin(start)
    waiting = bytearray()
    number = 1
    for block in sound:
        waiting += block
        while len(waiting) >= PART:
            send(key, upload, number, bytes(waiting[:PART]))
            del waiting[:PART]
            number += 1
    if waiting:
        send(key, upload, number, bytes(waiting))
    print(f"{key.removeprefix(BASE)}: {finish(key, upload)} parts")


def power_cut(start):
    """Yesterday evening: the recorder went dark in the middle of a show."""
    key, upload = begin(start)
    send(key, upload, 1, bytes(PART))


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    power_cut("2026-06-02T20-00-00")

    finish_cut_off()
    record("2026-06-03T07-00-00", feed(4.4))


if __name__ == "__main__":
    main()
