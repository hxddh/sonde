"""Partner feed: look at the drop folder on every round and load what is new."""
import csv
import io
import random
from concurrent.futures import ThreadPoolExecutor

import boto3
import s3fs
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
DROP = f"{BUCKET}/q06/drop"
ROUNDS = 3


def deliver(partner, round_no):
    def send(n):
        rng = random.Random(f"{round_no}-{n}")
        out = io.StringIO()
        rows = csv.writer(out)
        rows.writerow(["item", "price"])
        rows.writerows([f"item-{rng.randint(1, 999)}", rng.randint(1, 500)] for _ in range(50))
        partner.put_object(
            Bucket=BUCKET, Key=f"q06/drop/r{round_no}-{n:02d}.csv", Body=out.getvalue()
        )

    with ThreadPoolExecutor(8) as pool:
        list(pool.map(send, range(15)))


def load(fs, seen):
    fresh = [path for path in fs.ls(DROP, detail=False) if path not in seen]
    if not fresh:
        return 0, 0
    rows = value = 0
    for body in fs.cat(fresh).values():
        for row in csv.DictReader(io.StringIO(body.decode())):
            rows += 1
            value += int(row["price"])
    seen.update(fresh)
    return rows, value


def main():
    partner = boto3.client("s3")
    try:
        partner.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass

    fs = s3fs.S3FileSystem()
    seen = set()
    for round_no in range(ROUNDS):
        deliver(partner, round_no)
        rows, value = load(fs, seen)
        print("round", round_no, "rows", rows, "value", value)
    print("files loaded", len(seen))


if __name__ == "__main__":
    main()
