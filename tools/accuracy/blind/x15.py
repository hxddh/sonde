"""Orienteering club: the overall result, as soon as every checkpoint has sent its times.

Each checkpoint sends one file with the times of all runners when it closes, and never changes it. The timekeeper
starts this program when the last runner is on the way and it waits for the files.
"""
import json
import random
import threading
import time
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"x15/{uuid.uuid4().hex[:8]}/"
CHECKPOINTS = [f"{number:02}" for number in range(1, 17)]
RUNNERS = 2500
PATIENCE = 60
s3 = boto3.client("s3")


def checkpoints_close():
    """One checkpoint after the other packs up and sends its file."""
    rng = random.Random(16)
    for place, name in enumerate(CHECKPOINTS, 1):
        time.sleep(rng.uniform(0.05, 0.4))
        times = {
            str(runner): {"seconds": place * 400 + rng.randrange(1500), "chip": f"{rng.getrandbits(48):012x}"}
            for runner in range(1, RUNNERS + 1)
            if rng.random() < 0.995
        }
        s3.put_object(
            Bucket=BUCKET,
            Key=f"{BASE}times/{name}.json",
            Body=json.dumps(times),
            ContentType="application/json",
        )


def times_of(checkpoint):
    """Seconds by runner, or None if the checkpoint has not sent its file."""
    try:
        answer = s3.get_object(Bucket=BUCKET, Key=f"{BASE}times/{checkpoint}.json")
    except s3.exceptions.NoSuchKey:
        return None
    return {runner: entry["seconds"] for runner, entry in json.loads(answer["Body"].read()).items()}


def wait_for_all():
    deadline = time.monotonic() + PATIENCE
    with ThreadPoolExecutor(8) as pool:
        while True:
            times = dict(zip(CHECKPOINTS, pool.map(times_of, CHECKPOINTS)))
            missing = [name for name in CHECKPOINTS if times[name] is None]
            if not missing:
                return times
            if time.monotonic() > deadline:
                raise TimeoutError(f"nothing from checkpoints {', '.join(missing)}")
            print(f"waiting for {len(missing)} checkpoints")
            time.sleep(0.4)


def ranking(times):
    """Runners seen at every checkpoint, the fastest at the last one first."""
    complete = set.intersection(*(set(seen) for seen in times.values()))
    finish = times[CHECKPOINTS[-1]]
    return sorted(complete, key=lambda runner: (finish[runner], int(runner)))


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    race = threading.Thread(target=checkpoints_close)
    race.start()
    order = ranking(wait_for_all())
    race.join()
    s3.put_object(
        Bucket=BUCKET,
        Key=BASE + "result.csv",
        Body="place,runner\n" + "".join(f"{place},{runner}\n" for place, runner in enumerate(order, 1)),
        ContentType="text/csv",
    )
    print(f"{len(order)} of {RUNNERS} runners in the result, number {order[0]} has won")


if __name__ == "__main__":
    main()
