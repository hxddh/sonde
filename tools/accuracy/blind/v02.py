"""Map library: nightly spot check of the scan store.

Scans lie under blobs/<sha256 of the content>. Each night a few, picked at random from all of them, are read
back and hashed; what no longer matches its name goes on the list for the restore desk.
"""
import hashlib
import json
import random
import secrets
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"v02/{uuid.uuid4().hex[:8]}/"
BLOBS = BASE + "blobs/"
SAMPLE = 24
s3 = boto3.client("s3")


def fill_store():
    """The scans of some map sheets."""
    rng = random.Random(1871)

    def store(content):
        s3.put_object(
            Bucket=BUCKET,
            Key=BLOBS + hashlib.sha256(content).hexdigest(),
            Body=content,
            ContentType="image/tiff",
        )

    scans = [b"II*\x00" + rng.randbytes(rng.randrange(20_000, 60_000)) for _ in range(320)]
    with ThreadPoolExecutor(8) as pool:
        list(pool.map(store, scans))


def first_key(after=""):
    """The first scan whose name sorts after the given one, or None."""
    where = {"StartAfter": BLOBS + after} if after else {}
    answer = s3.list_objects_v2(Bucket=BUCKET, Prefix=BLOBS, MaxKeys=1, **where)
    found = answer.get("Contents", [])
    return found[0]["Key"] if found else None


def pick(_):
    """One scan from somewhere in the store."""
    return first_key(secrets.token_hex(32)) or first_key()


def check(key):
    """True if the scan still is what its name says."""
    digest = hashlib.sha256()
    body = s3.get_object(Bucket=BUCKET, Key=key)["Body"]
    size = 0
    for chunk in body.iter_chunks(1024 * 1024):
        digest.update(chunk)
        size += len(chunk)
    return key, digest.hexdigest() == key.removeprefix(BLOBS), size


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    fill_store()

    with ThreadPoolExecutor(8) as pool:
        picked = {key for key in pool.map(pick, range(SAMPLE)) if key}
        results = list(pool.map(check, sorted(picked)))

    damaged = [key for key, sound, _ in results if not sound]
    report = {
        "checked": len(results),
        "bytes": sum(size for _, _, size in results),
        "damaged": damaged,
    }
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{BASE}checks/2026-02-11.json",
        Body=json.dumps(report, indent=1),
        ContentType="application/json",
    )
    print(f"{report['checked']} scans read back ({report['bytes'] / 1e6:.1f} MB), {len(damaged)} damaged")


if __name__ == "__main__":
    main()
