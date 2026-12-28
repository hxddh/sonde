"""Keep the election-night tally up to date while the districts send their counts.

A district uploads one CSV when it has finished counting. The tally looks for
new files every second until the desk closes.
"""
import os
import threading
import time

import boto3
import pandas as pd
import s3fs

BUCKET = "demo-bucket"
INBOX = f"{BUCKET}/w10/counts"
PARTIES = ["blue", "green", "orange"]
DESK_OPEN_SECONDS = 6


def district_csv(number):
    rows = [f"{number},{party},{1000 + number * 37 % 400 + i * 90}" for i, party in enumerate(PARTIES)]
    return "\n".join(["district,party,votes", *rows]) + "\n"


def districts(client, numbers, pause):
    for number in numbers:
        client.put_object(
            Bucket=BUCKET,
            Key=f"w10/counts/district-{number:03d}.csv",
            Body=district_csv(number).encode(),
        )
        time.sleep(pause)


def new_counts(fs, seen):
    frames = []
    for path in sorted(fs.ls(INBOX, detail=False)):
        if path in seen or not path.endswith(".csv"):
            continue
        with fs.open(path, "rb") as f:
            frames.append(pd.read_csv(f))
        seen.add(path)
    return frames


def main():
    client = boto3.client("s3", endpoint_url=os.environ["AWS_ENDPOINT_URL"])
    try:
        client.create_bucket(Bucket=BUCKET)
    except client.exceptions.ClientError:
        pass
    for old in client.list_objects_v2(Bucket=BUCKET, Prefix="w10/").get("Contents", []):
        client.delete_object(Bucket=BUCKET, Key=old["Key"])
    districts(client, range(1, 4), pause=0)
    late = threading.Thread(target=districts, args=(client, range(4, 10), 0.6))
    late.start()

    fs = s3fs.S3FileSystem(
        key=os.environ["AWS_ACCESS_KEY_ID"],
        secret=os.environ["AWS_SECRET_ACCESS_KEY"],
        client_kwargs={
            "endpoint_url": os.environ["AWS_ENDPOINT_URL"],
            "region_name": os.environ["AWS_DEFAULT_REGION"],
        },
    )
    seen, counts = set(), pd.DataFrame(columns=["district", "party", "votes"])
    closes = time.monotonic() + DESK_OPEN_SECONDS
    while time.monotonic() < closes:
        fresh = new_counts(fs, seen)
        if fresh:
            counts = pd.concat([counts, *fresh], ignore_index=True)
            tally = counts.groupby("party", as_index=False)["votes"].sum()
            with fs.open(f"{BUCKET}/w10/published/tally.csv", "w") as f:
                tally.to_csv(f, index=False)
        time.sleep(1)
    late.join()
    print(f"desk closed with {counts['district'].nunique()} districts in the tally")


if __name__ == "__main__":
    main()
