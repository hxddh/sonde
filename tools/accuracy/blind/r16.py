"""Send recordings to the transcription service and wait for each transcript."""
import json
import random
import threading
import time
import uuid

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
TIMEOUT = 120
s3 = boto3.client("s3")


def transcriber(job):
    """The service on the other side; takes as long as it takes."""
    client = boto3.client("s3")
    audio = client.get_object(Bucket=BUCKET, Key=f"r16/audio/{job}.wav")["Body"].read()
    time.sleep(1 + len(audio) / 400_000)
    words = random.Random(len(audio)).choices("yes no maybe order thanks parcel late".split(), k=80)
    client.put_object(
        Bucket=BUCKET, Key=f"r16/text/{job}.json", Body=json.dumps({"text": " ".join(words)})
    )


def is_ready(key):
    try:
        s3.head_object(Bucket=BUCKET, Key=key)
        return True
    except ClientError as err:
        if err.response["Error"]["Code"] != "404":
            raise
        return False


def transcribe(audio):
    job = uuid.uuid4().hex
    s3.put_object(Bucket=BUCKET, Key=f"r16/audio/{job}.wav", Body=audio)
    service = threading.Thread(target=transcriber, args=(job,))
    service.start()

    key = f"r16/text/{job}.json"
    deadline = time.monotonic() + TIMEOUT
    while not is_ready(key):
        if time.monotonic() > deadline:
            raise TimeoutError(f"no transcript for {job}")
        time.sleep(0.01)
    text = json.loads(s3.get_object(Bucket=BUCKET, Key=key)["Body"].read())["text"]
    service.join()
    return text


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    words = 0
    for call in range(3):
        audio = random.Random(call).randbytes(150_000 + 60_000 * call)
        words += len(transcribe(audio).split())
    print("3 calls transcribed,", words, "words")


if __name__ == "__main__":
    main()
