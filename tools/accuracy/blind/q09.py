"""Fetch a large model file in pieces while the training side may publish a new one."""
import hashlib
import random
import threading
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
KEY = "q09/models/ranker.bin"
PIECE = 1024 * 1024
s3 = boto3.client("s3")


def publish(seed):
    body = random.Random(seed).randbytes(12 * PIECE + 4321)
    s3.put_object(
        Bucket=BUCKET, Key=KEY, Body=body, Metadata={"sha256": hashlib.sha256(body).hexdigest()}
    )


def fetch(pool, on_first=None):
    for _ in range(5):
        head = s3.head_object(Bucket=BUCKET, Key=KEY)
        size, etag = head["ContentLength"], head["ETag"]

        def piece(start):
            end = min(start + PIECE, size) - 1
            got = s3.get_object(
                Bucket=BUCKET, Key=KEY, Range=f"bytes={start}-{end}", IfMatch=etag
            )
            data = got["Body"].read()
            if start == 0 and on_first:
                on_first()
            return data

        try:
            body = b"".join(pool.map(piece, range(0, size, PIECE)))
        except ClientError as err:
            if err.response["ResponseMetadata"]["HTTPStatusCode"] != 412:
                raise
            continue
        return body, head["Metadata"]["sha256"]
    raise RuntimeError("the model kept changing")


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    publish(1)
    trainer = threading.Thread(target=publish, args=(2,))

    def release():
        if trainer.ident is None:
            trainer.start()

    with ThreadPoolExecutor(3) as pool:
        for on_first in (release, None):
            body, expected = fetch(pool, on_first)
            assert hashlib.sha256(body).hexdigest() == expected
            print("loaded", len(body), "bytes", expected[:12])
    trainer.join()


if __name__ == "__main__":
    main()
