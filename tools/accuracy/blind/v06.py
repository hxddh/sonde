"""Architects' office: how much storage does each project use? For the quarterly invoice.

Files lie under projects/<project>/<phase>/<discipline>/<file>, sometimes a folder deeper.
"""
import csv
import io
import random
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"v06/{uuid.uuid4().hex[:8]}/"
PROJECTS = BASE + "projects/"
s3 = boto3.client("s3")


def office_files():
    rng = random.Random(1919)
    names = ["town-hall", "pier-7", "school-ost", "villa-k", "depot", "library", "clinic", "bridge-house"]
    files = []
    for project in names:
        for phase in ("1-study", "2-design", "3-permit", "4-tender"):
            for discipline in ("arch", "struct", "hvac", "electric"):
                folder = f"{PROJECTS}{project}/{phase}/{discipline}/"
                files += [(f"{folder}sheet-{n:02}.dwg", rng.randrange(2_000, 9_000)) for n in range(2)]
                if rng.random() < 0.3:
                    files.append((f"{folder}old/sheet-00.dwg", rng.randrange(2_000, 9_000)))

    def store(file):
        key, size = file
        s3.put_object(Bucket=BUCKET, Key=key, Body=b"AC1032" + bytes(size), ContentType="image/vnd.dwg")

    with ThreadPoolExecutor(10) as pool:
        list(pool.map(store, files))


def look_into(folder):
    """The folders in this folder, and the number and size of the files in it."""
    folders, count, size = [], 0, 0
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=folder, Delimiter="/")
    for page in pages:
        folders += [entry["Prefix"] for entry in page.get("CommonPrefixes", [])]
        for obj in page.get("Contents", []):
            count += 1
            size += obj["Size"]
    return folders, count, size


def usage(folder):
    """Number and size of all files in this folder and below."""
    folders, count, size = look_into(folder)
    for below in folders:
        more, bytes_more = usage(below)
        count += more
        size += bytes_more
    return count, size


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    office_files()

    table = io.StringIO()
    out = csv.writer(table)
    out.writerow(["project", "files", "bytes"])
    projects, _, _ = look_into(PROJECTS)
    for folder in projects:
        count, size = usage(folder)
        name = folder.removeprefix(PROJECTS).rstrip("/")
        out.writerow([name, count, size])
        print(f"{name:14} {count:4} files {size / 1024:8.1f} KB")
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{BASE}reports/usage-2026-q3.csv",
        Body=table.getvalue().encode(),
        ContentType="text/csv",
    )


if __name__ == "__main__":
    main()
