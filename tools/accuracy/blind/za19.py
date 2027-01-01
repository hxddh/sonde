"""Build the staff directory page; photos live in a new bucket, older ones in the legacy one."""
import html

import boto3
from botocore.exceptions import ClientError

PHOTOS = "demo-bucket"
LEGACY = "intranet-legacy"
PLACEHOLDER = "photos/placeholder.svg"
s3 = boto3.client("s3")

STAFF = {
    "amara": "new",
    "bela": "legacy",
    "chen": "new",
    "dov": None,
    "esra": "legacy",
    "finn": None,
}


def seed():
    s3.create_bucket(Bucket=LEGACY)
    s3.put_object(Bucket=PHOTOS, Key=PLACEHOLDER, Body=b"<svg><circle r='8'/></svg>")
    for name, where in STAFF.items():
        if where == "new":
            s3.put_object(Bucket=PHOTOS, Key=f"photos/{name}.jpg", Body=b"JPEG " + name.encode())
        elif where == "legacy":
            s3.put_object(Bucket=LEGACY, Key=f"staff/{name}.jpg", Body=b"JPEG " + name.encode())


def fetch(bucket, key):
    try:
        return s3.get_object(Bucket=bucket, Key=key)["Body"].read()
    except s3.exceptions.NoSuchKey:
        return None


def photo(name, placeholder):
    data = fetch(PHOTOS, f"photos/{name}.jpg")
    if data is not None:
        return data, "current"
    data = fetch(LEGACY, f"staff/{name}.jpg")
    if data is not None:
        return data, "legacy"
    return placeholder, "placeholder"


def main():
    seed()
    placeholder = s3.get_object(Bucket=PHOTOS, Key=PLACEHOLDER)["Body"].read()
    rows = []
    for name in sorted(STAFF):
        data, source = photo(name, placeholder)
        rows.append(f"<li data-source='{source}'>{html.escape(name.title())} ({len(data)} bytes)</li>")
        print(f"{name}: {source}")
    page = "<ul>\n" + "\n".join(rows) + "\n</ul>\n"
    try:
        s3.put_object(Bucket=PHOTOS, Key="site/staff.html", Body=page.encode(), ContentType="text/html")
    except ClientError as exc:
        raise SystemExit(f"page not written: {exc}")


if __name__ == "__main__":
    main()
