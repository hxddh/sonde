"""History of a configuration store: walk the commits from the newest to the first."""
import json
import random
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
FIELDS = ["timeout", "replicas", "region", "level", "quota"]
s3 = boto3.client("s3")


def commit_key(commit_id):
    return f"q05/commits/{commit_id}.json"


def put_commit(commit):
    s3.put_object(Bucket=BUCKET, Key=commit_key(commit["id"]), Body=json.dumps(commit))


def seed(count):
    rng = random.Random(3)
    commits, parent = [], None
    for n in range(count):
        commit = {
            "id": uuid.uuid4().hex,
            "parent": parent,
            "change": {rng.choice(FIELDS): rng.randint(1, 99)},
        }
        commits.append(commit)
        parent = commit["id"]
    with ThreadPoolExecutor(8) as pool:
        list(pool.map(put_commit, commits))
    s3.put_object(Bucket=BUCKET, Key="q05/refs/main", Body=parent.encode())


def history(ref):
    commit_id = s3.get_object(Bucket=BUCKET, Key=f"q05/refs/{ref}")["Body"].read().decode()
    while commit_id:
        body = s3.get_object(Bucket=BUCKET, Key=commit_key(commit_id))["Body"].read()
        commit = json.loads(body)
        yield commit
        commit_id = commit["parent"]


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    seed(80)

    changes = [commit["change"] for commit in history("main")]
    settings = {}
    for change in reversed(changes):
        settings.update(change)
    print(len(changes), "commits, settings now", dict(sorted(settings.items())))


if __name__ == "__main__":
    main()
