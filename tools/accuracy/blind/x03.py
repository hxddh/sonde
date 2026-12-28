"""Driving school: set up the folder of every pupil of a new course.

A pupil's app syncs exactly one folder, pupils/<number>/, so everything the pupil needs has to lie in there: the
handbook of the course (the same for all), the pupil's own lesson plan and the empty log of driving hours.
"""
import json
import random
import uuid
from concurrent.futures import ThreadPoolExecutor
from datetime import date, timedelta

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"x03/{uuid.uuid4().hex[:8]}/"
COURSE = "B-2026-11"
FIRST_EVENING = date(2026, 11, 3)
s3 = boto3.client("s3")


def make_handbook():
    """The handbook as it comes from the print shop."""
    return b"%PDF-1.7\n" + random.Random(5).randbytes(1_700_000) + b"\n%%EOF\n"


def enrolled():
    rng = random.Random(8)
    return [
        {"number": 4100 + n, "name": f"Pupil {n}", "gearbox": rng.choice(["manual", "automatic"])}
        for n in range(36)
    ]


def lesson_plan(pupil):
    evenings = [FIRST_EVENING + timedelta(days=7 * week) for week in range(12)]
    drives = 14 if pupil["gearbox"] == "manual" else 11
    return {
        "course": COURSE,
        "pupil": pupil["name"],
        "theory": [day.isoformat() for day in evenings],
        "drives": [{"lesson": n + 1, "minutes": 90 if n % 4 == 3 else 45} for n in range(drives)],
    }


def set_up(pupil, handbook):
    folder = f"{BASE}pupils/{pupil['number']}/"
    s3.put_object(
        Bucket=BUCKET,
        Key=folder + "handbook.pdf",
        Body=handbook,
        ContentType="application/pdf",
    )
    s3.put_object(
        Bucket=BUCKET,
        Key=folder + "plan.json",
        Body=json.dumps(lesson_plan(pupil), indent=1),
        ContentType="application/json",
    )
    s3.put_object(
        Bucket=BUCKET,
        Key=folder + "hours.csv",
        Body="date,minutes,teacher,remarks\n",
        ContentType="text/csv",
    )
    return folder


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    handbook = make_handbook()
    pupils = enrolled()
    with ThreadPoolExecutor(8) as pool:
        folders = list(pool.map(lambda pupil: set_up(pupil, handbook), pupils))
    print(f"course {COURSE}: {len(folders)} folders ready, {folders[0].removeprefix(BASE)} the first")


if __name__ == "__main__":
    main()
