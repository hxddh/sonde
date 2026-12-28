"""Notary: send the day's scanned deeds to the off-site copy.

A deed counts as copied only when it is certain that it has arrived without a changed byte; the day's protocol
lists every deed with its SHA-256. Deeds are kept on the office server as well.
"""
import hashlib
import json
import random
import tempfile
import uuid
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"x18/{uuid.uuid4().hex[:8]}/"
DAY = "2026-10-06"
ATTEMPTS = 3
s3 = boto3.client("s3")


def scan_deeds(folder):
    rng = random.Random(1512)
    for number in range(1, 19):
        path = folder / f"deed-{number:04}.pdf"
        path.write_bytes(b"%PDF-1.7\n" + rng.randbytes(rng.randrange(600_000, 2_600_000)))


def arrived(key, digest):
    """Is the copy in the bucket the same, byte for byte?"""
    copy = hashlib.sha256()
    for piece in s3.get_object(Bucket=BUCKET, Key=key)["Body"].iter_chunks(1024 * 1024):
        copy.update(piece)
    return copy.hexdigest() == digest


def send(path):
    content = path.read_bytes()
    digest = hashlib.sha256(content).hexdigest()
    key = f"{BASE}deeds/{DAY}/{path.name}"
    for _ in range(ATTEMPTS):
        s3.put_object(
            Bucket=BUCKET,
            Key=key,
            Body=content,
            ContentType="application/pdf",
            Metadata={"sha256": digest},
        )
        if arrived(key, digest):
            return {"deed": path.name, "bytes": len(content), "sha256": digest}
    raise RuntimeError(f"{path.name} does not arrive intact")


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    with tempfile.TemporaryDirectory() as server:
        folder = Path(server)
        scan_deeds(folder)
        with ThreadPoolExecutor(4) as pool:
            protocol = list(pool.map(send, sorted(folder.iterdir())))

    s3.put_object(
        Bucket=BUCKET,
        Key=f"{BASE}protocols/{DAY}.json",
        Body=json.dumps(protocol, indent=1),
        ContentType="application/json",
    )
    total = sum(entry["bytes"] for entry in protocol)
    print(f"{len(protocol)} deeds copied and checked, {total / 1e6:.1f} MB")


if __name__ == "__main__":
    main()
