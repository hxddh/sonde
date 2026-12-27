"""Radio archive: level a long studio recording and store the result as one raw audio file.

The recording is worked on in pieces by several threads, and each piece is one part of the upload.
"""
import itertools
import tempfile
import uuid
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import boto3
import numpy as np
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"t04/{uuid.uuid4().hex[:8]}/"
PIECE = 6 * 1024 * 1024
TARGET = 9000.0
s3 = boto3.client("s3")


def record(path, pieces):
    """Play the studio: 16-bit samples, loud at the start and fading."""
    rng = np.random.default_rng(12)
    with path.open("wb") as out:
        for n in range(pieces):
            noise = rng.normal(0, 14000 / (n + 1), PIECE // 2)
            out.write(np.clip(noise, -32768, 32767).astype("<i2").tobytes())


def level(samples):
    """Bring the piece to the target loudness, in small steps to avoid clipping."""
    out = samples.astype(np.float32)
    for _ in range(40):
        loud = float(np.sqrt(np.mean(out * out)))
        if abs(loud - TARGET) < TARGET * 0.02:
            break
        out = np.clip(out * (TARGET / loud) ** 0.4, -32000, 32000)
    return out.astype("<i2")


def store(source, key):
    upload = s3.create_multipart_upload(Bucket=BUCKET, Key=key, ContentType="audio/L16")
    upload_id = upload["UploadId"]
    numbers = itertools.count(1)

    def work(offset):
        with source.open("rb") as f:
            f.seek(offset)
            samples = np.frombuffer(f.read(PIECE), dtype="<i2")
        body = level(samples).tobytes()
        number = next(numbers)
        part = s3.upload_part(
            Bucket=BUCKET, Key=key, UploadId=upload_id, PartNumber=number, Body=body
        )
        return {"PartNumber": number, "ETag": part["ETag"]}

    try:
        with ThreadPoolExecutor(4) as pool:
            parts = list(pool.map(work, range(0, source.stat().st_size, PIECE)))
        s3.complete_multipart_upload(
            Bucket=BUCKET,
            Key=key,
            UploadId=upload_id,
            MultipartUpload={"Parts": sorted(parts, key=lambda p: p["PartNumber"])},
        )
    except BaseException:
        s3.abort_multipart_upload(Bucket=BUCKET, Key=key, UploadId=upload_id)
        raise
    return len(parts)


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    with tempfile.TemporaryDirectory() as tmp:
        source = Path(tmp) / "interview.raw"
        record(source, 5)
        size = source.stat().st_size
        parts = store(source, BASE + "levelled/interview.raw")
    stored = s3.head_object(Bucket=BUCKET, Key=BASE + "levelled/interview.raw")["ContentLength"]
    if stored != size:
        raise SystemExit(f"stored {stored} bytes of {size}")
    print(f"stored {stored} bytes in {parts} parts")


if __name__ == "__main__":
    main()
