"""Veterinary practice: patient cards by chip number, and the evening's vaccination reminders.

Cards are spread over sixteen folders so that no folder gets too long to look through by hand. The desk stores
cards while the practice is open; the reminders are made by a job of its own after closing time.
"""
import json
import multiprocessing
import random
import uuid
from concurrent.futures import ProcessPoolExecutor, ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
FOLDERS = 16
s3 = boto3.client("s3")


def card_key(base, chip):
    return f"{base}cards/{hash(chip) % FOLDERS:02}/{chip}.json"


def store_card(base, card):
    s3.put_object(
        Bucket=BUCKET,
        Key=card_key(base, card["chip"]),
        Body=json.dumps(card),
        ContentType="application/json",
    )


def find_card(base, chip):
    """The card of this animal, or None if it was never here."""
    try:
        answer = s3.get_object(Bucket=BUCKET, Key=card_key(base, chip))
    except s3.exceptions.NoSuchKey:
        return None
    return json.loads(answer["Body"].read())


def desk(base):
    """A day at the front desk; also leaves the list of animals due for a booster."""
    rng = random.Random(276)
    cards = [
        {
            "chip": f"276{rng.randrange(10**12):012}",
            "name": rng.choice(["Bella", "Oskar", "Minka", "Pepper", "Juno", "Fritz"]),
            "owner": f"owner-{n:03}@example.org",
            "booster": f"2026-{rng.randrange(5, 9):02}-01",
        }
        for n in range(60)
    ]
    with ThreadPoolExecutor(6) as pool:
        list(pool.map(lambda card: store_card(base, card), cards))
    due = [card["chip"] for card in cards if card["booster"] == "2026-06-01"]
    due.append("276000000000001")  # moved here from another practice, no card yet
    s3.put_object(Bucket=BUCKET, Key=f"{base}due/2026-06.json", Body=json.dumps(due))


def reminders(base):
    """Write the letters for the month; returns (letters, animals without a card)."""
    due = json.loads(s3.get_object(Bucket=BUCKET, Key=f"{base}due/2026-06.json")["Body"].read())
    with ThreadPoolExecutor(6) as pool:
        cards = list(pool.map(lambda chip: find_card(base, chip), due))
    letters = [
        f"To {card['owner']}: {card['name']} is due for a booster on {card['booster']}."
        for card in cards
        if card
    ]
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{base}letters/2026-06.txt",
        Body="\n".join(letters).encode(),
        ContentType="text/plain; charset=utf-8",
    )
    return len(letters), cards.count(None)


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    base = f"v08/{uuid.uuid4().hex[:8]}/"
    desk(base)
    with ProcessPoolExecutor(1, mp_context=multiprocessing.get_context("spawn")) as evening:
        letters, unknown = evening.submit(reminders, base).result()
    print(f"{letters} reminders written, {unknown} animals not known here")


if __name__ == "__main__":
    main()
