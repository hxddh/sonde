"""Export the helpdesk's tickets of a month as one NDJSON object for the analysts.

The analysts' import starts as soon as the object is there.
"""
import json
import os
import time

import boto3
from smart_open import open as sopen

BUCKET = "demo-bucket"
KEY = "w06/exports/tickets-2025-01.ndjson"
PAGES = 60
PER_PAGE = 250


class HelpdeskError(Exception):
    pass


class Helpdesk:
    """Stand-in for the helpdesk's HTTP API, which drops a connection now and then."""

    def __init__(self):
        self.drops = 1

    def tickets(self):
        for page in range(PAGES):
            if page == 45 and self.drops:
                self.drops -= 1
                raise HelpdeskError("connection reset while reading page 45")
            for n in range(PER_PAGE):
                number = page * PER_PAGE + n
                yield {
                    "ticket": number,
                    "opened": f"2025-01-{1 + number % 31:02d}",
                    "status": "closed" if number % 5 else "open",
                    "body": f"Ticket {number}: " + "the printer is on fire again. " * 25,
                }


def export(helpdesk, client):
    written = 0
    with sopen(
        f"s3://{BUCKET}/{KEY}",
        "w",
        encoding="utf-8",
        transport_params={"client": client, "min_part_size": 5 * 1024 * 1024},
    ) as out:
        for ticket in helpdesk.tickets():
            out.write(json.dumps(ticket) + "\n")
            written += 1
    return written


def main():
    client = boto3.client("s3", endpoint_url=os.environ["AWS_ENDPOINT_URL"])
    try:
        client.create_bucket(Bucket=BUCKET)
    except client.exceptions.ClientError:
        pass

    helpdesk = Helpdesk()
    attempts = 4
    for attempt in range(1, attempts + 1):
        try:
            written = export(helpdesk, client)
            break
        except HelpdeskError as error:
            print(f"attempt {attempt}: {error}")
            if attempt == attempts:
                raise
            time.sleep(0.5 * attempt)
    print(f"exported {written} tickets to s3://{BUCKET}/{KEY}")


if __name__ == "__main__":
    main()
