"""Planning office: index the drawings that architects upload, as the bucket's notifications come in."""
import json
import queue
import threading
import time
import uuid
from urllib.parse import quote_plus

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"t07/{uuid.uuid4().hex[:8]}/"
DRAWINGS = [
    "Elm Street 4/ground-floor.dxf",
    "Elm Street 4/roof (rev 2).dxf",
    "harbour/quay-north.dxf",
    "harbour/quay-south.dxf",
    "school/gym.dxf",
    "school/Gym + changing rooms.dxf",
    "school/withdrawn-draft.dxf",
    "town-hall/façade.dxf",
    "town-hall/stairs.dxf",
]
s3 = boto3.client("s3")


def notification(key, size):
    """What S3 puts on the queue for an ObjectCreated event."""
    return json.dumps({
        "Records": [{
            "eventSource": "aws:s3",
            "eventName": "ObjectCreated:Put",
            "s3": {
                "bucket": {"name": BUCKET},
                "object": {"key": quote_plus(key, safe="/"), "size": size},
            },
        }]
    })


def architects(messages):
    """The uploads of a morning. One draft is taken back at once."""
    for n, name in enumerate(DRAWINGS):
        key = f"{BASE}incoming/{name}"
        layers = [f"LAYER {layer}" for layer in ("walls", "doors", "pipes")[: n % 3 + 1]]
        body = "\n".join(["SECTION", *layers, "LINE 0 0 10 10\n" * 200, "EOF"]).encode()
        s3.put_object(Bucket=BUCKET, Key=key, Body=body)
        if "withdrawn" in name:
            s3.delete_object(Bucket=BUCKET, Key=key)
        messages.put(notification(key, len(body)))
        time.sleep(0.05)
    messages.put(None)


def index_drawing(bucket, key):
    """Read one drawing and store its entry for the search page. False if it is gone."""
    try:
        text = s3.get_object(Bucket=bucket, Key=key)["Body"].read().decode()
    except s3.exceptions.NoSuchKey:
        # Taken back by the architect before we came to it.
        return False
    layers = [line.split(" ", 1)[1] for line in text.splitlines() if line.startswith("LAYER ")]
    name = key.removeprefix(f"{BASE}incoming/")
    s3.put_object(
        Bucket=bucket,
        Key=f"{BASE}index/{name}.json",
        Body=json.dumps({"drawing": name, "layers": layers, "lines": text.count("LINE ")}),
        ContentType="application/json",
    )
    return True


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    messages = queue.Queue()
    threading.Thread(target=architects, args=(messages,)).start()
    indexed = gone = 0
    while (message := messages.get()) is not None:
        for record in json.loads(message)["Records"]:
            source = record["s3"]
            if index_drawing(source["bucket"]["name"], source["object"]["key"]):
                indexed += 1
            else:
                gone += 1
    print("indexed", indexed, "drawings;", gone, "taken back")


if __name__ == "__main__":
    main()
