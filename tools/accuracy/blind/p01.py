"""Pick up new sensor files as they land and keep a running total per site."""
import json
from collections import Counter
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
INBOX = "p01/inbox/"
CURSOR_KEY = "p01/state/cursor.json"
SITES = ["ams", "bru", "cdg", "dub", "fra", "lis"]
# minutes between the reading and its upload: some sites have a slow uplink
UPLINK_DELAY = {"dub": 2, "lis": 3}

s3 = boto3.client("s3")
pool = ThreadPoolExecutor(8)


def field_uploads(minute):
    """What the sites send during this minute; files are named by reading time."""
    def send(site):
        taken = minute - UPLINK_DELAY.get(site, 0)
        if taken < 0:
            return
        body = json.dumps({"site": site, "minute": taken, "kwh": 5 + taken % 7})
        s3.put_object(Bucket=BUCKET, Key=f"{INBOX}2024-05-01T10-{taken:02d}/{site}.json", Body=body)
    list(pool.map(send, SITES))


def read_json(key):
    return json.loads(s3.get_object(Bucket=BUCKET, Key=key)["Body"].read())


def poll(cursor, totals):
    args = {"Bucket": BUCKET, "Prefix": INBOX}
    if cursor:
        args["StartAfter"] = cursor
    keys = []
    for page in s3.get_paginator("list_objects_v2").paginate(**args):
        keys += [o["Key"] for o in page.get("Contents", [])]
    for rec in pool.map(read_json, keys):
        totals[rec["site"]] += rec["kwh"]
    return keys[-1] if keys else cursor


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    cursor, totals = None, Counter()
    for minute in range(20):
        field_uploads(minute)
        cursor = poll(cursor, totals)
        s3.put_object(Bucket=BUCKET, Key=CURSOR_KEY,
                      Body=json.dumps({"cursor": cursor, "totals": totals}))
    print(dict(totals))


main()
