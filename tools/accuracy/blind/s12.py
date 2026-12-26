"""Monthly statements: several schedulers run this job; a lock object per tenant keeps them apart."""
import json
import logging
import os
import random
import time
from datetime import datetime, timezone

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
MONTH = "2024-04"
TENANTS = ["acorn", "bramble", "clover", "dahlia", "elder", "fennel"]
log = logging.getLogger("statements")
s3 = boto3.client("s3")


def usage_key(tenant):
    return f"s12/usage/{MONTH}/{tenant}.json"


def deliver_usage(tenant):
    rng = random.Random(tenant)
    rows = [{"sku": f"api-{n}", "units": rng.randint(1, 5000)} for n in range(40)]
    s3.put_object(Bucket=BUCKET, Key=usage_key(tenant), Body=json.dumps(rows))


def exists(key):
    try:
        s3.head_object(Bucket=BUCKET, Key=key)
        return True
    except ClientError as err:
        if err.response["Error"]["Code"] != "404":
            raise
        return False


def lock(key):
    holder = {"pid": os.getpid(), "since": datetime.now(timezone.utc).isoformat()}
    try:
        s3.put_object(Bucket=BUCKET, Key=key, Body=json.dumps(holder), IfNoneMatch="*")
        return True
    except ClientError as err:
        if err.response["Error"]["Code"] in ("PreconditionFailed", "ConditionalRequestConflict"):
            return False
        raise


def make_statement(tenant, target):
    rows = json.loads(s3.get_object(Bucket=BUCKET, Key=usage_key(tenant))["Body"].read())
    total = sum(r["units"] * 0.002 for r in rows)
    body = json.dumps({"tenant": tenant, "month": MONTH, "total": round(total, 2), "lines": rows})
    s3.put_object(Bucket=BUCKET, Key=target, Body=body, ContentType="application/json")


def run_once():
    made = []
    for tenant in TENANTS:
        target = f"s12/statements/{MONTH}/{tenant}.json"
        lock_key = f"s12/locks/{MONTH}/{tenant}"
        if exists(target):
            continue
        if not lock(lock_key):
            log.info("%s is being done elsewhere", tenant)
            continue
        try:
            make_statement(tenant, target)
            s3.delete_object(Bucket=BUCKET, Key=lock_key)
            made.append(tenant)
        except (ClientError, ValueError) as err:
            log.warning("%s: %s; next run will try again", tenant, err)
    return made


def main():
    logging.basicConfig(level=logging.WARNING)
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    for tenant in TENANTS:
        if tenant != "dahlia":  # metering is late with this one
            deliver_usage(tenant)
    print("run 1:", run_once())
    deliver_usage("dahlia")
    for n in (2, 3, 4):
        time.sleep(0.5)
        print(f"run {n}:", run_once())


if __name__ == "__main__":
    main()
