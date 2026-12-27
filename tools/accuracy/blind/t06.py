"""Credit scoring: split the accounts over workers each evening, wait for them, merge the scores."""
import json
import random
import threading
import time
import uuid

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"t06/{uuid.uuid4().hex[:8]}/"
PARTS = BASE + "scores/parts/"
WORKERS = 6
ACCOUNTS = 240
s3 = boto3.client("s3")


def part_key(worker):
    return f"{PARTS}part-{worker:02d}.json"


def worker_job(worker, evening):
    """One worker, on its own machine in real life: scores its share of the accounts."""
    rng = random.Random(f"{evening}-{worker}")
    time.sleep(rng.uniform(0.3, 0.9))  # the model
    scores = {
        f"A{account:05d}": {"score": rng.randrange(300, 850), "evening": evening}
        for account in range(worker, ACCOUNTS, WORKERS)
    }
    s3.put_object(Bucket=BUCKET, Key=part_key(worker), Body=json.dumps(scores))


def start_workers(evening):
    threads = [threading.Thread(target=worker_job, args=(w, evening)) for w in range(WORKERS)]
    for thread in threads:
        thread.start()
    return threads


def wait_for_parts(timeout=30):
    """Return the keys of the parts once every worker has delivered."""
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        page = s3.list_objects_v2(Bucket=BUCKET, Prefix=PARTS)
        if page["KeyCount"] >= WORKERS:
            return [obj["Key"] for obj in page["Contents"]]
        time.sleep(0.4)
    raise TimeoutError("workers did not finish")


def merge(evening, keys):
    scores = {}
    for key in keys:
        scores.update(json.loads(s3.get_object(Bucket=BUCKET, Key=key)["Body"].read()))
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{BASE}scores/merged/{evening}.json",
        Body=json.dumps(scores, sort_keys=True),
        ContentType="application/json",
    )
    return scores


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    for evening in ("2024-02-12", "2024-02-13"):
        workers = start_workers(evening)
        scores = merge(evening, wait_for_parts())
        weak = sum(1 for s in scores.values() if s["score"] < 450)
        print(f"{evening}: {len(scores)} accounts scored, {weak} weak")
        for thread in workers:
            thread.join()


if __name__ == "__main__":
    main()
