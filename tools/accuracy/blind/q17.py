"""Search index releases: publish a version, and let servers load the current one."""
import json
import random
import time
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
ROOT = "q17/index"
SHARDS = 24
s3 = boto3.client("s3")


def build_shard(version, n):
    rng = random.Random(f"{version}/{n}")
    postings = {f"term-{rng.randint(0, 5000)}": rng.sample(range(10_000), 20) for _ in range(100)}
    return json.dumps(postings).encode()


def publish(version, pool):
    shards = [f"{ROOT}/{version}/shard-{n:03d}.json" for n in range(SHARDS)]
    release = {"version": version, "shards": shards, "released": int(time.time())}
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{ROOT}/current.json",
        Body=json.dumps(release),
        ContentType="application/json",
    )

    def upload(n):
        s3.put_object(Bucket=BUCKET, Key=shards[n], Body=build_shard(version, n))

    list(pool.map(upload, range(SHARDS)))


def read(key):
    return json.loads(s3.get_object(Bucket=BUCKET, Key=key)["Body"].read())


def load_current(pool):
    release = read(f"{ROOT}/current.json")
    index = {}
    for postings in pool.map(read, release["shards"]):
        for term, docs in postings.items():
            index.setdefault(term, set()).update(docs)
    return release["version"], index


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    with ThreadPoolExecutor(8) as pool:
        for version in ("v0141", "v0142", "v0143"):
            publish(version, pool)
            served, index = load_current(pool)
            print("serving", served, "with", len(index), "terms")


if __name__ == "__main__":
    main()
