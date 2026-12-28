"""Building firm: add up the hours on the timesheets that the crews put in their site's folder.

Sheets that are not signed yet lie in a drafts/ folder inside the site's folder and do not count.
"""
import csv
import io
import json
import random
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"u16/{uuid.uuid4().hex[:8]}/"
SHEETS = BASE + "timesheets/2026-W19/"
CREWS = {
    "canal-bridge": ["", "", "", "", "drafts/"],
    "clinic": ["ground-floor/", "ground-floor/", "first-floor/", "first-floor/", "", ""],
    "depot-roof": ["", "", ""],
    "school": ["", "", "", "drafts/", "drafts/"],
    "town-flats": ["block-a/", "block-a/", "block-b/", "block-b/", "block-b/"],
}
s3 = boto3.client("s3")


def crews_hand_in():
    rng = random.Random(19)
    for site, folders in CREWS.items():
        for n, folder in enumerate(folders):
            text = io.StringIO()
            writer = csv.writer(text)
            writer.writerow(["day", "worker", "hours"])
            for day in ("Mon", "Tue", "Wed", "Thu", "Fri"):
                writer.writerow([day, f"W{n:02}", rng.choice([6, 7.5, 8, 8, 9])])
            s3.put_object(
                Bucket=BUCKET,
                Key=f"{SHEETS}{site}/{folder}worker-{n:02}.csv",
                Body=text.getvalue(),
                ContentType="text/csv",
            )


def listing(prefix):
    """The folders and the files directly under a prefix."""
    folders, files = [], []
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=prefix, Delimiter="/")
    for page in pages:
        folders += [entry["Prefix"] for entry in page.get("CommonPrefixes", [])]
        files += [obj["Key"] for obj in page.get("Contents", [])]
    return folders, files


def hours_on(key):
    text = s3.get_object(Bucket=BUCKET, Key=key)["Body"].read().decode()
    return sum(float(row["hours"]) for row in csv.DictReader(io.StringIO(text)))


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    crews_hand_in()

    sites, _ = listing(SHEETS)
    report = {}
    with ThreadPoolExecutor(8) as pool:
        for site in sites:
            _, sheets = listing(site)
            hours = sum(pool.map(hours_on, sheets))
            report[site.removeprefix(SHEETS).rstrip("/")] = {"sheets": len(sheets), "hours": hours}
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{BASE}payroll/2026-W19.json",
        Body=json.dumps(report, indent=2),
        ContentType="application/json",
    )
    for site, row in report.items():
        print(f"{site:14} {row['sheets']:3} sheets {row['hours']:7.1f} h")
    print(f"{'all':14} {sum(row['hours'] for row in report.values()):19.1f} h")


if __name__ == "__main__":
    main()
