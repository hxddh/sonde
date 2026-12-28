"""Sign-up for the workshops of an adult education centre.

Each workshop has a small JSON file with the people who have signed up. The web servers have no
database: a sign-up is read, added to and written back, and the store itself takes care that two
at the same moment do not wipe each other out. Whoever gets the confirmation page has a place.
"""
import json
import os
import random
import time
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

ENDPOINT = os.environ["AWS_ENDPOINT_URL"]
BUCKET = "demo-bucket"
ROOT = f"y17/{uuid.uuid4().hex[:8]}/workshops"
WORKSHOPS = {"pottery": 30, "bookbinding": 24, "welding": 16}
TRIES = 4

s3 = boto3.client("s3", endpoint_url=ENDPOINT)


class Full(Exception):
    pass


def read(workshop):
    answer = s3.get_object(Bucket=BUCKET, Key=f"{ROOT}/{workshop}.json")
    return json.loads(answer["Body"].read()), answer["ETag"]


def sign_up(workshop, person):
    """Add the person to the list, unless the workshop is full."""
    for _ in range(TRIES):
        course, etag = read(workshop)
        if person in course["people"]:
            return
        if len(course["people"]) >= course["places"]:
            raise Full(workshop)
        course["people"].append(person)
        try:
            s3.put_object(
                Bucket=BUCKET,
                Key=f"{ROOT}/{workshop}.json",
                Body=json.dumps(course).encode(),
                ContentType="application/json",
                IfMatch=etag,
            )
            return
        except ClientError as err:
            # Somebody else was quicker: read the list again and add to that.
            if err.response["Error"]["Code"] not in ("PreconditionFailed", "ConditionalRequestConflict"):
                raise
            time.sleep(0.02)


def handle(request):
    """One request to a web server. Returns the page the person sees."""
    workshop, person = request
    try:
        sign_up(workshop, person)
    except Full:
        return "sorry, full"
    return "confirmed"


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError as err:
        if err.response["Error"]["Code"] not in ("BucketAlreadyOwnedByYou", "BucketAlreadyExists"):
            raise
    for workshop, places in WORKSHOPS.items():
        course = {"workshop": workshop, "places": places, "people": []}
        s3.put_object(Bucket=BUCKET, Key=f"{ROOT}/{workshop}.json", Body=json.dumps(course).encode())

    # Sign-up opens at eight, and everybody is there.
    requests = [("pottery", f"guest-{n:02d}") for n in range(20)]
    requests += [("bookbinding", f"guest-{n:02d}") for n in range(8, 20)]
    requests += [("welding", f"guest-{n:02d}") for n in range(4)]
    random.Random(8).shuffle(requests)
    with ThreadPoolExecutor(12) as pool:
        pages = list(pool.map(handle, requests))
    print("requests:", len(pages), "confirmed:", pages.count("confirmed"))
    for workshop in WORKSHOPS:
        course, _ = read(workshop)
        print(f"{workshop}: {len(course['people'])} of {course['places']} places taken")


if __name__ == "__main__":
    main()
