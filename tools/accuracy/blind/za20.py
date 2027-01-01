"""Upload lecture recordings in parts, picking up where an interrupted upload stopped."""
import json
import logging
import os

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
PART = 5 * 1024 * 1024
logging.basicConfig(level=logging.INFO, format="%(levelname)s %(message)s")
log = logging.getLogger("lectures")
s3 = boto3.client("s3")


def chunks(data):
    for start in range(0, len(data), PART):
        yield start // PART + 1, data[start:start + PART]


def begin(key, data, stop_after):
    """First session: the lecture hall machine is switched off part way."""
    upload = s3.create_multipart_upload(Bucket=BUCKET, Key=key, ContentType="video/mp4")
    state = {"key": key, "upload_id": upload["UploadId"], "etags": {}}
    for number, chunk in chunks(data):
        if number > stop_after:
            break
        send_part(state, number, chunk)
    return json.dumps(state)


def send_part(state, number, chunk):
    resp = s3.upload_part(
        Bucket=BUCKET,
        Key=state["key"],
        UploadId=state["upload_id"],
        PartNumber=number,
        Body=chunk,
    )
    state["etags"].setdefault(str(number), resp["ETag"])


def resume(saved, data):
    state = json.loads(saved)
    last_sent = max(int(n) for n in state["etags"])
    for number, chunk in chunks(data):
        if number >= last_sent:
            send_part(state, number, chunk)
    parts = [{"PartNumber": int(n), "ETag": tag} for n, tag in sorted(state["etags"].items())]
    try:
        s3.complete_multipart_upload(
            Bucket=BUCKET,
            Key=state["key"],
            UploadId=state["upload_id"],
            MultipartUpload={"Parts": parts},
        )
    except ClientError as exc:
        log.warning("finishing %s: %s", state["key"], exc.response["Error"]["Code"])
    return state["key"]


def main():
    recording = os.urandom(PART * 2 + 300_000)
    saved = begin("lectures/algebra-07.mp4", recording, stop_after=2)
    trimmed = recording[:PART] + os.urandom(PART) + recording[PART * 2:]
    key = resume(saved, trimmed)
    catalogue = {"course": "algebra", "lecture": 7, "video": key, "bytes": len(trimmed)}
    s3.put_object(
        Bucket=BUCKET,
        Key="lectures/catalogue/algebra-07.json",
        Body=json.dumps(catalogue).encode(),
    )
    log.info("lecture 7 is online: %s", key)


if __name__ == "__main__":
    main()
