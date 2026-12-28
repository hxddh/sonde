"""Insurance: keep the documents of each claim, and remove them when the claim is closed for good.

Many letters and forms are the same from claim to claim, so a document is stored once, under its hash.
A claim's folder.json says which documents it holds.
"""
import hashlib
import json
import random
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"u15/{uuid.uuid4().hex[:8]}/"
s3 = boto3.client("s3")


def folder_key(claim):
    return f"{BASE}claims/{claim}/folder.json"


def document_key(digest):
    return f"{BASE}documents/{digest}"


def store_document(content):
    digest = hashlib.sha256(content).hexdigest()
    s3.put_object(Bucket=BUCKET, Key=document_key(digest), Body=content, ContentType="application/pdf")
    return digest


def open_claim(claim, documents):
    """Store the documents of a claim, then its folder."""
    with ThreadPoolExecutor(4) as pool:
        digests = list(pool.map(store_document, documents.values()))
    folder = {"claim": claim, "documents": dict(zip(documents, digests))}
    s3.put_object(Bucket=BUCKET, Key=folder_key(claim), Body=json.dumps(folder), ContentType="application/json")


def read_folder(claim):
    return json.loads(s3.get_object(Bucket=BUCKET, Key=folder_key(claim))["Body"].read())


def close_claim(claim):
    """The time for keeping the claim is over: remove its documents, then its folder."""
    digests = set(read_folder(claim)["documents"].values())
    answer = s3.delete_objects(
        Bucket=BUCKET,
        Delete={"Objects": [{"Key": document_key(digest)} for digest in digests], "Quiet": True},
    )
    if answer.get("Errors"):
        raise RuntimeError(f"claim {claim}: {answer['Errors'][:3]}")
    s3.delete_object(Bucket=BUCKET, Key=folder_key(claim))
    return len(digests)


def print_for_adjuster(claim):
    """The bytes to print for one claim, and the names of pages that could not be had."""
    size, unavailable = 0, []
    for name, digest in read_folder(claim)["documents"].items():
        try:
            size += len(s3.get_object(Bucket=BUCKET, Key=document_key(digest))["Body"].read())
        except s3.exceptions.NoSuchKey:
            unavailable.append(name)
    return size, unavailable


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    rng = random.Random(15)
    terms = {year: b"%PDF terms of " + str(year).encode() + rng.randbytes(60_000) for year in (2015, 2020)}
    claims = [f"C-{n}" for n in range(3100, 3112)]
    for n, claim in enumerate(claims):
        open_claim(claim, {
            "report.pdf": b"%PDF report " + rng.randbytes(20_000),
            "photo.pdf": b"%PDF photo " + rng.randbytes(45_000),
            "terms.pdf": terms[2015 if n < 6 else 2020],
        })

    for claim in claims[:3]:
        print(f"{claim} closed, {close_claim(claim)} documents removed")
    for claim in claims[4:8]:
        size, unavailable = print_for_adjuster(claim)
        note = f", not available: {', '.join(unavailable)}" if unavailable else ""
        print(f"{claim} printed, {size} bytes{note}")


if __name__ == "__main__":
    main()
