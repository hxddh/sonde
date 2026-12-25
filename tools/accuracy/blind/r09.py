"""Short links: customers choose an alias, first come first served."""
import json
import random
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timezone

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
NAMES = ["spring-sale", "jobs", "menu", "launch", "press", "tickets", "map", "survey"]
s3 = boto3.client("s3")


class AliasTaken(Exception):
    pass


def link_key(alias):
    return f"r09/links/{alias}.json"


def alias_exists(alias):
    try:
        s3.head_object(Bucket=BUCKET, Key=link_key(alias))
        return True
    except ClientError as err:
        if err.response["Error"]["Code"] == "404":
            return False
        raise


def create_link(owner, alias, target):
    if alias_exists(alias):
        raise AliasTaken(alias)
    record = {
        "owner": owner,
        "target": target,
        "created": datetime.now(timezone.utc).isoformat(),
    }
    s3.put_object(
        Bucket=BUCKET,
        Key=link_key(alias),
        Body=json.dumps(record),
        ContentType="application/json",
    )
    return record


def handle(request):
    """POST /links as one web worker sees it."""
    owner, alias = request
    try:
        create_link(owner, alias, f"https://{owner}.example/{alias}")
        return 201
    except AliasTaken:
        return 409


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    rng = random.Random()
    day = f"{rng.randrange(16**6):06x}"
    requests = []
    for name in NAMES:
        for owner in rng.sample(["acme", "globex", "initech", "umbrella", "hooli"], 3):
            requests.append((owner, f"{name}-{day}"))
    with ThreadPoolExecutor(8) as workers:
        answers = list(workers.map(handle, requests))
    print(f"{len(requests)} requests: {answers.count(201)} created, {answers.count(409)} refused")


if __name__ == "__main__":
    main()
