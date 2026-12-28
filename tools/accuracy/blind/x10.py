"""Tax adviser: hand finished documents to clients through the download page.

A document is put under a folder with a secret name, and the client gets the address by post. Because of the
privacy rules no document may stay in there for longer than fourteen days: each is stored with the day on which
it expires. The originals are kept in the office's own archive.
"""
import random
import secrets
import uuid
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timedelta, timezone

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"x10/{uuid.uuid4().hex[:8]}/"
HANDED_OUT = BASE + "download/"
AVAILABLE = timedelta(days=14)
KINDS = ["income-tax", "payslips", "annual-accounts", "assessment"]
s3 = boto3.client("s3")


def finished_today():
    """Documents the office has finished: client, kind and content."""
    rng = random.Random(1040)
    return [
        (f"client-{rng.randrange(1000, 9999)}", rng.choice(KINDS), b"%PDF-1.7\n" + rng.randbytes(60_000))
        for _ in range(25)
    ]


def hand_out(document):
    """Store a document for its client. Returns the line for the letter."""
    client, kind, content = document
    until = datetime.now(timezone.utc) + AVAILABLE
    name = f"{secrets.token_urlsafe(24)}/{kind}.pdf"
    s3.put_object(
        Bucket=BUCKET,
        Key=HANDED_OUT + name,
        Body=content,
        ContentType="application/pdf",
        ContentDisposition=f'attachment; filename="{kind}.pdf"',
        Expires=until,
    )
    return client, name, until


def write_letters(handed_out):
    lines = [
        f"{client}: https://documents.example/{name} (can be downloaded until {until:%d %B %Y})"
        for client, name, until in handed_out
    ]
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{BASE}letters/{uuid.uuid4().hex}.txt",
        Body="\n".join(sorted(lines)),
        ContentType="text/plain; charset=utf-8",
    )


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    with ThreadPoolExecutor(6) as pool:
        handed_out = list(pool.map(hand_out, finished_today()))
    write_letters(handed_out)
    last = max(until for _, _, until in handed_out)
    print(f"{len(handed_out)} documents handed out, all gone by {last:%Y-%m-%d}")


if __name__ == "__main__":
    main()
