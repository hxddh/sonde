"""Upload a folder of thumbnails."""
import os
import random
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import boto3
from boto3.s3.transfer import TransferConfig
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
s3 = boto3.client("s3")
config = TransferConfig(multipart_threshold=16 * 1024, multipart_chunksize=8 * 1024 * 1024, max_concurrency=4)


def upload(path):
    s3.upload_file(str(path), BUCKET, f"p14/thumbs/{path.name}",
                   ExtraArgs={"ContentType": "image/webp"}, Config=config)
    return path.stat().st_size


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    rng = random.Random(14)
    with tempfile.TemporaryDirectory() as tmp:
        for i in range(120):
            Path(tmp, f"{i:04d}.webp").write_bytes(os.urandom(rng.randint(40_000, 120_000)))
        with ThreadPoolExecutor(8) as pool:
            sizes = list(pool.map(upload, sorted(Path(tmp).iterdir())))
    print(len(sizes), "thumbnails,", sum(sizes), "bytes")


main()
