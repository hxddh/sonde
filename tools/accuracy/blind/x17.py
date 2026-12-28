"""Publisher: a dialect dictionary for phones, which look up single words.

An edition is one text object with all entries one after another and a small index that tells where each entry
begins and how long it is. A phone loads the index once and then only the entries that are looked up. Every
edition has a folder of its own and is not touched again.
"""
import json
import random
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"x17/{uuid.uuid4().hex[:8]}/"
s3 = boto3.client("s3")

WORDS = ["Bäckle", "Gsälz", "Muggaseggele", "Grombira", "Träuble", "Häs", "Kehrwoch", "Epfel", "Hocketse"]
MEANINGS = [
    "süßer Aufstrich aus Früchten",
    "sehr kleine Menge",
    "Kleidung, vor allem die der Fasnet",
    "geselliges Zusammensein im Freien",
    "Pflicht der Hausbewohner, reihum zu fegen",
    "Frucht aus dem Garten",
]


def manuscript():
    """The entries as the editors have finished them, in alphabetical order."""
    rng = random.Random(1904)
    entries = {}
    for number in range(4000):
        word = f"{rng.choice(WORDS)}-{number}"
        lines = [word, *(f"  {n}. {rng.choice(MEANINGS)}" for n in range(1, rng.randrange(2, 7)))]
        entries[word] = "\n".join(lines) + "\n"
    return dict(sorted(entries.items()))


def publish(edition, entries):
    index, position = {}, 0
    for word, entry in entries.items():
        index[word] = [position, len(entry)]
        position += len(entry)
    folder = f"{BASE}editions/{edition}/"
    s3.put_object(
        Bucket=BUCKET,
        Key=folder + "entries.txt",
        Body="".join(entries.values()).encode(),
        ContentType="text/plain; charset=utf-8",
    )
    s3.put_object(
        Bucket=BUCKET,
        Key=folder + "index.json",
        Body=json.dumps(index, ensure_ascii=False).encode(),
        ContentType="application/json",
    )


class Dictionary:
    """The dictionary as the phone sees it."""

    def __init__(self, edition):
        self.folder = f"{BASE}editions/{edition}/"
        answer = s3.get_object(Bucket=BUCKET, Key=self.folder + "index.json")
        self.index = json.loads(answer["Body"].read())

    def look_up(self, word):
        start, length = self.index[word]
        answer = s3.get_object(
            Bucket=BUCKET,
            Key=self.folder + "entries.txt",
            Range=f"bytes={start}-{start + length - 1}",
        )
        return answer["Body"].read().decode("utf-8", errors="replace")


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    entries = manuscript()
    publish("2026-2", entries)

    dictionary = Dictionary("2026-2")
    wanted = random.Random(6).sample(sorted(entries), 40)
    with ThreadPoolExecutor(6) as pool:
        shown = list(pool.map(dictionary.look_up, wanted))
    print(f"{len(shown)} words looked up, {sum(map(len, shown))} letters shown")


if __name__ == "__main__":
    main()
