"""Railway crossing: a camera keeps its last twelve pictures; after an alarm they are put in the case file.

By law older pictures may not be kept unless there was an alarm. There is one camera at a crossing.
"""
import base64
import json
import random
import threading
import time
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import BotoCoreError, ClientError

BUCKET = "demo-bucket"
BASE = f"u17/{uuid.uuid4().hex[:8]}/"
SLOTS = 12
INTERVAL = 0.08
s3 = boto3.client("s3")


def slot_key(slot):
    return f"{BASE}crossing-9/slot-{slot:02}.json"


def camera(alarm):
    """Take a picture every INTERVAL seconds until the alarm goes off."""
    rng = random.Random(9)
    frame = int(time.time() / INTERVAL)
    while not alarm.is_set():
        picture = {"frame": frame, "jpeg": base64.b64encode(rng.randbytes(24_000)).decode()}
        try:
            s3.put_object(
                Bucket=BUCKET,
                Key=slot_key(frame % SLOTS),
                Body=json.dumps(picture),
                ContentType="application/json",
            )
        except (ClientError, BotoCoreError) as err:
            print(f"picture {frame} is missing: {err}")
        frame += 1
        alarm.wait(max(0, frame * INTERVAL - time.time()))


def read_slot(slot):
    try:
        return json.loads(s3.get_object(Bucket=BUCKET, Key=slot_key(slot))["Body"].read())
    except s3.exceptions.NoSuchKey:
        return None


def open_case(name):
    """Put the pictures up to the alarm into the case file, oldest first."""
    with ThreadPoolExecutor(SLOTS) as pool:
        pictures = [picture for picture in pool.map(read_slot, range(SLOTS)) if picture]
    if not pictures:
        raise RuntimeError("the camera has no pictures")
    newest = max(picture["frame"] for picture in pictures)
    pictures = [picture for picture in pictures if picture["frame"] > newest - SLOTS]
    pictures.sort(key=lambda picture: picture["frame"])
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{BASE}cases/{name}-{newest}.json",
        Body=json.dumps({"case": name, "crossing": 9, "pictures": pictures}),
        ContentType="application/json",
    )
    return pictures


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    alarm = threading.Event()
    eye = threading.Thread(target=camera, args=(alarm,))
    eye.start()
    time.sleep(4)
    alarm.set()
    eye.join()
    pictures = open_case("2026-11-02-barrier-hit")
    span = (pictures[-1]["frame"] - pictures[0]["frame"]) * INTERVAL
    print(f"{len(pictures)} pictures in the case file, over {span:.2f} s")


if __name__ == "__main__":
    main()
