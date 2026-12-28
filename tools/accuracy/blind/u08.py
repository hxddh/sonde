"""Web shop: give the files of the shop's site that were stored without Cache-Control the header they need."""
import gzip
import uuid
from collections import Counter
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"u08/{uuid.uuid4().hex[:8]}/"
SITE = BASE + "site/"
CACHE = "public, max-age=86400"
KEPT = (
    "ContentType", "ContentEncoding", "ContentLanguage", "ContentDisposition",
    "Metadata", "StorageClass", "WebsiteRedirectLocation",
)
s3 = boto3.client("s3")


def old_site():
    """The site as the agency left it: some files have the header, most do not."""
    page = ("<!doctype html><title>Shop</title>" + "<p>oak table</p>" * 300).encode()
    for n in range(40):
        s3.put_object(
            Bucket=BUCKET, Key=f"{SITE}en/product-{n:03}.html", Body=gzip.compress(page),
            ContentType="text/html; charset=utf-8", ContentEncoding="gzip", ContentLanguage="en",
            Metadata={"product": str(n)}, Tagging="owner=shop",
        )
    for n in range(25):
        extra = {"CacheControl": CACHE} if n % 5 == 0 else {}
        s3.put_object(
            Bucket=BUCKET, Key=f"{SITE}img/{n:03}.webp", Body=bytes([n]) * 30_000,
            ContentType="image/webp", Metadata={"camera": "studio-2"}, **extra,
        )
    for n in range(6):
        s3.put_object(
            Bucket=BUCKET, Key=f"{SITE}manuals/{n}.pdf", Body=b"%PDF-1.7\n" + bytes([n]) * 200_000,
            ContentType="application/pdf", ContentDisposition=f'attachment; filename="manual-{n}.pdf"',
            StorageClass="STANDARD_IA",
        )


def add_header(key):
    """Set Cache-Control on one file unless it has one. Returns what was done."""
    for _ in range(5):
        try:
            head = s3.head_object(Bucket=BUCKET, Key=key)
        except ClientError as err:
            if err.response["Error"]["Code"] == "404":
                return "gone"
            raise
        if head.get("CacheControl"):
            return "had it"
        try:
            s3.copy_object(
                Bucket=BUCKET,
                Key=key,
                CopySource={"Bucket": BUCKET, "Key": key},
                CopySourceIfMatch=head["ETag"],
                IfMatch=head["ETag"],
                MetadataDirective="REPLACE",
                CacheControl=CACHE,
                **{name: head[name] for name in KEPT if name in head},
            )
            return "added"
        except ClientError as err:
            if err.response["Error"]["Code"] not in (
                "PreconditionFailed", "ConditionalRequestConflict", "NoSuchKey",
            ):
                raise
    raise RuntimeError(f"{key} keeps changing")


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    old_site()
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=SITE)
    keys = [obj["Key"] for page in pages for obj in page.get("Contents", [])]
    with ThreadPoolExecutor(8) as pool:
        done = Counter(pool.map(add_header, keys))
    print(f"{len(keys)} files:", ", ".join(f"{count} {what}" for what, count in done.items()))


if __name__ == "__main__":
    main()
