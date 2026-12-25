"""Follow a part up through its assemblies in a bill of materials."""
import os
import random
import struct

import boto3
import s3fs
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
PATH = f"{BUCKET}/p17/bom.dat"
RECORD = struct.Struct("<iid496s")  # part, parent, weight, description
PARTS = 9_000


def seed(fs):
    order = list(range(PARTS))
    random.Random(17).shuffle(order)
    parent = [-1] * PARTS
    for level in range(1, PARTS):
        parent[order[level]] = order[level - 1] if level % 45 else -1
    data = b"".join(RECORD.pack(p, parent[p], p % 13 / 4, b"part %d" % p) for p in range(PARTS))
    fs.pipe_file(PATH, data)
    return order[44]


def load_part(fs, number):
    with fs.open(PATH, "rb") as f:
        f.seek(number * RECORD.size)
        return RECORD.unpack(f.read(RECORD.size))


def main():
    try:
        boto3.client("s3").create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    fs = s3fs.S3FileSystem(client_kwargs={"endpoint_url": os.environ["AWS_ENDPOINT_URL"]})
    number, weight, depth = seed(fs), 0.0, 0
    while number != -1:
        _, number, w, _ = load_part(fs, number)
        weight += w
        depth += 1
    print(depth, "levels,", weight, "kg")


main()
