"""Weather station: collect readings and store them hour by hour, one object per hour."""
import json
import random
import uuid
from datetime import datetime, timedelta, timezone

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"s20/{uuid.uuid4().hex[:8]}/readings/"
s3 = boto3.client("s3")


class Collector:
    """Keeps the readings of the current hour in memory and stores them when it ends."""

    def __init__(self, station):
        self.station = station
        self.hour = None
        self.readings = []
        self.stored = 0

    def add(self, moment, reading):
        hour = moment.replace(minute=0, second=0, microsecond=0)
        if hour != self.hour:
            self.flush()
            self.hour = hour
        self.readings.append({"at": moment.isoformat(), **reading})

    def flush(self):
        if not self.readings:
            return
        key = f"{BASE}{self.station}/{self.hour:%Y/%m/%d/%H}.jsonl"
        try:
            s3.put_object(
                Bucket=BUCKET,
                Key=key,
                Body="\n".join(json.dumps(r) for r in self.readings),
                ContentType="application/x-ndjson",
                IfNoneMatch="*",
            )
        except ClientError as err:
            if err.response["Error"]["Code"] != "PreconditionFailed":
                raise
            # This hour is in S3 already.
        self.stored += len(self.readings)
        self.readings = []


def sensor(start, minutes):
    for n in range(minutes):
        moment = start + timedelta(minutes=n)
        rng = random.Random(moment.isoformat())
        yield moment, {"celsius": round(rng.gauss(14, 3), 1), "hpa": round(rng.gauss(1013, 6), 1)}


def service(station, start, minutes):
    """One life of the service, from its start to the stop signal."""
    collector = Collector(station)
    for moment, reading in sensor(start, minutes):
        collector.add(moment, reading)
    collector.flush()
    return collector.stored


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    total = 0
    for station in ("harbour", "hill", "airport"):
        start = datetime(2024, 5, 14, 6, 0, tzinfo=timezone.utc)
        for minutes in (255, 95, 310):  # restarted twice that day, for updates
            total += service(station, start, minutes)
            start += timedelta(minutes=minutes)
    print("stored", total, "readings")


if __name__ == "__main__":
    main()
