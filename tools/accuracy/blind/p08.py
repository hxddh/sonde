"""Merge the scratch output of each finished job, then tidy up after it."""
import json
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
JOBS = range(1, 25)
s3 = boto3.client("s3")
pool = ThreadPoolExecutor(10)


def scratch(job):
    return f"p08/scratch/job-{job}"


def run_tasks():
    """All jobs' tasks run at the same time and leave one chunk each."""
    def task(job_task):
        job, t = job_task
        s3.put_object(Bucket=BUCKET, Key=f"{scratch(job)}/chunk-{t}.json",
                      Body=json.dumps([job * t + i for i in range(300)]))
    list(pool.map(task, [(j, t) for j in JOBS for t in range(6)]))


def keys_under(prefix):
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=prefix)
    return [o["Key"] for page in pages for o in page.get("Contents", [])]


def load(key):
    return json.loads(s3.get_object(Bucket=BUCKET, Key=key)["Body"].read())


def finish(job):
    chunks = list(pool.map(load, keys_under(scratch(job) + "/")))
    result = {"job": job, "rows": sum(map(len, chunks)), "sum": sum(map(sum, chunks))}
    s3.put_object(Bucket=BUCKET, Key=f"p08/results/job-{job}.json", Body=json.dumps(result))
    leftovers = keys_under(scratch(job))
    if leftovers:
        s3.delete_objects(Bucket=BUCKET, Delete={"Objects": [{"Key": k} for k in leftovers]})
    return result


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    run_tasks()
    for job in JOBS:
        print(finish(job))


main()
