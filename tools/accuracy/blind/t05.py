"""Insurance office: tell the clerk which of this week's leaving customers still have open claims.

Claims are filed under claims/<customer>/open/ and moved to claims/<customer>/settled/ later.
"""
import json
import random
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"t05/{uuid.uuid4().hex[:8]}/claims/"
LEAVING = ["C-1003", "C-1010", "C-1017", "C-1021", "C-1028", "C-1034"]
s3 = boto3.client("s3")


def file_claims():
    """The claims the other departments have filed over the years."""
    rng = random.Random(8)
    claims = []
    for n in range(1000, 1040):
        customer = f"C-{n}"
        for c in range(rng.randrange(1, 9)):
            state = "open" if n % 7 != 2 and rng.random() < 0.5 else "settled"
            claims.append((f"{BASE}{customer}/{state}/{c:05d}.json", {"amount": rng.randrange(50, 4000)}))

    def put(claim):
        s3.put_object(Bucket=BUCKET, Key=claim[0], Body=json.dumps(claim[1]))

    with ThreadPoolExecutor(8) as pool:
        list(pool.map(put, claims))


def has_open_claim(customer):
    page = s3.list_objects_v2(Bucket=BUCKET, Prefix=f"{BASE}{customer}/open/", MaxKeys=1)
    return page["KeyCount"] > 0


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    file_claims()
    with ThreadPoolExecutor(6) as pool:
        answers = dict(zip(LEAVING, pool.map(has_open_claim, LEAVING)))
    for customer, is_open in answers.items():
        print(customer, "has open claims, keep the file" if is_open else "can be closed")


if __name__ == "__main__":
    main()
