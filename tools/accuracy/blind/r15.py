"""Map tiles in one pack file with an index beside it, rebuilt as the survey grows."""
import json
import random
import threading
import time
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
PACK = "r15/region-7/tiles.bin"
INDEX = "r15/region-7/tiles.idx"
s3 = boto3.client("s3")


def build_pack(edition):
    rng = random.Random(edition)
    index, blob = {}, bytearray()
    for n in range(300 + 40 * edition):
        tile = rng.randbytes(1500 + 60 * edition + rng.randint(0, 50))
        index[f"{n // 20}/{n % 20}"] = [len(blob), len(tile)]
        blob += tile
    return index, bytes(blob)


def publish(edition):
    index, blob = build_pack(edition)
    s3.put_object(Bucket=BUCKET, Key=PACK, Body=blob)
    s3.put_object(Bucket=BUCKET, Key=INDEX, Body=json.dumps(index))


class TileReader:
    def __init__(self):
        self.index = json.loads(s3.get_object(Bucket=BUCKET, Key=INDEX)["Body"].read())

    def tile(self, name):
        start, size = self.index[name]
        answer = s3.get_object(
            Bucket=BUCKET, Key=PACK, Range=f"bytes={start}-{start + size - 1}"
        )
        return answer["Body"].read()


def draw_map(session):
    """One visitor: open the region, then jump from place to place."""
    rng = random.Random(session)
    reader = TileReader()
    drawn = 0
    for _ in range(8):
        drawn += len(reader.tile(f"{rng.randint(0, 14)}/{rng.randint(0, 19)}"))
        time.sleep(0.06)
    return drawn


def surveyor():
    for edition in range(1, 7):
        time.sleep(0.7)
        publish(edition)


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    publish(0)
    updates = threading.Thread(target=surveyor)
    updates.start()
    with ThreadPoolExecutor(3) as visitors:
        drawn = sum(visitors.map(draw_map, range(24)))
    updates.join()
    print(f"24 maps drawn, {drawn / 1e6:.2f} MB of tiles")


if __name__ == "__main__":
    main()
