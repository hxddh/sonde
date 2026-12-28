"""Rent letters of a housing association.

Once a year each tenant gets a letter with the new rent. The letters are made from a few templates,
several at a time. A letter is put in a staging place first and looked at there (the portal shows
whatever lies under letters/ at once, so nothing unchecked may appear), then copied to the tenant's
folder.
"""
import os
import random
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

ENDPOINT = os.environ["AWS_ENDPOINT_URL"]
BUCKET = "demo-bucket"
ROOT = f"y06/{uuid.uuid4().hex[:8]}"
TEMPLATES = {
    "increase": "<h1>Your rent from July</h1><p>Dear {name},</p><p>the rent of {flat} rises to {rent} EUR.</p>",
    "unchanged": "<h1>Your rent from July</h1><p>Dear {name},</p><p>the rent of {flat} stays {rent} EUR.</p>",
    "garage": "<h1>Your garage</h1><p>Dear {name},</p><p>the garage of {flat} costs {rent} EUR from July.</p>",
}
FOOTER = "<footer>" + "Housing association Am Wehr. " * 40 + "</footer>"

s3 = boto3.client("s3", endpoint_url=ENDPOINT)


def tenants():
    rng = random.Random(8)
    names = ["Okafor", "Lindqvist", "Marin", "Dubois", "Yilmaz", "Novak", "Santos", "Haddad"]
    for n in range(90):
        yield {
            "tenant": f"T{n:04d}",
            "name": f"{rng.choice('ABCDEFGHJKLM')}. {rng.choice(names)}",
            "flat": f"Weir Lane {rng.randrange(1, 60)}/{rng.randrange(1, 9)}",
            "rent": rng.randrange(410, 1250),
            "template": rng.choices(list(TEMPLATES), [6, 3, 1])[0],
        }


def check(key):
    """The letter must be longer than its mere footer and be a page the portal can show."""
    head = s3.head_object(Bucket=BUCKET, Key=key)
    if head["ContentLength"] <= len(FOOTER) or not head["ContentType"].startswith("text/html"):
        raise ValueError(f"{key}: not a letter")


def publish(tenant):
    html = (TEMPLATES[tenant["template"]].format(**tenant) + FOOTER).encode()
    staged = f"{ROOT}/staging/{tenant['template']}.html"
    final = f"{ROOT}/letters/{tenant['tenant']}/rent-2026.html"
    s3.put_object(Bucket=BUCKET, Key=staged, Body=html, ContentType="text/html; charset=utf-8")
    check(staged)
    s3.copy_object(Bucket=BUCKET, Key=final, CopySource={"Bucket": BUCKET, "Key": staged})
    return final


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError as err:
        if err.response["Error"]["Code"] not in ("BucketAlreadyOwnedByYou", "BucketAlreadyExists"):
            raise
    with ThreadPoolExecutor(8) as pool:
        letters = list(pool.map(publish, tenants()))
    for template in TEMPLATES:
        s3.delete_object(Bucket=BUCKET, Key=f"{ROOT}/staging/{template}.html")
    print(f"{len(letters)} letters published, the last one is {letters[-1]}")


if __name__ == "__main__":
    main()
