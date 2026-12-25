"""Publish a training set: write the shards locally, upload them, then the manifest."""
import json
import random
import tempfile
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timezone
from pathlib import Path

import boto3
from boto3.s3.transfer import TransferConfig
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
SHARDS = 48
CONFIG = TransferConfig(multipart_threshold=16 * 1024 * 1024, use_threads=False)
s3 = boto3.client("s3")


def write_shards(folder):
    paths = []
    for n in range(SHARDS):
        rng = random.Random(n)
        path = folder / f"shard-{n:05d}.jsonl"
        with path.open("w") as out:
            for i in range(600):
                sample = {"id": f"{n}-{i}", "text": rng.randbytes(60).hex(), "label": rng.randint(0, 9)}
                out.write(json.dumps(sample) + "\n")
        paths.append(path)
    return paths


def publish(paths, version):
    prefix = f"r07/datasets/reviews/{version}/"
    with ThreadPoolExecutor(8) as pool:
        for path in paths:
            pool.submit(s3.upload_file, str(path), BUCKET, prefix + path.name, Config=CONFIG)

    manifest = {
        "version": version,
        "samples": SHARDS * 600,
        "shards": [{"key": prefix + p.name, "bytes": p.stat().st_size} for p in paths],
    }
    s3.put_object(
        Bucket=BUCKET,
        Key=prefix + "manifest.json",
        Body=json.dumps(manifest, indent=1),
        ContentType="application/json",
    )
    return manifest


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    version = datetime.now(timezone.utc).strftime("v%Y%m%d-%H%M%S-%f")
    with tempfile.TemporaryDirectory() as tmp:
        manifest = publish(write_shards(Path(tmp)), version)
    size = sum(s["bytes"] for s in manifest["shards"])
    print(f"published {version}: {len(manifest['shards'])} shards, {size / 1e6:.1f} MB")


if __name__ == "__main__":
    main()
