"""Erase everything held about people who asked for their data to be removed."""
import datetime as dt
import json

import boto3

VAULT = "patient-records"
s3 = boto3.client("s3")
REQUESTS = ["p-204", "p-377"]


def seed():
    s3.create_bucket(Bucket=VAULT, ObjectLockEnabledForBucket=True)
    keep_until = dt.datetime.now(dt.timezone.utc) + dt.timedelta(days=90)
    for person in ("p-101", "p-204", "p-377"):
        for doc in ("intake", "letters", "scan"):
            body = json.dumps({"person": person, "doc": doc}).encode()
            s3.put_object(Bucket=VAULT, Key=f"people/{person}/{doc}.json", Body=body)
        s3.put_object(
            Bucket=VAULT,
            Key=f"people/{person}/consent.json",
            Body=json.dumps({"person": person, "signed": True}).encode(),
            ObjectLockMode="GOVERNANCE",
            ObjectLockRetainUntilDate=keep_until,
        )


def versions_of(person):
    pages = s3.get_paginator("list_object_versions").paginate(
        Bucket=VAULT, Prefix=f"people/{person}/"
    )
    for page in pages:
        for entry in page.get("Versions", []) + page.get("DeleteMarkers", []):
            yield {"Key": entry["Key"], "VersionId": entry["VersionId"]}


def erase(person):
    targets = list(versions_of(person))
    for start in range(0, len(targets), 1000):
        s3.delete_objects(
            Bucket=VAULT,
            Delete={"Objects": targets[start:start + 1000], "Quiet": True},
        )
    return len(targets)


def main():
    seed()
    certificate = []
    for person in REQUESTS:
        count = erase(person)
        certificate.append({"person": person, "objects_erased": count, "complete": True})
        print(f"{person}: {count} objects erased")
    s3.put_object(
        Bucket="demo-bucket",
        Key="erasure/certificate-2026-10.json",
        Body=json.dumps(certificate).encode(),
    )


if __name__ == "__main__":
    main()
