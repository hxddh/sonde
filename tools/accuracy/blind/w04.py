"""Nightly tidy-up of the clickstream table: keep one row per event_id.

Trackers resend events when a phone reconnects, so the Delta table collects
repeats. The collector keeps appending to the table all night long.
"""
import os
import threading
import time

import boto3
import pandas as pd
from deltalake import DeltaTable, write_deltalake

BUCKET = "demo-bucket"
TABLE = f"s3://{BUCKET}/w04/clickstream"
OPTIONS = {
    "AWS_ENDPOINT_URL": os.environ["AWS_ENDPOINT_URL"],
    "AWS_ACCESS_KEY_ID": os.environ["AWS_ACCESS_KEY_ID"],
    "AWS_SECRET_ACCESS_KEY": os.environ["AWS_SECRET_ACCESS_KEY"],
    "AWS_REGION": os.environ["AWS_DEFAULT_REGION"],
    "AWS_ALLOW_HTTP": "true",
}
PAGES = ["/", "/pricing", "/docs", "/blog", "/login"]


def batch(first_id, size=400):
    ids = list(range(first_id, first_id + size)) + list(range(first_id, first_id + size // 10))
    return pd.DataFrame(
        {
            "event_id": ids,
            "visitor": [f"v{i * 31 % 997:04d}" for i in ids],
            "page": [PAGES[i % len(PAGES)] for i in ids],
        }
    )


def collector(first_batch, batches):
    for n in range(first_batch, first_batch + batches):
        write_deltalake(TABLE, batch(n * 1000), mode="append", storage_options=OPTIONS)
        time.sleep(0.4)


def visitor_is_bot(visitors):
    """Ask the bot-score service about each distinct visitor (slow)."""
    time.sleep(1.5)
    return {v: v.endswith("13") for v in visitors.unique()}


def tidy():
    events = DeltaTable(TABLE, storage_options=OPTIONS).to_pandas()
    unique = events.drop_duplicates(subset="event_id", keep="first").reset_index(drop=True)
    unique["is_bot"] = unique["visitor"].map(visitor_is_bot(unique["visitor"]))
    write_deltalake(
        TABLE,
        unique,
        mode="overwrite",
        schema_mode="overwrite",
        storage_options=OPTIONS,
    )
    return len(events), len(unique)


def main():
    s3 = boto3.client("s3", endpoint_url=os.environ["AWS_ENDPOINT_URL"])
    try:
        s3.create_bucket(Bucket=BUCKET)
    except s3.exceptions.ClientError:
        pass
    write_deltalake(
        TABLE, batch(0), mode="overwrite", schema_mode="overwrite", storage_options=OPTIONS
    )
    collector(1, 2)

    night_shift = threading.Thread(target=collector, args=(3, 4))
    night_shift.start()
    before, after = tidy()
    night_shift.join()
    print(f"tidied {before} rows down to {after}")


if __name__ == "__main__":
    main()
