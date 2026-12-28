"""Exam platform: save an essay while the student is writing it.

At most a few seconds of writing may be lost when a laptop gives up. An essay has at most 1500 words. A student
may go on at another laptop; the one left behind must then stop saving.
"""
import json
import random
import time
import uuid

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"v19/{uuid.uuid4().hex[:8]}/"
SAVE_EVERY = 0.2  # seconds; a lesson is played here in fast motion
WORDS = "the river town grew because trade and craft met there while its walls kept out war".split()
s3 = boto3.client("s3")


class OpenElsewhere(Exception):
    pass


class Laptop:
    """The essay as open in the browser of one laptop."""

    def __init__(self, student):
        self.key = f"{BASE}essays/{student}.json"
        self.name = uuid.uuid4().hex
        self.saves = 0
        while True:
            self.load()
            try:
                self.save()
                return
            except OpenElsewhere:
                time.sleep(random.uniform(0.02, 0.1))  # the other laptop was just saving

    def load(self):
        try:
            answer = s3.get_object(Bucket=BUCKET, Key=self.key)
            self.text = json.loads(answer["Body"].read())["text"]
            self.condition = {"IfMatch": answer["ETag"]}
        except s3.exceptions.NoSuchKey:
            self.text = ""
            self.condition = {"IfNoneMatch": "*"}

    def save(self):
        essay = {"laptop": self.name, "save": self.saves, "text": self.text}
        try:
            answer = s3.put_object(
                Bucket=BUCKET,
                Key=self.key,
                Body=json.dumps(essay),
                ContentType="application/json",
                **self.condition,
            )
        except ClientError as err:
            if err.response["Error"]["Code"] not in ("PreconditionFailed", "ConditionalRequestConflict"):
                raise
            answer = s3.get_object(Bucket=BUCKET, Key=self.key)
            if json.loads(answer["Body"].read()) != essay:
                raise OpenElsewhere(self.key) from err
        self.condition = {"IfMatch": answer["ETag"]}
        self.saves += 1

    def write(self, seconds, rng):
        """The student writes for a while, with pauses to think."""
        saved, until = self.text, time.monotonic() + seconds
        while time.monotonic() < until:
            time.sleep(SAVE_EVERY)
            if rng.random() < 0.8:
                self.text += " ".join(rng.choices(WORDS, k=rng.randrange(3, 14))) + ". "
            if self.text != saved:
                self.save()
                saved = self.text


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    rng = random.Random(45)
    first = Laptop("s-2207")
    first.write(3, rng)
    second = Laptop("s-2207")
    second.write(3, rng)
    first.text += "And so"
    try:
        first.save()
    except OpenElsewhere:
        print("first laptop: this essay is now open elsewhere")
    print(f"second laptop: {len(second.text.split())} words, saved {second.saves} times")


if __name__ == "__main__":
    main()
