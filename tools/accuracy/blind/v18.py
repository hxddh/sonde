"""Concert hall: make the tickets for tonight's bookings and queue the mails with the links to them.

A mail must not go out before its ticket can be opened.
"""
import json
import random
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"v18/{uuid.uuid4().hex[:8]}/"
CONCERT = "2026-11-07"
s3 = boto3.client("s3")
ticket_stored = s3.get_waiter("object_exists")


def bookings():
    rng = random.Random(1107)
    seats = [f"{row}{seat}" for row in "ABCDEFGHJK" for seat in range(1, 21)]
    rng.shuffle(seats)
    taken = 0
    for n in range(70):
        count = rng.randrange(1, 5)
        if taken + count > len(seats):
            return
        yield {
            "booking": f"B{4000 + n}",
            "mail": f"guest{n:03}@example.org",
            "seats": sorted(seats[taken:taken + count]),
        }
        taken += count


def ticket_page(booking, seat):
    """One ticket as a page that prints on A6."""
    code = uuid.uuid5(uuid.NAMESPACE_URL, f"{CONCERT}/{booking}/{seat}").hex
    bars = "".join(f'<i style="width:{1 + int(digit, 16) % 4}px"></i>' for digit in code)
    return (
        "<!doctype html><meta charset=utf-8><title>Ticket</title>"
        f"<h1>Row {seat[0]}, seat {seat[1:]}</h1><p>{CONCERT}, doors open at 19:15</p>"
        f"<div class=code>{bars}</div><small>{booking} {code}</small>"
    )


def make_ticket(job):
    """Store one ticket and return its key once it can be opened."""
    booking, seat = job
    key = f"{BASE}tickets/{CONCERT}/{booking}-{seat}.html"
    s3.put_object(
        Bucket=BUCKET,
        Key=key,
        Body=ticket_page(booking, seat).encode(),
        ContentType="text/html; charset=utf-8",
    )
    ticket_stored.wait(Bucket=BUCKET, Key=key, WaiterConfig={"Delay": 1, "MaxAttempts": 10})
    return booking, key


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    orders = {order["booking"]: order for order in bookings()}
    jobs = [(booking, seat) for booking, order in orders.items() for seat in order["seats"]]
    with ThreadPoolExecutor(10) as pool:
        for booking, key in pool.map(make_ticket, jobs):
            orders[booking].setdefault("tickets", []).append(key)

    mails = [json.dumps({"to": order["mail"], "links": order["tickets"]}) for order in orders.values()]
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{BASE}mails/{CONCERT}.jsonl",
        Body="\n".join(mails).encode(),
        ContentType="application/x-ndjson",
    )
    print(f"{len(jobs)} tickets made, {len(mails)} mails queued")


if __name__ == "__main__":
    main()
