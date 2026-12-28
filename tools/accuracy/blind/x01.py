"""Board games online: the lobby shows which tables still have a free seat.

Each host keeps one small file per table under tables/, writes it again when somebody sits down, and removes it
when the game begins. The lobby looks at the folder every few moments and shows the open tables, fullest first.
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
BASE = f"x01/{uuid.uuid4().hex[:8]}/"
TABLES = BASE + "tables/"
GAMES = ["Carcassonne", "Go", "Hive", "Azul", "Skat"]
s3 = boto3.client("s3")


def host(name, closing):
    """A host who opens one table after another until the evening is over."""
    rng = random.Random(name)
    number = 0
    while not closing.is_set():
        number += 1
        key = f"{TABLES}{name}-{number:03}.json"
        table = {"host": name, "game": rng.choice(GAMES), "seats": rng.randrange(2, 6), "taken": 1}
        while table["taken"] < table["seats"]:
            s3.put_object(Bucket=BUCKET, Key=key, Body=json.dumps(table), ContentType="application/json")
            time.sleep(rng.uniform(0.02, 0.3))
            table["taken"] += 1
        s3.delete_object(Bucket=BUCKET, Key=key)


class Lobby:
    def __init__(self):
        self.seen = {}
        self.pool = ThreadPoolExecutor(8)

    def table(self, obj):
        """The table as (etag, content), or None when its game has begun."""
        known = self.seen.get(obj["Key"])
        if known and known[0] == obj["ETag"]:
            return known
        try:
            answer = s3.get_object(Bucket=BUCKET, Key=obj["Key"])
        except s3.exceptions.NoSuchKey:
            return None
        return answer["ETag"], json.loads(answer["Body"].read())

    def refresh(self):
        listed = []
        for page in s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=TABLES):
            listed += page.get("Contents", [])
        found = self.pool.map(self.table, listed)
        self.seen = {obj["Key"]: table for obj, table in zip(listed, found) if table}
        return sorted((table for _, table in self.seen.values()), key=lambda t: t["seats"] - t["taken"])


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    closing = threading.Event()
    hosts = [threading.Thread(target=host, args=(f"host{n:02}", closing)) for n in range(14)]
    for thread in hosts:
        thread.start()

    lobby = Lobby()
    try:
        for _ in range(12):
            time.sleep(0.25)
            tables = lobby.refresh()
            shown = ", ".join(f"{t['game']} {t['taken']}/{t['seats']}" for t in tables[:4])
            print(f"{len(tables):2} open: {shown}")
    finally:
        closing.set()
        for thread in hosts:
            thread.join()


if __name__ == "__main__":
    main()
