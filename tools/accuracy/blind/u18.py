"""Film crew: each evening the edit stations send the day's camera cards to the archive, piece by piece.

A station that was switched off in the middle leaves a half-sent card behind; those are cleared
before the next cards are sent.
"""
import random
import threading
import time
import uuid

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"u18/{uuid.uuid4().hex[:8]}/"
RUSHES = BASE + "rushes/2026-07-21/"
PIECE = 5 * 1024 * 1024
s3 = boto3.client("s3")


def card(seed, pieces):
    """Read a camera card; the reader gives a piece at a time."""
    rng = random.Random(seed)
    for n in range(pieces):
        time.sleep(0.25)
        yield rng.randbytes(1024) * (PIECE // 1024 if n < pieces - 1 else 700)


def clear_half_sent():
    """Drop uploads that were begun and never finished, so that they are not paid for."""
    cleared = 0
    pages = s3.get_paginator("list_multipart_uploads").paginate(Bucket=BUCKET, Prefix=BASE + "rushes/")
    for page in pages:
        for upload in page.get("Uploads", []):
            try:
                s3.abort_multipart_upload(Bucket=BUCKET, Key=upload["Key"], UploadId=upload["UploadId"])
                cleared += 1
            except s3.exceptions.NoSuchUpload:
                pass
    return cleared


def send(key, pieces):
    """Send one card as it is read. Nothing is left behind if that fails."""
    upload = s3.create_multipart_upload(Bucket=BUCKET, Key=key, ContentType="video/mxf")["UploadId"]
    parts = []
    try:
        for number, piece in enumerate(pieces, start=1):
            answer = s3.upload_part(Bucket=BUCKET, Key=key, UploadId=upload, PartNumber=number, Body=piece)
            parts.append({"PartNumber": number, "ETag": answer["ETag"]})
        s3.complete_multipart_upload(
            Bucket=BUCKET, Key=key, UploadId=upload, MultipartUpload={"Parts": parts}
        )
    except BaseException:
        try:
            s3.abort_multipart_upload(Bucket=BUCKET, Key=key, UploadId=upload)
        except ClientError:
            pass
        raise
    return len(parts)


def station(name, cards):
    cleared = clear_half_sent()
    if cleared:
        print(f"{name}: {cleared} half-sent cards cleared")
    for number, pieces in cards:
        key = f"{RUSHES}{name}/card-{number}.mxf"
        try:
            print(f"{name}: card {number} sent in {send(key, card(number, pieces))} pieces")
        except ClientError as err:
            print(f"{name}: card {number} not sent ({err.response['Error']['Code']}), keep the card")


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    # Last night a station was switched off after the first piece.
    key = f"{BASE}rushes/2026-07-20/edit-1/card-3.mxf"
    upload = s3.create_multipart_upload(Bucket=BUCKET, Key=key)["UploadId"]
    s3.upload_part(Bucket=BUCKET, Key=key, UploadId=upload, PartNumber=1, Body=bytes(PIECE))

    first = threading.Thread(target=station, args=("edit-1", [(11, 4), (12, 2)]))
    second = threading.Thread(target=station, args=("edit-2", [(21, 3)]))
    first.start()
    time.sleep(0.6)
    second.start()
    first.join()
    second.join()


if __name__ == "__main__":
    main()
