"""Weather office: each model run stores its forecast and then makes it the one that the website shows.

Runs start every six hours on whichever machine is free, and may overlap.
"""
import json
import random
import threading
import time
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"u10/{uuid.uuid4().hex[:8]}/"
CURRENT = BASE + "current.json"
REGIONS = ["coast", "hills", "plain", "lakes", "city"]
s3 = boto3.client("s3")


def forecast(run, region, members):
    rng = random.Random(f"{run}{region}")
    return {
        "run": run,
        "region": region,
        "hourly_c": [round(12 + rng.gauss(0, 4), 1) for _ in range(72)],
        "members": members,
    }


def store_region(run, region, members):
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{BASE}runs/{run}/{region}.json",
        Body=json.dumps(forecast(run, region, members)),
        ContentType="application/json",
    )


def make_current(run):
    """Point the website at this run. Several machines may do so at the same time."""
    body = json.dumps({"run": run, "regions": REGIONS})
    for attempt in range(20):
        try:
            answer = s3.get_object(Bucket=BUCKET, Key=CURRENT)
            before = json.loads(answer["Body"].read())["run"]
            condition = {"IfMatch": answer["ETag"]}
        except s3.exceptions.NoSuchKey:
            before, condition = None, {"IfNoneMatch": "*"}
        if before == run:
            return before
        try:
            s3.put_object(Bucket=BUCKET, Key=CURRENT, Body=body, ContentType="application/json", **condition)
            return before
        except ClientError as err:
            if err.response["Error"]["Code"] not in ("PreconditionFailed", "ConditionalRequestConflict"):
                raise
            time.sleep(random.uniform(0, 0.05 * (attempt + 1)))
    raise RuntimeError(f"could not make {run} current")


def model_run(run, members):
    """Compute the forecast; the time it takes goes with the number of ensemble members."""
    time.sleep(members * 0.02)
    with ThreadPoolExecutor(len(REGIONS)) as pool:
        list(pool.map(lambda region: store_region(run, region, members), REGIONS))
    before = make_current(run)
    print(f"run {run} ({members} members) is ready, took over from {before}")


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    schedule = [("2026-10-03T00", 20), ("2026-10-03T06", 60), ("2026-10-03T12", 15)]
    machines = []
    for run, members in schedule:
        machine = threading.Thread(target=model_run, args=(run, members))
        machine.start()
        machines.append(machine)
        time.sleep(0.5)
    for machine in machines:
        machine.join()
    shown = json.loads(s3.get_object(Bucket=BUCKET, Key=CURRENT)["Body"].read())
    print("the website shows run", shown["run"])


if __name__ == "__main__":
    main()
