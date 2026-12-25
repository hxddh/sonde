"""Word counts over a corpus: mappers leave partial counts, one reducer adds them up."""
import json
import random
import uuid
from collections import Counter
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
WORDS = "river stone cloud ember field harbor lantern meadow north orchard pine quarry".split()
s3 = boto3.client("s3")


def seed(n):
    rng = random.Random(n)
    text = " ".join(rng.choices(WORDS, k=4000))
    s3.put_object(Bucket=BUCKET, Key=f"q12/corpus/{n:03d}.txt", Body=text.encode())


def map_one(job):
    n, scratch = job
    text = s3.get_object(Bucket=BUCKET, Key=f"q12/corpus/{n:03d}.txt")["Body"].read().decode()
    key = f"{scratch}{n:03d}.json"
    s3.put_object(
        Bucket=BUCKET,
        Key=key,
        Body=json.dumps(Counter(text.split())),
        StorageClass="STANDARD_IA",
    )
    return key


def load(key):
    return Counter(json.loads(s3.get_object(Bucket=BUCKET, Key=key)["Body"].read()))


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    docs = range(100)
    scratch = f"q12/scratch/{uuid.uuid4().hex}/"
    with ThreadPoolExecutor(8) as pool:
        list(pool.map(seed, docs))
        partials = list(pool.map(map_one, [(n, scratch) for n in docs]))
        totals = sum(pool.map(load, partials), Counter())

    s3.put_object(Bucket=BUCKET, Key="q12/result/counts.json", Body=json.dumps(totals))
    answer = s3.delete_objects(
        Bucket=BUCKET, Delete={"Objects": [{"Key": k} for k in partials], "Quiet": True}
    )
    if answer.get("Errors"):
        raise RuntimeError(answer["Errors"][0])
    print(sum(totals.values()), "words; top", totals.most_common(3))


if __name__ == "__main__":
    main()
