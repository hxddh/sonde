"""Resolve the effective settings for each tenant and write the rendered files."""
import json

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
s3 = boto3.client("s3")

DEFAULTS = {"theme": "light", "currency": "EUR", "page_size": 25, "sso": False}
TENANTS = ["acme", "birchwood", "corvid", "dunmore", "elmtree"]
OVERRIDES = {
    "birchwood": {"currency": "GBP", "page_size": 50},
    "elmtree": {"sso": True},
}


def seed():
    s3.put_object(
        Bucket=BUCKET,
        Key="settings/defaults.json",
        Body=json.dumps(DEFAULTS).encode(),
        ContentType="application/json",
    )
    for tenant, values in OVERRIDES.items():
        s3.put_object(
            Bucket=BUCKET,
            Key=f"settings/tenants/{tenant}.json",
            Body=json.dumps(values).encode(),
            ContentType="application/json",
        )


def read_json(key):
    return json.loads(s3.get_object(Bucket=BUCKET, Key=key)["Body"].read())


def tenant_override(tenant):
    """Most tenants run on the defaults and have no file of their own."""
    try:
        return read_json(f"settings/tenants/{tenant}.json")
    except ClientError as exc:
        if exc.response["Error"]["Code"] == "NoSuchKey":
            return {}
        raise


def main():
    seed()
    defaults = read_json("settings/defaults.json")
    for tenant in TENANTS:
        override = tenant_override(tenant)
        effective = {**defaults, **override}
        s3.put_object(
            Bucket=BUCKET,
            Key=f"rendered/{tenant}/settings.json",
            Body=json.dumps(effective, sort_keys=True).encode(),
            ContentType="application/json",
        )
        source = "override" if override else "defaults"
        print(f"{tenant}: {source} -> {effective}")


if __name__ == "__main__":
    main()
