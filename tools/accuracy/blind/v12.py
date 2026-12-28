"""Cinema chain: members give bonus points to one another.

The app files each gift under gifts/open/<id>.json. Two workers settle them: the points leave the giver's
account and are added to the receiver's, or the gift is refused if the giver has too few.
"""
import json
import random
import time
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"v12/{uuid.uuid4().hex[:8]}/"
OPEN = BASE + "gifts/open/"
SETTLED = BASE + "gifts/settled/"
MEMBERS = ["amara", "bjorn", "chloe", "dmitri", "esra"]
s3 = boto3.client("s3")


def read(key):
    answer = s3.get_object(Bucket=BUCKET, Key=key)
    return json.loads(answer["Body"].read()), answer["ETag"]


def write(key, content, **condition):
    s3.put_object(
        Bucket=BUCKET, Key=key, Body=json.dumps(content), ContentType="application/json", **condition
    )


def enter(member, gift, points):
    """Enter a gift in a member's account; returns what the account says about it."""
    key = f"{BASE}accounts/{member}.json"
    while True:
        account, etag = read(key)
        if gift in account["gifts"]:
            return account["gifts"][gift]
        if account["points"] + points < 0:
            account["gifts"][gift] = "refused"
        else:
            account["points"] += points
            account["gifts"][gift] = "given" if points < 0 else "received"
        try:
            write(key, account, IfMatch=etag)
            return account["gifts"][gift]
        except ClientError as err:
            if err.response["Error"]["Code"] not in ("PreconditionFailed", "ConditionalRequestConflict"):
                raise
            time.sleep(random.uniform(0.01, 0.1))


def settle(key):
    try:
        gift, _ = read(key)
    except s3.exceptions.NoSuchKey:
        return  # the other worker was here first
    outcome = enter(gift["from"], gift["id"], -gift["points"])
    if outcome == "given":
        enter(gift["to"], gift["id"], gift["points"])
    write(SETTLED + gift["id"] + ".json", gift | {"outcome": outcome})
    s3.delete_object(Bucket=BUCKET, Key=key)


def worker():
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=OPEN)
    for key in [obj["Key"] for page in pages for obj in page.get("Contents", [])]:
        settle(key)


def evening():
    """Accounts and gifts as the app has left them, with one gift that a stopped worker had begun."""
    rng = random.Random(70)
    for member in MEMBERS:
        write(f"{BASE}accounts/{member}.json", {"points": rng.randrange(50, 300), "gifts": {}})
    for n in range(24):
        giver, receiver = rng.sample(MEMBERS, 2)
        gift = {"id": f"g{n:04}", "from": giver, "to": receiver, "points": rng.randrange(5, 120)}
        write(f"{OPEN}{gift['id']}.json", gift)
        if n == 0:
            enter(giver, gift["id"], -gift["points"])


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    evening()
    with ThreadPoolExecutor(2) as pool:
        for job in [pool.submit(worker) for _ in range(2)]:
            job.result()
    for member in MEMBERS:
        account, _ = read(f"{BASE}accounts/{member}.json")
        refused = list(account["gifts"].values()).count("refused")
        print(f"{member:7} {account['points']:4} points, {refused} gifts refused")


if __name__ == "__main__":
    main()
