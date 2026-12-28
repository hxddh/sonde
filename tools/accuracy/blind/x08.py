"""City walks: the audio guide plays a recording from the bucket while the visitor walks.

Recordings are up to an hour long and never change under their name. Visitors seldom hear one to its end, and
most of them pay for their mobile data by the megabyte.
"""
import random
import time
import uuid
from collections import deque
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"x08/{uuid.uuid4().hex[:8]}/"
CHUNK = 256 * 1024
AHEAD = 2
CHUNK_PLAYS = 0.06  # sixteen seconds of sound, at the speed of this rehearsal
s3 = boto3.client("s3")


def record_walks():
    rng = random.Random(3)
    walks = []
    for name in ("harbour", "old-town", "cemetery", "breweries"):
        key = f"{BASE}walks/{name}.mp3"
        s3.put_object(
            Bucket=BUCKET,
            Key=key,
            Body=b"ID3" + rng.randbytes(rng.randrange(5_000_000, 9_000_000)),
            ContentType="audio/mpeg",
        )
        walks.append(key)
    return walks


class Recording:
    def __init__(self, key):
        self.key = key
        first = s3.get_object(Bucket=BUCKET, Key=key, Range=f"bytes=0-{CHUNK - 1}")
        self.start = first["Body"].read()
        self.etag = first["ETag"]
        self.size = int(first["ContentRange"].rpartition("/")[2])

    def chunk(self, at):
        answer = s3.get_object(
            Bucket=BUCKET,
            Key=self.key,
            Range=f"bytes={at}-{min(at + CHUNK, self.size) - 1}",
            IfMatch=self.etag,
        )
        return answer["Body"].read()

    def play(self, pool):
        """Yield the sound piece by piece, with the next pieces on their way."""
        coming = deque()
        offsets = iter(range(CHUNK, self.size, CHUNK))
        sound = self.start
        try:
            while sound:
                while len(coming) < AHEAD and (at := next(offsets, None)) is not None:
                    coming.append(pool.submit(self.chunk, at))
                yield sound
                sound = coming.popleft().result() if coming else b""
        finally:
            for piece in coming:
                piece.cancel()


def listen(key, patience, pool):
    """A visitor who takes the phone from the ear after so many pieces."""
    heard = 0
    recording = Recording(key)
    sounds = recording.play(pool)
    for number, sound in enumerate(sounds, 1):
        time.sleep(CHUNK_PLAYS)
        heard += len(sound)
        if number >= patience:
            sounds.close()
            break
    return heard, recording.size


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    walks = record_walks()
    with ThreadPoolExecutor(AHEAD) as pool:
        for key, patience in zip(walks, (9, 4, 60, 14)):
            heard, size = listen(key, patience, pool)
            print(f"{key.rpartition('/')[2]:<14} {heard / 1e6:4.1f} of {size / 1e6:4.1f} MB heard")


if __name__ == "__main__":
    main()
