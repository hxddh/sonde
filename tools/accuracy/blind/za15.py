"""Recommendation server that follows the model pointer and loads each new release."""
import json
import threading
import time

import boto3

BUCKET = "demo-bucket"
POINTER = "models/recommender/CURRENT"
POLL_SECONDS = 0.25
s3 = boto3.client("s3")


def release(version):
    weights = [round((version * 7 + n) % 11 / 11, 3) for n in range(200)]
    s3.put_object(
        Bucket=BUCKET,
        Key=f"models/recommender/{version}/weights.json",
        Body=json.dumps(weights).encode(),
    )
    s3.put_object(Bucket=BUCKET, Key=POINTER, Body=str(version).encode())


def release_train(versions, gap):
    for version in versions:
        time.sleep(gap)
        release(version)


class Server:
    def __init__(self):
        self.version = None
        self.weights = []
        self.loads = 0

    def poll(self):
        current = s3.get_object(Bucket=BUCKET, Key=POINTER)["Body"].read().decode()
        if current == self.version:
            return
        obj = s3.get_object(Bucket=BUCKET, Key=f"models/recommender/{current}/weights.json")
        self.weights = json.loads(obj["Body"].read())
        self.version = current
        self.loads += 1
        print(f"serving model {current} ({len(self.weights)} weights)")

    def run(self, until):
        while time.monotonic() < until:
            self.poll()
            time.sleep(POLL_SECONDS)


def main():
    release(41)
    train = threading.Thread(target=release_train, args=([42, 43], 2.0))
    train.start()
    server = Server()
    server.run(until=time.monotonic() + 6)
    train.join()
    print(f"stopped on model {server.version} after {server.loads} loads")


if __name__ == "__main__":
    main()
