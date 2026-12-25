"""Print the history of a dataset, newest commit first."""
import hashlib
import json
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
s3 = boto3.client("s3")


def seed(n):
    """Commits are stored under the hash of their content, which names the parent."""
    objects, parent = [], None
    for i in range(n):
        body = json.dumps({"parent": parent, "author": f"user{i % 5}", "rows_added": i * 11 % 900}).encode()
        parent = hashlib.sha256(body).hexdigest()
        objects.append((f"p02/commits/{parent}", body))
    with ThreadPoolExecutor(10) as pool:
        list(pool.map(lambda o: s3.put_object(Bucket=BUCKET, Key=o[0], Body=o[1]), objects))
    s3.put_object(Bucket=BUCKET, Key="p02/HEAD", Body=parent.encode())


def history():
    commit = s3.get_object(Bucket=BUCKET, Key="p02/HEAD")["Body"].read().decode()
    while commit:
        doc = json.loads(s3.get_object(Bucket=BUCKET, Key=f"p02/commits/{commit}")["Body"].read())
        yield commit, doc
        commit = doc["parent"]


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    seed(120)
    total = 0
    for commit, doc in history():
        total += doc["rows_added"]
        print(commit[:10], doc["author"], doc["rows_added"])
    print("rows", total)


main()
