"""Condition of the trees in a town's orchards.

The gardeners' tablets send their whole sheet every evening: the places seen before with their
present state, and new ones. A line is about one tree, or about a whole row when the tree is left
empty (hedges, young rows). The table holds each place once, in its latest state, so that the
spraying plan can be counted from it.
"""
import os
import random
import uuid

import boto3
import pyarrow as pa
from botocore.exceptions import ClientError
from deltalake import DeltaTable, write_deltalake

ENDPOINT = os.environ["AWS_ENDPOINT_URL"]
BUCKET = "demo-bucket"
TABLE = f"s3://{BUCKET}/y07/{uuid.uuid4().hex[:8]}/trees"
OPTIONS = {"AWS_ENDPOINT_URL": ENDPOINT, "AWS_ALLOW_HTTP": "true"}
SCHEMA = pa.schema(
    [
        ("orchard", pa.string()),
        ("row", pa.int32()),
        ("tree", pa.int32()),
        ("state", pa.string()),
        ("seen_on", pa.string()),
    ]
)
STATES = ["healthy", "healthy", "scab", "aphids", "pruned"]


def sheet(day, rows, rng):
    """The tablet's sheet of one evening. Every fourth row is kept as a whole."""
    lines = []
    for orchard in ("mill", "church"):
        for row in range(1, rows + 1):
            trees = [None] if row % 4 == 0 else range(1, 11)
            for tree in trees:
                lines.append(
                    {
                        "orchard": orchard,
                        "row": row,
                        "tree": tree,
                        "state": rng.choice(STATES),
                        "seen_on": day,
                    }
                )
    return pa.Table.from_pylist(lines, schema=SCHEMA)


def take_in(lines):
    table = DeltaTable(TABLE, storage_options=OPTIONS)
    return (
        table.merge(
            source=lines,
            predicate="t.orchard = s.orchard AND t.row = s.row AND t.tree = s.tree",
            source_alias="s",
            target_alias="t",
        )
        .when_matched_update_all()
        .when_not_matched_insert_all()
        .execute()
    )


def plan():
    """Places to spray, by orchard."""
    rows = DeltaTable(TABLE, storage_options=OPTIONS).to_pyarrow_table().to_pylist()
    spray = {}
    for place in rows:
        if place["state"] in ("scab", "aphids"):
            spray[place["orchard"]] = spray.get(place["orchard"], 0) + 1
    return len(rows), spray


def main():
    try:
        boto3.client("s3", endpoint_url=ENDPOINT).create_bucket(Bucket=BUCKET)
    except ClientError as err:
        if err.response["Error"]["Code"] not in ("BucketAlreadyOwnedByYou", "BucketAlreadyExists"):
            raise
    rng = random.Random(21)
    write_deltalake(TABLE, SCHEMA.empty_table(), storage_options=OPTIONS)
    for day, rows in (("2026-06-01", 8), ("2026-06-02", 8), ("2026-06-03", 12), ("2026-06-04", 12)):
        take_in(sheet(day, rows, rng))
        places, spray = plan()
        print(f"{day}: {places} places, to spray {spray}")


if __name__ == "__main__":
    main()
