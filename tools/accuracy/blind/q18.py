"""Static site: upload the build, then give the hashed assets a long cache life."""
import gzip
import hashlib
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
SITE = "q18/site/"
TYPES = {"css": "text/css", "js": "text/javascript", "svg": "image/svg+xml", "html": "text/html"}
FOREVER = "public, max-age=31536000, immutable"
s3 = boto3.client("s3")


def build():
    files = {}
    for n in range(20):
        for kind in ("css", "js", "svg"):
            text = f"/* {kind} module {n} */\n" * 60
            tag = hashlib.sha256(text.encode()).hexdigest()[:10]
            files[f"assets/{kind}-{n:02d}.{tag}.{kind}"] = text
    files["index.html"] = "<!doctype html><title>Shop</title>\n"
    return files


def upload(entry):
    name, text = entry
    s3.put_object(
        Bucket=BUCKET,
        Key=SITE + name,
        Body=gzip.compress(text.encode()),
        ContentType=TYPES[name.rsplit(".", 1)[1]],
        ContentEncoding="gzip",
    )


def keep_forever(key):
    s3.copy_object(
        Bucket=BUCKET,
        Key=key,
        CopySource={"Bucket": BUCKET, "Key": key},
        CacheControl=FOREVER,
        MetadataDirective="REPLACE",
    )


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    with ThreadPoolExecutor(8) as pool:
        list(pool.map(upload, build().items()))

        pages = s3.get_paginator("list_objects_v2").paginate(
            Bucket=BUCKET, Prefix=f"{SITE}assets/"
        )
        assets = [o["Key"] for page in pages for o in page.get("Contents", [])]
        list(pool.map(keep_forever, assets))
    print("site up,", len(assets), "assets cached for a year")


if __name__ == "__main__":
    main()
