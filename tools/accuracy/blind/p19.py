"""Training run that ships its metrics log to S3 as it goes."""
import json
import math
import random

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
LOG_KEY = "p19/runs/run-0042/metrics.jsonl"
s3 = boto3.client("s3")


class MetricsLog:
    def __init__(self, key):
        self.key = key
        self.lines = []

    def write(self, records):
        self.lines += [json.dumps(r) + "\n" for r in records]
        s3.put_object(Bucket=BUCKET, Key=self.key, Body="".join(self.lines).encode())


def train(steps, log):
    rng = random.Random(19)
    for step in range(steps):
        log.write([{"step": step, "layer": layer, "loss": math.exp(-step / 90) + rng.random() / 50,
                    "grad_norm": rng.random(), "lr": 3e-4 * (1 - step / steps)} for layer in range(48)])


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    log = MetricsLog(LOG_KEY)
    train(180, log)
    print(len(log.lines), "metric lines in", LOG_KEY)


main()
