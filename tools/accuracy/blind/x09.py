"""Land surveyors: send a site's point cloud from the van to the bucket over a poor mobile link.

A cloud has some gigabytes, so it is sent in parts. When the link breaks, the upload stays open and the next
attempt goes on where the last one stopped. The bucket has a rule that clears uploads left open for ten days.
"""
import os
import random
import tempfile
import uuid

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"x09/{uuid.uuid4().hex[:8]}/"
PART = 5 * 1024 * 1024
s3 = boto3.client("s3")


class LinkLost(Exception):
    pass


def scan_site(path, seed, points):
    """The scanner's software writes the cloud of the site, always to the same file."""
    rng = random.Random(seed)
    with open(path, "wb") as file:
        file.write(b"LASF" + seed.to_bytes(4, "little"))
        file.write(rng.randbytes(points * 20))


def open_upload(key):
    """The upload under way for this key, with the parts it has, or a new one."""
    found = []
    for page in s3.get_paginator("list_multipart_uploads").paginate(Bucket=BUCKET, Prefix=key):
        found += [upload for upload in page.get("Uploads", []) if upload["Key"] == key]
    if not found:
        answer = s3.create_multipart_upload(Bucket=BUCKET, Key=key, ContentType="application/vnd.las")
        return answer["UploadId"], {}
    upload_id = max(found, key=lambda upload: upload["Initiated"])["UploadId"]
    there = {}
    for page in s3.get_paginator("list_parts").paginate(Bucket=BUCKET, Key=key, UploadId=upload_id):
        there.update({part["PartNumber"]: part["ETag"] for part in page.get("Parts", [])})
    return upload_id, there


def send(path, key, link_lasts=1000):
    upload_id, there = open_upload(key)
    count = -(-os.path.getsize(path) // PART)
    sent = 0
    with open(path, "rb") as file:
        for number in range(1, count + 1):
            if number in there:
                continue
            if sent == link_lasts:
                raise LinkLost(f"{sent} of {count} parts sent")
            file.seek((number - 1) * PART)
            answer = s3.upload_part(
                Bucket=BUCKET, Key=key, UploadId=upload_id, PartNumber=number, Body=file.read(PART)
            )
            there[number] = answer["ETag"]
            sent += 1
    s3.complete_multipart_upload(
        Bucket=BUCKET,
        Key=key,
        UploadId=upload_id,
        MultipartUpload={"Parts": [{"PartNumber": n, "ETag": there[n]} for n in range(1, count + 1)]},
    )
    return sent, count


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    key = BASE + "sites/quarry-north.las"
    with tempfile.TemporaryDirectory() as van:
        cloud = os.path.join(van, "quarry-north.las")
        scan_site(cloud, seed=1, points=880_000)
        try:
            send(cloud, key, link_lasts=2)
        except LinkLost as lost:
            print("Tuesday: link lost,", lost)

        scan_site(cloud, seed=2, points=910_000)  # two more scanner positions, registered anew
        sent, count = send(cloud, key)
        print(f"Wednesday: cloud complete, {sent} of {count} parts sent today")


if __name__ == "__main__":
    main()
