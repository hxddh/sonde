"""Back end of a document viewer: hands out the pages of scanned contracts."""
import random
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
CONTRACTS = 4
PAGES = 11


def storage():
    return boto3.session.Session().client("s3")


def page_key(contract, page):
    return f"r10/contracts/{contract:04d}/page-{page:03d}.png"


def seed():
    client = storage()
    try:
        client.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass

    def put(job):
        rng = random.Random(repr(job))
        client.put_object(
            Bucket=BUCKET,
            Key=page_key(*job),
            Body=b"\x89PNG\r\n\x1a\n" + rng.randbytes(rng.randint(20, 60) * 1024),
            ContentType="image/png",
        )

    with ThreadPoolExecutor(8) as pool:
        list(pool.map(put, [(c, p) for c in range(CONTRACTS) for p in range(PAGES)]))


def get_page(contract, page):
    """GET /contracts/<contract>/pages/<page>"""
    try:
        answer = storage().get_object(Bucket=BUCKET, Key=page_key(contract, page))
    except ClientError as err:
        if err.response["Error"]["Code"] == "NoSuchKey":
            return 404, {}, b"no such page"
        raise
    headers = {
        "Content-Type": answer["ContentType"],
        "ETag": answer["ETag"],
        "Cache-Control": "private, max-age=3600",
    }
    return 200, headers, answer["Body"].read()


def main():
    seed()
    # readers leafing through a contract each, one page past the end as well
    views = [(c, p) for p in range(PAGES + 1) for c in range(CONTRACTS)]
    with ThreadPoolExecutor(4) as workers:
        answers = list(workers.map(lambda view: get_page(*view), views))
    served = [body for status, _, body in answers if status == 200]
    print(f"{len(answers)} requests, {len(served)} pages, {sum(map(len, served)) / 1e6:.1f} MB")


if __name__ == "__main__":
    main()
