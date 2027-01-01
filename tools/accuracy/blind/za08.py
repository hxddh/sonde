"""Box office counters that sell seats for one show out of a shared object."""
import json
import random
import threading
import time

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
SHOW = "shows/2026-11-20-evening.json"
s3 = boto3.client("s3")


class Busy(Exception):
    pass


def sell(counter, seats):
    for attempt in range(25):
        obj = s3.get_object(Bucket=BUCKET, Key=SHOW)
        show = json.loads(obj["Body"].read())
        if show["free"] < seats:
            return False
        show["free"] -= seats
        show["sales"].append({"counter": counter, "seats": seats})
        try:
            s3.put_object(
                Bucket=BUCKET,
                Key=SHOW,
                Body=json.dumps(show).encode(),
                IfMatch=obj["ETag"],
            )
            return True
        except ClientError as exc:
            if exc.response["Error"]["Code"] not in ("PreconditionFailed", "ConditionalRequestConflict"):
                raise
        time.sleep(random.uniform(0.01, 0.05) * min(attempt + 1, 5))
    raise Busy(f"{counter} could not book {seats} seats")


def counter_shift(name, requests, outcome):
    for seats in requests:
        try:
            outcome.append((name, seats, sell(name, seats)))
        except Exception as exc:
            outcome.append((name, seats, exc))


def main():
    s3.put_object(Bucket=BUCKET, Key=SHOW, Body=json.dumps({"free": 60, "sales": []}).encode())
    outcome = []
    shifts = {"north": [2, 4, 1], "south": [3, 2, 2], "online": [5, 1, 6], "phone": [2, 2, 4]}
    threads = [
        threading.Thread(target=counter_shift, args=(name, requests, outcome))
        for name, requests in shifts.items()
    ]
    for t in threads:
        t.start()
    for t in threads:
        t.join()

    failed = [row for row in outcome if isinstance(row[2], Exception)]
    if failed:
        raise SystemExit(f"bookings failed: {failed}")
    sold = sum(seats for _, seats, ok in outcome if ok)
    show = json.loads(s3.get_object(Bucket=BUCKET, Key=SHOW)["Body"].read())
    print(f"sold {sold}, free {show['free']}, sales recorded {len(show['sales'])}")
    if sold + show["free"] != 60:
        raise SystemExit("seat count does not add up")


if __name__ == "__main__":
    main()
