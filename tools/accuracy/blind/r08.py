"""Send a disk image over a bad link: an upload that breaks is taken up where it stopped."""
import hashlib
import random
import time
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import BotoCoreError, ClientError

BUCKET = "demo-bucket"
PART = 5 * 1024 * 1024
s3 = boto3.client("s3")


class LinkDown(Exception):
    pass


class Link:
    """The modem line; it drops once, at the given part."""

    def __init__(self, drops_at):
        self.drops_at = drops_at

    def check(self, number):
        if number == self.drops_at:
            self.drops_at = None
            raise LinkDown(number)


def stored(key):
    try:
        s3.head_object(Bucket=BUCKET, Key=key)
        return True
    except ClientError as err:
        if err.response["ResponseMetadata"]["HTTPStatusCode"] == 404:
            return False
        raise


def open_uploads(key):
    pages = s3.get_paginator("list_multipart_uploads").paginate(Bucket=BUCKET, Prefix=key)
    found = [u for page in pages for u in page.get("Uploads", []) if u["Key"] == key]
    return [u["UploadId"] for u in sorted(found, key=lambda u: u["Initiated"])]


def parts_sent(key, upload_id):
    pages = s3.get_paginator("list_parts").paginate(Bucket=BUCKET, Key=key, UploadId=upload_id)
    return {p["PartNumber"]: p["ETag"].strip('"') for page in pages for p in page.get("Parts", [])}


def drop_uploads(key):
    for upload_id in open_uploads(key):
        try:
            s3.abort_multipart_upload(Bucket=BUCKET, Key=key, UploadId=upload_id)
        except ClientError as err:
            if err.response["Error"]["Code"] != "NoSuchUpload":
                raise


def send(image, key, link):
    waiting = open_uploads(key)
    if waiting:
        upload_id = waiting[-1]
    else:
        upload_id = s3.create_multipart_upload(Bucket=BUCKET, Key=key)["UploadId"]
    have = parts_sent(key, upload_id)

    def part(number):
        data = image[(number - 1) * PART:number * PART]
        etag = hashlib.md5(data).hexdigest()
        if have.get(number) != etag:
            link.check(number)
            etag = s3.upload_part(
                Bucket=BUCKET, Key=key, UploadId=upload_id, PartNumber=number, Body=data
            )["ETag"]
        return {"PartNumber": number, "ETag": etag}

    count = -(-len(image) // PART)
    with ThreadPoolExecutor(4) as pool:
        parts = list(pool.map(part, range(1, count + 1)))
    s3.complete_multipart_upload(
        Bucket=BUCKET, Key=key, UploadId=upload_id, MultipartUpload={"Parts": parts}
    )


def archive(image, link, tries=5):
    # the name holds the content's hash: an open upload under it is always of this image
    key = f"r08/images/{hashlib.sha256(image).hexdigest()}.img"
    for attempt in range(1, tries + 1):
        if stored(key):
            break
        try:
            send(image, key, link)
            break
        except (LinkDown, BotoCoreError) as err:
            print(f"attempt {attempt} broke off: {err!r}")
        except ClientError as err:
            # NoSuchUpload: another copy of this program closed the upload, look again
            if err.response["Error"]["Code"] != "NoSuchUpload":
                raise
        time.sleep(attempt * 0.5)
    else:
        if not stored(key):
            drop_uploads(key)
            raise RuntimeError(f"{key} not sent after {tries} attempts")
    drop_uploads(key)
    return key


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    image = random.Random(8).randbytes(4 * PART + 700_000)
    key = archive(image, Link(drops_at=3))
    size = s3.head_object(Bucket=BUCKET, Key=key)["ContentLength"]
    print("archived", size, "bytes, complete:", size == len(image))


if __name__ == "__main__":
    main()
