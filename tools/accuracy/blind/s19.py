"""Join yesterday's sensor segments into one daily file, inside S3.

The recorder starts a new segment once one has passed 5 MB, so only the last can be smaller.
Segments expire by a lifecycle rule a week later.
"""
import random
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timedelta, timezone

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
MIN_PART = 5 * 1024 * 1024
s3 = boto3.client("s3")


def record(day):
    """Yesterday's recorder: lines of fixed length, cut into segments."""
    block = b"".join(b"%08d,%06d\n" % (n, random.Random(n).randint(0, 999999)) for n in range(4096))
    sizes = [MIN_PART // len(block) + 1] * 4 + [3]
    for n, blocks in enumerate(sizes):
        s3.put_object(Bucket=BUCKET, Key=f"s19/segments/{day}/{n:04d}.csv", Body=block * blocks)


def drop_stale_uploads(key):
    """Uploads that a killed run left open; one of today may still be at work."""
    limit = datetime.now(timezone.utc) - timedelta(days=1)
    pages = s3.get_paginator("list_multipart_uploads").paginate(Bucket=BUCKET, Prefix=key)
    for page in pages:
        for upload in page.get("Uploads", []):
            if upload["Key"] == key and upload["Initiated"] < limit:
                s3.abort_multipart_upload(Bucket=BUCKET, Key=key, UploadId=upload["UploadId"])


def join(segments, target):
    if any(s["Size"] < MIN_PART for s in segments[:-1]):
        raise ValueError("a segment before the last is under 5 MB")
    upload = s3.create_multipart_upload(Bucket=BUCKET, Key=target, ContentType="text/csv")
    ref = {"Bucket": BUCKET, "Key": target, "UploadId": upload["UploadId"]}

    def part(item):
        number, segment = item
        answer = s3.upload_part_copy(
            **ref,
            PartNumber=number,
            CopySource={"Bucket": BUCKET, "Key": segment["Key"]},
            CopySourceIfMatch=segment["ETag"],
        )
        return {"PartNumber": number, "ETag": answer["CopyPartResult"]["ETag"]}

    try:
        with ThreadPoolExecutor(4) as pool:
            parts = list(pool.map(part, enumerate(segments, 1)))
        s3.complete_multipart_upload(**ref, MultipartUpload={"Parts": parts})
    except BaseException:
        s3.abort_multipart_upload(**ref)
        raise


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    day = (datetime.now(timezone.utc) - timedelta(days=1)).strftime("%Y-%m-%d")
    record(day)
    target = f"s19/daily/{day}.csv"
    drop_stale_uploads(target)
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=f"s19/segments/{day}/")
    segments = [o for page in pages for o in page.get("Contents", [])]
    join(segments, target)
    print(f"joined {len(segments)} segments, {sum(s['Size'] for s in segments) / 1e6:.1f} MB")


if __name__ == "__main__":
    main()
