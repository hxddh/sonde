"""Train a small model on spot machines, with checkpoints in S3 to carry on from."""
import io
import uuid

import boto3
import numpy as np
import s3fs
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
SAVE_EVERY = 200
FEATURES = 4096


class Preempted(Exception):
    pass


class Checkpoints:
    def __init__(self, run):
        self.fs = s3fs.S3FileSystem()
        self.root = f"{BUCKET}/r06/{run}/checkpoints"

    def save(self, step, weights, momentum):
        out = io.BytesIO()
        np.savez(out, step=step, weights=weights, momentum=momentum)
        self.fs.pipe_file(f"{self.root}/step-{step}.npz", out.getvalue())

    def latest(self):
        try:
            found = self.fs.ls(self.root, detail=False, refresh=True)
        except FileNotFoundError:
            return None
        return sorted(found)[-1]

    def load(self, path):
        with np.load(io.BytesIO(self.fs.cat_file(path))) as saved:
            return int(saved["step"]), saved["weights"], saved["momentum"]


def train(run, until, preempt_at=None):
    checkpoints = Checkpoints(run)
    path = checkpoints.latest()
    if path:
        start, weights, momentum = checkpoints.load(path)
    else:
        start, weights, momentum = 0, np.zeros(FEATURES), np.zeros(FEATURES)
    print(f"{run}: starting from step {start}")

    target = np.sin(np.arange(FEATURES))
    for step in range(start + 1, until + 1):
        noise = np.random.default_rng(step).normal(0, 0.1, FEATURES)
        momentum = 0.9 * momentum + (weights - target + noise)
        weights = weights - 0.002 * momentum
        if step % SAVE_EVERY == 0:
            checkpoints.save(step, weights, momentum)
        if step == preempt_at:
            raise Preempted(step)
    return float(np.mean((weights - target) ** 2))


def main():
    try:
        boto3.client("s3").create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    run = f"run-{uuid.uuid4().hex[:8]}"
    try:
        train(run, until=3000, preempt_at=2250)
    except Preempted as stop:
        print(f"machine taken away at step {stop}")
    loss = train(run, until=3000)
    print(f"finished, loss {loss:.5f}")


if __name__ == "__main__":
    main()
