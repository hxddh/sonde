"""Worker for an order queue kept in S3: inbox/ holds what is to do, done/ what is finished."""
import json
import random
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
PRICES = {"tea": 450, "mug": 1200, "tin": 800, "filter": 300}
s3 = boto3.client("s3")


def shop(n):
    """The web shop: leaves an order in the inbox."""
    rng = random.Random(n)
    lines = [{"item": i, "count": rng.randint(1, 4)} for i in rng.sample(sorted(PRICES), 2)]
    order = {"id": uuid.uuid4().hex, "country": rng.choice(["DE", "FR", "PT"]), "lines": lines}
    s3.put_object(Bucket=BUCKET, Key=f"r20/inbox/{order['id']}.json", Body=json.dumps(order))


def waiting():
    keys = []
    for page in s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix="r20/inbox/"):
        keys += [o["Key"] for o in page.get("Contents", [])]
    return keys


def make_invoice(order):
    net = sum(PRICES[line["item"]] * line["count"] for line in order["lines"])
    vat = {"DE": 19, "FR": 20, "PT": 23}[order["country"]]
    return {"order": order["id"], "net": net, "vat": net * vat // 100, "lines": order["lines"]}


def process(key):
    done = key.replace("/inbox/", "/done/")
    s3.copy_object(Bucket=BUCKET, Key=done, CopySource={"Bucket": BUCKET, "Key": key})
    s3.delete_object(Bucket=BUCKET, Key=key)

    order = json.loads(s3.get_object(Bucket=BUCKET, Key=done)["Body"].read())
    invoice = make_invoice(order)
    s3.put_object(
        Bucket=BUCKET,
        Key=f"r20/invoices/{order['id']}.json",
        Body=json.dumps(invoice),
        ContentType="application/json",
    )
    return invoice["net"] + invoice["vat"]


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    with ThreadPoolExecutor(6) as pool:
        list(pool.map(shop, range(60)))
        amounts = list(pool.map(process, waiting()))
    print(f"{len(amounts)} orders invoiced, {sum(amounts) / 100:.2f} in all")


if __name__ == "__main__":
    main()
