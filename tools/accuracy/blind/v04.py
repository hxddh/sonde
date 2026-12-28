"""Test laboratory: release the certificates that the head of the laboratory has signed off.

Certificates wait in review/ with status "draft" in their metadata. On release they go to released/, where the
customer portal shows the status, the person who released it and the date from the object's metadata.
"""
import json
import random
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"v04/{uuid.uuid4().hex[:8]}/"
REVIEW = BASE + "review/"
RELEASED = BASE + "released/"
SIGNOFFS = BASE + "signoffs/2026-04-22.json"
s3 = boto3.client("s3")


def week_of_testing():
    """Draft certificates from the benches, and the list of those signed off."""
    rng = random.Random(404)
    numbers = [f"C26-{n:04}" for n in range(310, 350)]

    def store(number):
        s3.put_object(
            Bucket=BUCKET,
            Key=f"{REVIEW}{number}.pdf",
            Body=b"%PDF-1.7\n" + rng.randbytes(30_000),
            ContentType="application/pdf",
            Metadata={"status": "draft", "method": rng.choice(["EN 12390", "ISO 6892", "ISO 148"])},
        )

    with ThreadPoolExecutor(8) as pool:
        list(pool.map(store, numbers))
    signed = [
        {"number": number, "by": rng.choice(["h.lindqvist", "o.baptiste"])}
        for number in numbers
        if rng.random() < 0.7
    ]
    s3.put_object(Bucket=BUCKET, Key=SIGNOFFS, Body=json.dumps(signed), ContentType="application/json")


def release(signoff):
    """File one certificate as released and take it off the review pile."""
    source = f"{REVIEW}{signoff['number']}.pdf"
    try:
        s3.copy_object(
            Bucket=BUCKET,
            Key=f"{RELEASED}{signoff['number']}.pdf",
            CopySource={"Bucket": BUCKET, "Key": source},
            Metadata={
                "status": "released",
                "released-by": signoff["by"],
                "released-on": "2026-04-22",
            },
            ContentType="application/pdf",
        )
    except ClientError as err:
        if err.response["Error"]["Code"] in ("NoSuchKey", "404"):
            return False  # released by an earlier run
        raise
    s3.delete_object(Bucket=BUCKET, Key=source)
    return True


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    week_of_testing()

    signoffs = json.loads(s3.get_object(Bucket=BUCKET, Key=SIGNOFFS)["Body"].read())
    with ThreadPoolExecutor(8) as pool:
        done = list(pool.map(release, signoffs))
    print(f"{sum(done)} certificates released, {len(done) - sum(done)} had been before")


if __name__ == "__main__":
    main()
