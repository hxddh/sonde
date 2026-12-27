"""Museum: build the audio guide's catalogue page from the exhibit texts and their details."""
import html
import random
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.config import Config
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"t13/{uuid.uuid4().hex[:8]}/"
TEXTS = BASE + "exhibits/"
s3 = boto3.client("s3", config=Config(max_pool_connections=12))
bucket = boto3.resource("s3", config=Config(max_pool_connections=12)).Bucket(BUCKET)


def curators(count):
    """The texts as the curators' editor stores them, with room and maker as metadata."""
    rng = random.Random(77)
    makers = ["unknown", "Workshop of Delft", "A. Moreau", "J. Lindqvist"]

    def store(n):
        s3.put_object(
            Bucket=BUCKET,
            Key=f"{TEXTS}{n:04d}.txt",
            Body=f"Exhibit {n}. " + "A fine example of its period. " * rng.randrange(8, 40),
            ContentType="text/plain; charset=utf-8",
            ContentLanguage="en",
            Metadata={"room": str(1 + n % 12), "maker": rng.choice(makers)},
        )

    with ThreadPoolExecutor(8) as pool:
        list(pool.map(store, range(count)))


def entry(exhibit):
    """One exhibit for the catalogue: its details and the first sentences of its text."""
    room = int(exhibit.metadata["room"])
    maker = exhibit.metadata["maker"]
    text = exhibit.get()["Body"].read().decode()
    return {
        "number": exhibit.key.rsplit("/", 1)[1].removesuffix(".txt"),
        "room": room,
        "maker": maker,
        "language": exhibit.content_language,
        "text": text,
        "minutes": round(len(text.split()) / 130, 1),
    }


def page(entries):
    rows = []
    for e in sorted(entries, key=lambda e: (e["room"], e["number"])):
        rows.append(
            f"<li lang={e['language']}><b>{e['number']}</b> room {e['room']}, "
            f"{html.escape(e['maker'])}, {e['minutes']} min<p>{html.escape(e['text'])}</p></li>"
        )
    return "<!doctype html><title>Audio guide</title><ol>" + "\n".join(rows) + "</ol>"


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    curators(90)
    exhibits = [bucket.Object(summary.key) for summary in bucket.objects.filter(Prefix=TEXTS)]
    with ThreadPoolExecutor(10) as pool:
        entries = list(pool.map(entry, exhibits))
    bucket.put_object(
        Key=BASE + "catalogue/index.html",
        Body=page(entries).encode(),
        ContentType="text/html; charset=utf-8",
    )
    print("catalogue of", len(entries), "exhibits,", round(sum(e["minutes"] for e in entries)), "min")


if __name__ == "__main__":
    main()
