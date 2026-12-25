"""Score with the latest price table while the pricing job keeps publishing it."""
import array
import threading
import time
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
KEY = "p16/prices/latest.bin"
ITEMS = 640_000
CHUNK = 1024 * 1024
s3 = boto3.client("s3")
pool = ThreadPoolExecutor(3)


def publish(version):
    prices = array.array("d", [version * 1.5]) * ITEMS
    s3.put_object(Bucket=BUCKET, Key=KEY, Body=prices.tobytes())


def pricing_job(stop):
    version = 2
    while not stop.is_set() and version < 12:
        publish(version)
        version += 1
        time.sleep(0.15)


def fetch_range(start, end):
    res = s3.get_object(Bucket=BUCKET, Key=KEY, Range=f"bytes={start}-{end - 1}")
    return res["Body"].read()


def load_prices():
    size = s3.head_object(Bucket=BUCKET, Key=KEY)["ContentLength"]
    spans = [(at, min(at + CHUNK, size)) for at in range(0, size, CHUNK)]
    prices = array.array("d")
    for piece in pool.map(lambda span: fetch_range(*span), spans):
        prices.frombytes(piece)
    return prices


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    publish(1)
    stop = threading.Event()
    job = threading.Thread(target=pricing_job, args=(stop,))
    job.start()
    try:
        for round_ in range(14):
            prices = load_prices()
            print("round", round_, "basket", round(sum(prices[::1000]), 2))
    finally:
        stop.set()
        job.join()


main()
