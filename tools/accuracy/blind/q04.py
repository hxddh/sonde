"""Feature table for a training job: build a day, then build it again with new filters."""
import io
import random
from concurrent.futures import ThreadPoolExecutor

import boto3
import pyarrow as pa
import pyarrow.parquet as pq
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
DAY = "q04/features/day=2024-03-09/"
ROWS_PER_PART = 1000
s3 = boto3.client("s3")


def build(min_score):
    rng = random.Random(11)
    rows = [{"user": n, "score": rng.random(), "clicks": rng.randint(0, 50)} for n in range(24_000)]
    return pa.Table.from_pylist([r for r in rows if r["score"] >= min_score])


def write_part(job):
    number, table = job
    out = io.BytesIO()
    pq.write_table(table, out)
    s3.put_object(Bucket=BUCKET, Key=f"{DAY}part-{number:05d}.parquet", Body=out.getvalue())


def write_day(table, pool):
    starts = range(0, table.num_rows, ROWS_PER_PART)
    jobs = [(n, table.slice(at, ROWS_PER_PART)) for n, at in enumerate(starts)]
    list(pool.map(write_part, jobs))
    print("wrote", table.num_rows, "rows in", len(jobs), "parts")


def read_part(key):
    return pq.read_table(io.BytesIO(s3.get_object(Bucket=BUCKET, Key=key)["Body"].read()))


def read_day(pool):
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=DAY)
    keys = [o["Key"] for page in pages for o in page.get("Contents", [])]
    return pa.concat_tables(pool.map(read_part, keys))


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    with ThreadPoolExecutor(8) as pool:
        write_day(build(min_score=0.0), pool)
        write_day(build(min_score=0.4), pool)
        training = read_day(pool)
    clicks = sum(training.column("clicks").to_pylist())
    print("training on", training.num_rows, "rows,", clicks, "clicks")


if __name__ == "__main__":
    main()
