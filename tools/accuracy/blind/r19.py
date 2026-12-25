"""Feature flags for a web service: held in memory, refreshed from S3 in the background."""
import json
import random
import threading
import time

import boto3
from botocore.exceptions import BotoCoreError, ClientError

BUCKET = "demo-bucket"
KEY = "r19/flags/checkout.json"
REFRESH = 1.0


class Flags:
    def __init__(self):
        self.s3 = boto3.client("s3")
        self.stop = threading.Event()
        self.etag = None
        self.values = {}
        self.refresh()
        self.thread = threading.Thread(target=self.keep_fresh, daemon=True)
        self.thread.start()

    def refresh(self):
        extra = {"IfNoneMatch": self.etag} if self.etag else {}
        try:
            answer = self.s3.get_object(Bucket=BUCKET, Key=KEY, **extra)
        except ClientError as err:
            if err.response["ResponseMetadata"]["HTTPStatusCode"] == 304:
                return
            raise
        self.values = json.loads(answer["Body"].read())
        self.etag = answer["ETag"]

    def keep_fresh(self):
        while not self.stop.wait(REFRESH * random.uniform(0.9, 1.1)):
            try:
                self.refresh()
            except (BotoCoreError, ClientError, ValueError) as err:
                print("flags not refreshed, keeping the ones we have:", err)

    def enabled(self, name, user):
        return user % 100 < self.values.get(name, 0)

    def close(self):
        self.stop.set()
        self.thread.join()


def set_flag(client, name, percent):
    """The operator's command."""
    for attempt in range(8):
        answer = client.get_object(Bucket=BUCKET, Key=KEY)
        flags = json.loads(answer["Body"].read())
        flags[name] = percent
        try:
            client.put_object(
                Bucket=BUCKET, Key=KEY, Body=json.dumps(flags), IfMatch=answer["ETag"]
            )
            return
        except ClientError as err:
            if err.response["ResponseMetadata"]["HTTPStatusCode"] not in (409, 412):
                raise
        time.sleep(random.uniform(0, 0.1 * 2**attempt))
    raise RuntimeError(f"flag {name} not set: too many conflicts")


def main():
    operator = boto3.client("s3")
    try:
        operator.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    operator.put_object(
        Bucket=BUCKET, Key=KEY, Body=json.dumps({"new-cart": 0, "one-click": 50})
    )

    flags = Flags()
    seen = {"new-cart": 0, "one-click": 0}
    changes = {30: ("new-cart", 25), 55: ("new-cart", 100)}
    for tick in range(80):
        if tick in changes:
            set_flag(operator, *changes[tick])
        for user in range(tick * 40, tick * 40 + 40):
            for name in seen:
                seen[name] += flags.enabled(name, user)
        time.sleep(0.1)
    flags.close()
    print("3200 requests served; flag hits:", seen)


if __name__ == "__main__":
    main()
