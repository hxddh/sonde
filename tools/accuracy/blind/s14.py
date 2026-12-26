"""Snapshot table: writers refresh partitions, a janitor frees the files no snapshot uses any more."""
import asyncio
import json
import random
import uuid

from aiobotocore.session import get_session
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
TABLE = f"s14/{uuid.uuid4().hex[:8]}/stock/"
SNAPSHOT = TABLE + "snapshot.json"
CONFLICT = ("PreconditionFailed", "ConditionalRequestConflict")


async def read_snapshot(s3):
    answer = await s3.get_object(Bucket=BUCKET, Key=SNAPSHOT)
    async with answer["Body"] as body:
        return json.loads(await body.read()), answer["ETag"]


async def commit(s3, partition, path):
    """Point the partition at its new file."""
    for attempt in range(15):
        snapshot, etag = await read_snapshot(s3)
        snapshot["version"] += 1
        snapshot["files"][partition] = path
        try:
            await s3.put_object(Bucket=BUCKET, Key=SNAPSHOT, Body=json.dumps(snapshot), IfMatch=etag)
            return
        except ClientError as err:
            if err.response["Error"]["Code"] not in CONFLICT:
                raise
        await asyncio.sleep(random.uniform(0.01, 0.06) * (attempt + 1))
    raise RuntimeError("could not commit")


async def refresh(s3, partition, rounds):
    rng = random.Random(partition)
    for _ in range(rounds):
        rows = [{"sku": n, "qty": rng.randint(0, 500)} for n in range(200)]
        path = f"{TABLE}data/{partition}-{uuid.uuid4().hex}.json"
        await s3.put_object(Bucket=BUCKET, Key=path, Body=json.dumps(rows))
        await asyncio.sleep(rng.uniform(0.1, 0.3))  # column statistics
        await commit(s3, partition, path)
        await asyncio.sleep(rng.uniform(0.2, 0.6))


async def clean(s3):
    snapshot, _ = await read_snapshot(s3)
    in_use = set(snapshot["files"].values())
    unused = []
    async for page in s3.get_paginator("list_objects_v2").paginate(
        Bucket=BUCKET, Prefix=f"{TABLE}data/"
    ):
        unused += [{"Key": o["Key"]} for o in page.get("Contents", []) if o["Key"] not in in_use]
    for i in range(0, len(unused), 1000):
        answer = await s3.delete_objects(Bucket=BUCKET, Delete={"Objects": unused[i:i + 1000]})
        if answer.get("Errors"):
            raise RuntimeError(answer["Errors"][0])
    return len(unused)


async def janitor(s3, stop):
    freed = 0
    while not stop.is_set():
        await asyncio.sleep(0.7)
        freed += await clean(s3)
    return freed


async def total(s3):
    snapshot, _ = await read_snapshot(s3)
    qty, unread = 0, 0
    for path in snapshot["files"].values():
        try:
            answer = await s3.get_object(Bucket=BUCKET, Key=path)
        except s3.exceptions.NoSuchKey:
            unread += 1
            continue
        async with answer["Body"] as body:
            qty += sum(r["qty"] for r in json.loads(await body.read()))
    return qty, unread


async def main():
    async with get_session().create_client("s3") as s3:
        try:
            await s3.create_bucket(Bucket=BUCKET)
        except ClientError:
            pass
        await s3.put_object(Bucket=BUCKET, Key=SNAPSHOT, Body=json.dumps({"version": 0, "files": {}}))
        stop = asyncio.Event()
        cleaner = asyncio.create_task(janitor(s3, stop))
        await asyncio.gather(*(refresh(s3, f"store={n}", 6) for n in range(5)))
        stop.set()
        freed = await cleaner
        print("freed", freed, "files; (stock, unread files) =", await total(s3))


if __name__ == "__main__":
    asyncio.run(main())
