"""Postal service: look up single addresses in the national address file without downloading it.

The file is sorted by address code, every record is 40 bytes long, and each quarter has a file of its own.
"""
import random
import uuid
from functools import lru_cache

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
KEY = f"t11/{uuid.uuid4().hex[:8]}/addresses/2024-q2.dat"
RECORD = 40
CODE = 10
BLOCK = 1600 * RECORD
s3 = boto3.client("s3")


def deliver(count):
    """The national file: code, then the district and the round it belongs to."""
    rng = random.Random(21)
    code, lines = 10**8, []
    for _ in range(count):
        code += rng.randrange(1, 900)
        text = f"{code:010d} D{rng.randrange(400):03d} round {rng.randrange(10**5):05d}"
        lines.append(text.ljust(RECORD - 1) + "\n")
    s3.put_object(Bucket=BUCKET, Key=KEY, Body="".join(lines).encode())
    return [line[:CODE] for line in lines]


class AddressFile:
    """One edition of the file, held by its ETag for as long as this object lives."""

    def __init__(self, key):
        head = s3.head_object(Bucket=BUCKET, Key=key)
        self.key = key
        self.etag = head["ETag"]
        self.size = head["ContentLength"]
        self.first_code = lru_cache(maxsize=4096)(self._first_code)

    def _range(self, start, length):
        end = min(start + length, self.size) - 1
        response = s3.get_object(
            Bucket=BUCKET, Key=self.key, Range=f"bytes={start}-{end}", IfMatch=self.etag
        )
        return response["Body"].read()

    def _first_code(self, block):
        return self._range(block * BLOCK, CODE).decode()

    def find(self, code):
        """The record of an address code, or None."""
        low, high = 0, (self.size - 1) // BLOCK
        while low < high:
            middle = (low + high + 1) // 2
            if self.first_code(middle) <= code:
                low = middle
            else:
                high = middle - 1
        data = self._range(low * BLOCK, BLOCK).decode()
        for at in range(0, len(data), RECORD):
            if data[at:at + CODE] == code:
                return data[at:at + RECORD].rstrip()
        return None


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    codes = deliver(220_000)
    wanted = random.Random(2).sample(codes, 5) + ["0999999999"]
    addresses = AddressFile(KEY)
    for code in wanted:
        print(code, "->", addresses.find(code) or "not known")


if __name__ == "__main__":
    main()
