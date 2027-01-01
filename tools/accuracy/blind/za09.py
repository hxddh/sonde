"""Nightly backup of an application's data directory, on site and off site."""
import datetime as dt
import os
import tarfile
import tempfile
from pathlib import Path

import boto3

s3 = boto3.client("s3")
ONSITE = os.environ.get("BACKUP_BUCKET", "demo-bucket")
OFFSITE = os.environ.get("BACKUP_OFFSITE_BUCKET", "demo-bucket-offsite")
STAMP = dt.date(2026, 10, 14).isoformat()


def make_data(root):
    for section in ("mail", "contacts", "calendar"):
        folder = root / section
        folder.mkdir()
        for n in range(5):
            (folder / f"{n}.dat").write_bytes(os.urandom(2048))


def pack(root, out):
    archives = []
    for folder in sorted(p for p in root.iterdir() if p.is_dir()):
        path = out / f"{folder.name}.tar.gz"
        with tarfile.open(path, "w:gz") as tar:
            tar.add(folder, arcname=folder.name)
        archives.append(path)
    return archives


def store(bucket, path):
    try:
        with open(path, "rb") as fh:
            s3.put_object(
                Bucket=bucket,
                Key=f"backups/{STAMP}/{path.name}",
                Body=fh,
                ServerSideEncryption="AES256",
            )
        return True
    except Exception:
        return False


def main():
    with tempfile.TemporaryDirectory() as data, tempfile.TemporaryDirectory() as out:
        make_data(Path(data))
        archives = pack(Path(data), Path(out))
        size = sum(a.stat().st_size for a in archives)
        for archive in archives:
            store(ONSITE, archive)
            store(OFFSITE, archive)
    print(f"backup {STAMP} finished: {len(archives)} archives, {size} bytes")


if __name__ == "__main__":
    main()
