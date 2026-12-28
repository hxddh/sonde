"""Public swimming pool: season tickets and the turnstile.

members/<id>.json holds what the desk knows of a member, cards/<card number>.json tells the turnstile whose card
that is, so that it has to read a single small object. A member who has lost the card gets a new one at the desk.
"""
import json
import random
import uuid
from concurrent.futures import ThreadPoolExecutor
from datetime import date

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"x13/{uuid.uuid4().hex[:8]}/"
TODAY = date(2026, 7, 4)
s3 = boto3.client("s3")
rng = random.Random(50)


def put(key, value):
    s3.put_object(Bucket=BUCKET, Key=BASE + key, Body=json.dumps(value), ContentType="application/json")


def get(key):
    try:
        return json.loads(s3.get_object(Bucket=BUCKET, Key=BASE + key)["Body"].read())
    except s3.exceptions.NoSuchKey:
        return None


def new_card_number():
    return f"{rng.randrange(10**11, 10**12)}"


def hand_out_card(member):
    """Give a member a card with a fresh number and make it known to the turnstile."""
    card = new_card_number()
    put(f"cards/{card}.json", {"member": member["id"], "valid_until": member["paid_until"]})
    member["card"] = card
    put(f"members/{member['id']}.json", member)
    return card


def join(number):
    member = {
        "id": f"m{number:05}",
        "name": f"Swimmer {number}",
        "paid_until": date(2026, rng.choice([6, 9, 12]), 30).isoformat(),
    }
    return member["id"], hand_out_card(member)


def replace_lost_card(member_id):
    member = get(f"members/{member_id}.json")
    if member is None:
        raise KeyError(member_id)
    return hand_out_card(member)


def turnstile(card):
    """Open for a card that is known and paid for?"""
    entry = get(f"cards/{card}.json")
    return entry is not None and date.fromisoformat(entry["valid_until"]) >= TODAY


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    cards = dict(join(number) for number in range(1, 61))

    in_circulation = list(cards.values())
    for member_id in rng.sample(sorted(cards), 7):
        cards[member_id] = replace_lost_card(member_id)
        in_circulation.append(cards[member_id])

    visitors = rng.sample(in_circulation, 45) + [new_card_number()]
    with ThreadPoolExecutor(4) as pool:
        opened = list(pool.map(turnstile, visitors))
    print(f"{len(cards)} members, 7 lost cards replaced")
    print(f"{len(visitors)} cards held to the turnstile, {sum(opened)} let in")


if __name__ == "__main__":
    main()
