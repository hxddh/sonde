"""Backup: pack a data folder, store it under the time it was taken, keep the newest seven."""
import io
import random
import socket
import tarfile
import tempfile
import uuid
from datetime import datetime, timedelta, timezone
from pathlib import Path

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
PREFIX = f"s16/backups/{socket.gethostname()}/"
KEEP = 7

s3 = boto3.resource("s3")
bucket = s3.Bucket(BUCKET)


def name_for(moment):
    return f"{PREFIX}{moment:%Y%m%dT%H%M%S}-{uuid.uuid4().hex[:6]}.tar.gz"


def pack(folder, target):
    with tarfile.open(target, "w:gz") as tar:
        for path in sorted(folder.rglob("*")):
            tar.add(path, arcname=path.relative_to(folder).as_posix(), recursive=False)


def fake_data(folder):
    rng = random.Random(16)
    for n in range(12):
        path = folder / f"db/table-{n:02d}.dat"
        path.parent.mkdir(exist_ok=True)
        path.write_bytes(rng.randbytes(350_000))


def earlier_backups():
    """The backups of the nights before."""
    now = datetime.now(timezone.utc)
    for days in range(1, 10):
        empty = io.BytesIO()
        tarfile.open(fileobj=empty, mode="w:gz").close()
        bucket.put_object(Key=name_for(now - timedelta(days=days)), Body=empty.getvalue())


def prune():
    backups = sorted(obj.key for obj in bucket.objects.filter(Prefix=PREFIX))
    old = backups[:-KEEP]
    for i in range(0, len(old), 1000):
        answer = bucket.delete_objects(Delete={"Objects": [{"Key": k} for k in old[i:i + 1000]]})
        for error in answer.get("Errors", []):
            print("could not delete", error["Key"], error["Code"])
    return len(old)


def main():
    try:
        bucket.create()
    except ClientError:
        pass
    earlier_backups()
    with tempfile.TemporaryDirectory() as tmp:
        data = Path(tmp) / "data"
        data.mkdir()
        fake_data(data)
        archive = Path(tmp) / "backup.tar.gz"
        key = name_for(datetime.now(timezone.utc))
        pack(data, archive)
        bucket.upload_file(str(archive), key, ExtraArgs={"ContentType": "application/gzip"})
        size = archive.stat().st_size
    print(f"stored {size / 1e6:.1f} MB, removed {prune()} old backups")


if __name__ == "__main__":
    main()
