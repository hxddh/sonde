"""Seed bank: a small pipeline over the germination tests, each stage reading what the last one stored."""
import json
import random
import time
import uuid
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"t20/{uuid.uuid4().hex[:8]}/"
SETTLE_SECONDS = 1.2
s3 = boto3.client("s3")


def load_stage(stage):
    """All documents of a stage."""
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=f"{BASE}{stage}/")
    keys = [obj["Key"] for page in pages for obj in page.get("Contents", [])]
    with ThreadPoolExecutor(8) as pool:
        return list(pool.map(
            lambda key: json.loads(s3.get_object(Bucket=BUCKET, Key=key)["Body"].read()), keys
        ))


def store_stage(stage, documents):
    """Store the documents of a stage by name, ready for the next stage to list."""
    def put(item):
        s3.put_object(Bucket=BUCKET, Key=f"{BASE}{stage}/{item[0]}.json", Body=json.dumps(item[1]))

    with ThreadPoolExecutor(8) as pool:
        list(pool.map(put, documents.items()))
    time.sleep(SETTLE_SECONDS)  # let the new keys show up in the listing
    print(f"{stage}: {len(documents)} files")


def trays(count):
    """The counts from the growth chambers."""
    rng = random.Random(19)
    return {
        f"tray-{n:03d}": {
            "tray": n,
            "species": rng.choice(["rye", "vetch", "poppy", "flax", "clover"]),
            "sown": 50,
            "sprouted": rng.choice([None, *range(12, 51)]),
        }
        for n in range(count)
    }


def clean(rows):
    return {f"tray-{r['tray']:03d}": r for r in rows if r["sprouted"] is not None}


def by_species(rows):
    groups = defaultdict(lambda: {"trays": 0, "sown": 0, "sprouted": 0})
    for row in rows:
        group = groups[row["species"]]
        group["trays"] += 1
        group["sown"] += row["sown"]
        group["sprouted"] += row["sprouted"]
    return {name: {"species": name, **group} for name, group in groups.items()}


def verdicts(rows):
    result = {}
    for row in rows:
        rate = row["sprouted"] / row["sown"]
        result[row["species"]] = {**row, "rate": round(rate, 3), "resow": rate < 0.6}
    return result


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    store_stage("raw", trays(60))
    store_stage("clean", clean(load_stage("raw")))
    store_stage("species", by_species(load_stage("clean")))
    store_stage("verdicts", verdicts(load_stage("species")))
    for row in sorted(load_stage("verdicts"), key=lambda r: r["rate"]):
        print(f"{row['species']:8} {row['rate']:.0%}{'  resow' if row['resow'] else ''}")


if __name__ == "__main__":
    main()
