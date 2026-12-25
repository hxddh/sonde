"""Log compaction: gather the small log files into one archive and clear them away."""
import json
import random
import time
from concurrent.futures import ThreadPoolExecutor

import boto3
import smart_open
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
LOGS = "q20/logs/"
s3 = boto3.client("s3")


def seed(n):
    rng = random.Random(n)
    lines = [
        json.dumps({"host": f"web-{n % 6}", "status": rng.choice([200, 200, 404, 500]), "ms": rng.randint(1, 900)})
        for _ in range(100)
    ]
    s3.put_object(Bucket=BUCKET, Key=f"{LOGS}{n:05d}.jsonl", Body="\n".join(lines) + "\n")


def read(key):
    return s3.get_object(Bucket=BUCKET, Key=key)["Body"].read()


def compact(pool):
    archive = f"s3://{BUCKET}/q20/archive/{int(time.time() * 1000)}.jsonl"
    pages = s3.get_paginator("list_objects_v2").paginate(
        Bucket=BUCKET, Prefix=LOGS, PaginationConfig={"PageSize": 50}
    )
    files = lines = 0
    with smart_open.open(archive, "wb", transport_params={"client": s3}) as out:
        for page in pages:
            keys = [o["Key"] for o in page.get("Contents", [])]
            if not keys:
                continue
            for body in pool.map(read, keys):
                out.write(body)
                lines += body.count(b"\n")
            answer = s3.delete_objects(
                Bucket=BUCKET, Delete={"Objects": [{"Key": k} for k in keys], "Quiet": True}
            )
            if answer.get("Errors"):
                raise RuntimeError(answer["Errors"][0])
            files += len(keys)
    return archive, files, lines


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    with ThreadPoolExecutor(8) as pool:
        list(pool.map(seed, range(200)))
        archive, files, lines = compact(pool)
    print(files, "files,", lines, "lines in", archive)


if __name__ == "__main__":
    main()
