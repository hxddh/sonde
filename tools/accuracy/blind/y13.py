"""Noise complaints at an airport: what was flown over the caller's house?

Radar tracks are stored by day, a folder a day, and are kept for years. The complaints desk enters
the day of a call and gets the lowest and loudest passes. The answer has to be there while the
caller is on the phone.
"""
import os
import random
import uuid
from datetime import date, datetime, timedelta

import boto3
import duckdb
import pyarrow as pa
import pyarrow.parquet as pq
from botocore.exceptions import ClientError

ENDPOINT = os.environ["AWS_ENDPOINT_URL"]
BUCKET = "demo-bucket"
ROOT = f"y13/{uuid.uuid4().hex[:8]}"
DAYS = [date(2026, 5, 1) + timedelta(days=n) for n in range(45)]

s3 = boto3.client("s3", endpoint_url=ENDPOINT)


def store_tracks(day, rng):
    midnight = datetime.combine(day, datetime.min.time())
    seconds = sorted(rng.randrange(86400) for _ in range(5000))
    table = pa.table(
        {
            "seen_at": pa.array([midnight + timedelta(seconds=s) for s in seconds], pa.timestamp("s")),
            "flight": [f"{rng.choice(['KX', 'NV', 'QB'])}{rng.randrange(100, 999)}" for _ in seconds],
            "height_m": [rng.randrange(180, 3400) for _ in seconds],
            "db": [round(rng.uniform(48, 91), 1) for _ in seconds],
            "lat": [rng.uniform(50.0, 50.2) for _ in seconds],
            "lon": [rng.uniform(8.4, 8.7) for _ in seconds],
        }
    )
    out = pa.BufferOutputStream()
    pq.write_table(table, out)
    s3.put_object(Bucket=BUCKET, Key=f"{ROOT}/tracks/day={day}/radar.parquet", Body=out.getvalue().to_pybytes())


def connect():
    scheme, host = ENDPOINT.split("://")
    keys = boto3.Session().get_credentials().get_frozen_credentials()
    db = duckdb.connect()
    db.execute("LOAD httpfs")
    db.execute(
        f"""CREATE SECRET store (TYPE s3, KEY_ID '{keys.access_key}', SECRET '{keys.secret_key}',
            REGION '{s3.meta.region_name}', ENDPOINT '{host}', URL_STYLE 'path', USE_SSL {scheme == 'https'})"""
    )
    db.execute(
        f"CREATE VIEW tracks AS SELECT * FROM read_parquet('s3://{BUCKET}/{ROOT}/tracks/*/radar.parquet')"
    )
    return db


def passes(db, day, south, north):
    return db.execute(
        """
        SELECT flight, strftime(seen_at, '%H:%M') AS at, height_m, db
        FROM tracks
        WHERE strftime(seen_at, '%Y-%m-%d') = ? AND lat BETWEEN ? AND ? AND db > 80
        ORDER BY db DESC, height_m
        LIMIT 5
        """,
        [day.isoformat(), south, north],
    ).fetchall()


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError as err:
        if err.response["Error"]["Code"] not in ("BucketAlreadyOwnedByYou", "BucketAlreadyExists"):
            raise
    rng = random.Random(27)
    for day in DAYS:
        store_tracks(day, rng)
    db = connect()
    for called_about in (date(2026, 5, 30), date(2026, 6, 11)):
        print("passes on", called_about)
        for flight, at, height, loud in passes(db, called_about, 50.08, 50.10):
            print(f"  {at}  {flight}  {height} m  {loud} dB")


if __name__ == "__main__":
    main()
