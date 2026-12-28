"""Bird calls heard by the microphones of a nature reserve, counted by species and night.

The microphones send over a poor radio link. A box that gets no answer sends the same calls again,
under a new file name and perhaps together with others, for up to a day; it never drops one that
was not acknowledged. The count of a night is therefore made two days later, once.
"""
import json
import os
import random
import uuid

import boto3
import pandas as pd
import s3fs
from botocore.exceptions import ClientError

ENDPOINT = os.environ["AWS_ENDPOINT_URL"]
BUCKET = "demo-bucket"
ROOT = f"{BUCKET}/y18/{uuid.uuid4().hex[:8]}"
SPECIES = ["nightjar", "tawny owl", "corncrake", "nightingale"]
NIGHT = "2026-05-21"


def connect():
    # Each run opens its own view of the store, so listings are not older than the run.
    return s3fs.S3FileSystem(endpoint_url=ENDPOINT, skip_instance_cache=True)


class Box:
    """A microphone box. Calls get their number when heard and keep it however often they are sent."""

    def __init__(self, name, fs, rng):
        self.name, self.fs, self.rng = name, fs, rng
        self.heard = 0
        self.waiting = []

    def listen(self, count):
        for _ in range(count):
            self.heard += 1
            self.waiting.append(
                {
                    "call": f"{self.name}-{NIGHT}-{self.heard:05d}",
                    "species": self.rng.choice(SPECIES),
                    "db": round(self.rng.uniform(20, 65), 1),
                }
            )

    def send(self, answered):
        lines = "\n".join(json.dumps(call) for call in self.waiting)
        self.fs.pipe_file(f"{ROOT}/calls/{NIGHT}/{self.name}-{uuid.uuid4().hex}.jsonl", lines.encode())
        if answered:
            self.waiting = []


def count_night(night):
    fs = connect()
    frames = [
        pd.read_json(fs.open(path, "rb"), lines=True) for path in sorted(fs.find(f"{ROOT}/calls/{night}"))
    ]
    received = pd.concat(frames, ignore_index=True)
    calls = received.drop_duplicates("call")
    counts = calls.groupby("species").size().sort_values(ascending=False)
    fs.pipe_file(f"{ROOT}/counts/{night}.csv", counts.rename("calls").to_csv().encode())
    return len(received), counts


def main():
    try:
        boto3.client("s3", endpoint_url=ENDPOINT).create_bucket(Bucket=BUCKET)
    except ClientError as err:
        if err.response["Error"]["Code"] not in ("BucketAlreadyOwnedByYou", "BucketAlreadyExists"):
            raise
    rng = random.Random(44)
    fs = connect()
    boxes = [Box(name, fs, rng) for name in ("pond", "ridge", "oaks", "reeds")]
    for box in boxes:
        for _ in range(8):
            box.listen(rng.randrange(2, 15))
            box.send(answered=rng.random() < 0.6)
        box.send(answered=True)
    lines, counts = count_night(NIGHT)
    print(f"{NIGHT}: {lines} lines received, {counts.sum()} calls of {sum(box.heard for box in boxes)} heard")
    print(counts.to_string())


if __name__ == "__main__":
    main()
