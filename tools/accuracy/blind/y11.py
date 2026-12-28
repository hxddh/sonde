"""Count the votes of an election from the polling stations' ballot file.

The file has one line a ballot (station, serial number, list) and is too large to go through in one
piece in time, so several workers read a stretch each. Every ballot must be counted exactly once.
"""
import os
import random
import uuid
from collections import Counter
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

ENDPOINT = os.environ["AWS_ENDPOINT_URL"]
BUCKET = "demo-bucket"
KEY = f"y11/{uuid.uuid4().hex[:8]}/ballots.csv"
STRETCH = 700_000
LONGEST_LINE = 64  # the format allows no longer line, line end included
LISTS = ["Green Valley", "Citizens", "Harbour", "Tomorrow", "invalid"]

s3 = boto3.client("s3", endpoint_url=ENDPOINT)


def seed():
    rng = random.Random(1848)
    lines = [
        f"{rng.randrange(1, 120)},{n},{rng.choices(LISTS, [30, 27, 22, 19, 2])[0]}\n" for n in range(200_000)
    ]
    s3.put_object(Bucket=BUCKET, Key=KEY, Body="".join(lines).encode("ascii"), ContentType="text/csv")
    return len(lines)


def count_stretch(start, end, size, etag):
    """Count the lines that begin in [start, end).

    The read starts one byte early: if that byte is a line end, a line begins right at start. If
    not, start lies within a line, which belongs to the stretch before. At the other side the read
    goes on for one line's length, as the last line that begins here may end there.
    """
    first = max(start - 1, 0)
    last = min(end + LONGEST_LINE, size) - 1
    data = s3.get_object(Bucket=BUCKET, Key=KEY, Range=f"bytes={first}-{last}", IfMatch=etag)["Body"].read()
    at = 0 if start == 0 else data.index(b"\n") + 1
    votes = Counter()
    while first + at < end:
        stop = data.find(b"\n", at)
        if stop < 0:
            if first + len(data) < size:
                raise ValueError(f"line at byte {first + at} is longer than the format allows")
            stop = len(data)
        votes[data[at:stop].rsplit(b",", 1)[1].decode()] += 1
        at = stop + 1
    return votes


def count():
    head = s3.head_object(Bucket=BUCKET, Key=KEY)
    size, etag = head["ContentLength"], head["ETag"]
    starts = range(0, size, STRETCH)
    with ThreadPoolExecutor(6) as pool:
        parts = pool.map(lambda start: count_stretch(start, min(start + STRETCH, size), size, etag), starts)
        return sum(parts, Counter())


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError as err:
        if err.response["Error"]["Code"] not in ("BucketAlreadyOwnedByYou", "BucketAlreadyExists"):
            raise
    cast = seed()
    votes = count()
    for name, number in votes.most_common():
        print(f"{name:<14}{number:>8}")
    print(f"{'counted':<14}{sum(votes.values()):>8} of {cast} cast")


if __name__ == "__main__":
    main()
