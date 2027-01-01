"""Pull the partner files named in the nightly manifest into the warehouse prefix."""
import json
import sys

import boto3
from botocore.exceptions import ClientError

INBOUND = "partner-inbound"
WAREHOUSE = "demo-bucket"
MANIFEST = "2026-10-14/manifest.json"
s3 = boto3.client("s3")


def seed():
    s3.create_bucket(Bucket=INBOUND)
    names = ["bookings.csv", "cancellations.csv", "guests.csv", "rates.csv", "rooms.csv"]
    for name in names:
        if name != "guests.csv":
            s3.put_object(
                Bucket=INBOUND,
                Key=f"2026-10-14/{name}",
                Body=f"id,value\n1,{name}\n".encode(),
            )
    s3.put_object(Bucket=INBOUND, Key=MANIFEST, Body=json.dumps({"files": names}).encode())


def pull(name):
    s3.copy_object(
        Bucket=WAREHOUSE,
        Key=f"warehouse/partner/2026-10-14/{name}",
        CopySource={"Bucket": INBOUND, "Key": f"2026-10-14/{name}"},
    )


def main():
    seed()
    manifest = json.loads(s3.get_object(Bucket=INBOUND, Key=MANIFEST)["Body"].read())
    failures = {}
    for name in manifest["files"]:
        try:
            pull(name)
            print(f"pulled {name}")
        except ClientError as exc:
            failures[name] = exc.response["Error"]["Code"]
            print(f"FAILED {name}: {exc}", file=sys.stderr)

    if failures:
        print(
            f"{len(failures)} of {len(manifest['files'])} files missing: {failures}; "
            "load not released",
            file=sys.stderr,
        )
        return 1
    s3.put_object(Bucket=WAREHOUSE, Key="warehouse/partner/2026-10-14/_READY", Body=b"")
    print("load released")
    return 0


if __name__ == "__main__":
    sys.exit(main())
