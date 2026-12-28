"""Museum: put the catalogue cards of a collection online, one small page per object."""
import html
import json
import random
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"u14/{uuid.uuid4().hex[:8]}/"
MATERIALS = ["bronze", "ivory", "limestone", "oak", "silver", "terracotta"]
KINDS = ["bowl", "brooch", "figurine", "key", "lamp", "seal"]
s3 = boto3.client("s3")


def collection(count):
    """The rows of the museum's inventory."""
    rng = random.Random(1887)
    for n in range(count):
        yield {
            "number": f"1887.{n + 1}",
            "title": f"{rng.choice(MATERIALS).title()} {rng.choice(KINDS)}",
            "century": rng.randrange(2, 19),
            "height_mm": rng.randrange(12, 640),
            "note": "Found near the river; gift of the society." if rng.random() < 0.3 else "",
        }


def card(item):
    rows = "".join(
        f"<tr><th>{html.escape(name)}</th><td>{html.escape(str(value))}</td></tr>"
        for name, value in item.items() if value != ""
    )
    return f"<!doctype html><meta charset=utf-8><title>{html.escape(item['title'])}</title><table>{rows}</table>"


def publish(item):
    """Store the card of one object and return its line for the index."""
    key = f"{BASE}cards/{item['number']}.html"
    page = card(item).encode()
    s3.put_object(
        Bucket=BUCKET,
        Key=key,
        Body=page,
        ContentType="text/html; charset=utf-8",
        CacheControl="max-age=3600",
    )
    return {"number": item["number"], "title": item["title"], "bytes": len(page)}


def publish_collection(items):
    index = []
    with ThreadPoolExecutor(max_workers=16) as pool:
        for item in items:
            index.append(pool.submit(publish, item).result())
    return index


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    index = publish_collection(collection(260))
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{BASE}cards/index.json",
        Body=json.dumps(index),
        ContentType="application/json",
    )
    print(len(index), "cards online,", sum(entry["bytes"] for entry in index), "bytes")


if __name__ == "__main__":
    main()
