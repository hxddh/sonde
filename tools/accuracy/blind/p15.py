"""Several writers add their finished shards to one shared manifest."""
import json
import random
import time
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
MANIFEST = "p15/manifest.json"
s3 = boto3.client("s3")


def load():
    res = s3.get_object(Bucket=BUCKET, Key=MANIFEST)
    return json.loads(res["Body"].read()), res["ETag"]


def add_shard(name, rows):
    for attempt in range(40):
        manifest, etag = load()
        manifest["shards"][name] = rows
        try:
            s3.put_object(Bucket=BUCKET, Key=MANIFEST, Body=json.dumps(manifest), IfMatch=etag)
            return
        except ClientError as err:
            if err.response["ResponseMetadata"]["HTTPStatusCode"] not in (409, 412):
                raise
        time.sleep(random.uniform(0, min(1.0, 0.05 * 2 ** attempt)))
    raise RuntimeError(f"could not register {name}")


def writer(w):
    for n in range(5):
        name = f"w{w}-{n}"
        rows = [[w, n, i] for i in range(100 + w)]
        s3.put_object(Bucket=BUCKET, Key=f"p15/shards/{name}.json", Body=json.dumps(rows))
        add_shard(name, len(rows))


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    s3.put_object(Bucket=BUCKET, Key=MANIFEST, Body=json.dumps({"shards": {}}))
    with ThreadPoolExecutor(5) as pool:
        list(pool.map(writer, range(5)))
    manifest, _ = load()
    print(len(manifest["shards"]), "shards,", sum(manifest["shards"].values()), "rows")


main()
