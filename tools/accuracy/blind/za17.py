"""Store helpdesk mail attachments once each, addressed by their content."""
import hashlib
import json

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
s3 = boto3.client("s3")

LOGO = b"\x89PNG company logo" * 200
MAILS = [
    {"id": "T-1", "files": [("logo.png", LOGO), ("error.log", b"stack trace 1\n" * 50)]},
    {"id": "T-2", "files": [("logo.png", LOGO)]},
    {"id": "T-3", "files": [("signature.png", LOGO), ("screen.bmp", b"BM" + b"\0" * 4000)]},
    {"id": "T-4", "files": [("error.log", b"stack trace 2\n" * 50), ("logo.png", LOGO)]},
]


def exists(key):
    try:
        s3.head_object(Bucket=BUCKET, Key=key)
        return True
    except ClientError as exc:
        if exc.response["ResponseMetadata"]["HTTPStatusCode"] == 404:
            return False
        raise


def store(data):
    digest = hashlib.sha256(data).hexdigest()
    key = f"attachments/{digest[:2]}/{digest}"
    if exists(key):
        return key, False
    s3.put_object(Bucket=BUCKET, Key=key, Body=data)
    return key, True


def main():
    stored = reused = 0
    for mail in MAILS:
        refs = []
        for name, data in mail["files"]:
            key, new = store(data)
            stored += new
            reused += not new
            refs.append({"name": name, "size": len(data), "object": key})
        s3.put_object(
            Bucket=BUCKET,
            Key=f"tickets/{mail['id']}.json",
            Body=json.dumps({"ticket": mail["id"], "attachments": refs}).encode(),
            ContentType="application/json",
        )
    print(f"{len(MAILS)} tickets, {stored} attachments stored, {reused} reused")


if __name__ == "__main__":
    main()
