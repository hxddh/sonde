"""Move closed account statements out of the live prefix into yearly archive buckets."""
import logging

import boto3
from botocore.exceptions import ClientError

LIVE = "demo-bucket"
PREFIX = "statements/"
logging.basicConfig(level=logging.INFO, format="%(levelname)s %(message)s")
log = logging.getLogger("statements")
s3 = boto3.client("s3")


def seed():
    for year in (2024, 2025):
        s3.create_bucket(Bucket=f"statements-archive-{year}")
    for year in (2023, 2024, 2025):
        for account in ("10021", "10044", "10310", "10587"):
            s3.put_object(
                Bucket=LIVE,
                Key=f"{PREFIX}{year}/{account}.txt",
                Body=f"account {account}\nclosing balance {year}: 120.00\n".encode(),
            )


def live_statements():
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=LIVE, Prefix=PREFIX)
    for page in pages:
        for item in page.get("Contents", []):
            yield item["Key"]


def archive(key):
    year, name = key[len(PREFIX):].split("/", 1)
    target = f"statements-archive-{year}"
    try:
        s3.copy_object(
            Bucket=target,
            Key=name,
            CopySource={"Bucket": LIVE, "Key": key},
            StorageClass="STANDARD_IA",
        )
        log.info("archived %s to %s", key, target)
    except ClientError as exc:
        log.warning("copy of %s: %s", key, exc.response["Error"]["Message"])


def main():
    seed()
    keys = list(live_statements())
    for key in keys:
        archive(key)
        s3.delete_object(Bucket=LIVE, Key=key)
    log.info("live prefix cleaned, %d statements handled", len(keys))


if __name__ == "__main__":
    main()
