"""Hospital wards: a shared board for notes on the shift, open as long as somebody has it open.

Who opens a ward's board is entered under present/, and every note is an object of its own. When the last one has
closed the board its notes are cleared away, as nothing about patients may lie around. A tablet that drops out is
signed off by its docking station.
"""
import json
import random
import threading
import time
import uuid

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"x19/{uuid.uuid4().hex[:8]}/"
s3 = boto3.client("s3")


class Board:
    def __init__(self, ward, nurse):
        self.folder = f"{BASE}boards/{ward}/"
        self.me = f"{self.folder}present/{nurse}"
        self.nurse = nurse

    def open(self):
        s3.put_object(Bucket=BUCKET, Key=self.me, Body=b"")
        return [note for note in map(self.read, self.notes()) if note]

    def read(self, key):
        try:
            return json.loads(s3.get_object(Bucket=BUCKET, Key=key)["Body"].read())
        except s3.exceptions.NoSuchKey:
            return None

    def notes(self):
        keys = []
        for page in s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=self.folder + "notes/"):
            keys += [obj["Key"] for obj in page.get("Contents", [])]
        return keys

    def write(self, text):
        note = {"by": self.nurse, "text": text}
        name = f"{time.time_ns()}-{uuid.uuid4().hex[:6]}.json"
        s3.put_object(Bucket=BUCKET, Key=f"{self.folder}notes/{name}", Body=json.dumps(note))

    def close(self):
        """Leave the board, and clear it if nobody else has it open."""
        s3.delete_object(Bucket=BUCKET, Key=self.me)
        others = s3.list_objects_v2(Bucket=BUCKET, Prefix=self.folder + "present/", MaxKeys=1)
        if others["KeyCount"]:
            return
        keys = self.notes()
        for at in range(0, len(keys), 1000):
            answer = s3.delete_objects(
                Bucket=BUCKET,
                Delete={"Objects": [{"Key": key} for key in keys[at:at + 1000]], "Quiet": True},
            )
            if answer.get("Errors"):
                raise RuntimeError(f"notes left on the board: {answer['Errors'][:3]}")


def shift(ward, nurse, begins, lasts, texts):
    time.sleep(begins)
    board = Board(ward, nurse)
    board.open()
    for text in texts:
        board.write(text)
        time.sleep(lasts / len(texts))
    board.close()


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    rng = random.Random(24)
    texts = ["bed 3 has slept badly", "visitors at four", "bed 7: physio moved to 11", "new pump in room 2"]
    shifts = []
    for ward in ("w1", "w2", "w3", "w4", "w5", "w6"):
        begins = rng.uniform(0, 0.2)
        for nurse in ("early", "late", "night", "early-2", "late-2"):
            lasts = rng.uniform(0.5, 0.8)
            args = (ward, nurse, begins, lasts, rng.sample(texts, 3))
            shifts.append(threading.Thread(target=shift, args=args))
            begins += lasts + rng.uniform(0, 0.05)
    for thread in shifts:
        thread.start()
    for thread in shifts:
        thread.join()
    left = s3.list_objects_v2(Bucket=BUCKET, Prefix=BASE + "boards/")["KeyCount"]
    print(f"{len(shifts)} shifts on 6 wards are over, {left} objects left on the boards")


if __name__ == "__main__":
    main()
