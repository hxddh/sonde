"""Render workers that share a job list; each job is run by exactly one of them."""
import json
import multiprocessing as mp
import os
import time

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
JOBS = [f"job-{n:03d}" for n in range(1, 9)]


def seed():
    s3 = boto3.client("s3")
    for number, job in enumerate(JOBS, 1):
        spec = {"id": job, "frames": number * 10}
        s3.put_object(Bucket=BUCKET, Key=f"jobs/{job}.json", Body=json.dumps(spec).encode())


def claim(s3, job, worker):
    try:
        s3.put_object(
            Bucket=BUCKET,
            Key=f"claims/{job}",
            Body=worker.encode(),
            IfNoneMatch="*",
        )
        return True
    except ClientError as exc:
        if exc.response["Error"]["Code"] in ("PreconditionFailed", "ConditionalRequestConflict"):
            return False
        raise


def work(name):
    s3 = boto3.client("s3")
    done = 0
    for job in JOBS:
        if not claim(s3, job, name):
            continue
        spec = json.loads(s3.get_object(Bucket=BUCKET, Key=f"jobs/{job}.json")["Body"].read())
        time.sleep(0.05)
        result = {"job": job, "worker": name, "pid": os.getpid(), "frames": spec["frames"]}
        s3.put_object(Bucket=BUCKET, Key=f"results/{job}.json", Body=json.dumps(result).encode())
        done += 1
    print(f"{name}: {done} jobs", flush=True)


def main():
    seed()
    workers = [mp.Process(target=work, args=(f"worker-{n}",)) for n in range(3)]
    for w in workers:
        w.start()
    for w in workers:
        w.join()
    if any(w.exitcode for w in workers):
        raise SystemExit("a worker crashed")
    s3 = boto3.client("s3")
    found = s3.list_objects_v2(Bucket=BUCKET, Prefix="results/").get("KeyCount", 0)
    if found != len(JOBS):
        raise SystemExit(f"only {found} of {len(JOBS)} jobs have a result")
    print(f"{found} results")


if __name__ == "__main__":
    main()
