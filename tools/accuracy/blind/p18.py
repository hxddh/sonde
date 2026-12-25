"""Rebuild a small lookup table every cycle and publish it."""
import json
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
CURRENT = "p18/current.json"
PARTS = 10
s3 = boto3.client("s3")
pool = ThreadPoolExecutor(10)


def part_keys(generation):
    return [f"p18/gen-{generation:05d}/part-{n:02d}.json" for n in range(PARTS)]


def write_generation(generation):
    def put(job):
        n, key = job
        rows = {str(i): i * generation for i in range(n, 5000, PARTS)}
        s3.put_object(Bucket=BUCKET, Key=key, Body=json.dumps(rows))
    list(pool.map(put, enumerate(part_keys(generation))))


def lookup_table():
    keys = json.loads(s3.get_object(Bucket=BUCKET, Key=CURRENT)["Body"].read())["parts"]
    table = {}
    for body in pool.map(lambda k: s3.get_object(Bucket=BUCKET, Key=k)["Body"].read(), keys):
        table.update(json.loads(body))
    return table


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    for generation in range(1, 9):
        write_generation(generation)
        s3.put_object(Bucket=BUCKET, Key=CURRENT,
                      Body=json.dumps({"generation": generation, "parts": part_keys(generation)}))
        # readers may still be on the previous generation
        if generation > 2:
            old = [{"Key": k} for k in part_keys(generation - 2)]
            res = s3.delete_objects(Bucket=BUCKET, Delete={"Objects": old, "Quiet": True})
            for err in res.get("Errors", []):
                print("not deleted:", err["Key"], err["Code"])
        table = lookup_table()
        print("generation", generation, len(table), "rows", sum(table.values()))


main()
