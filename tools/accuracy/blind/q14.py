"""Service start-up: load every tenant's settings before taking traffic."""
import asyncio
import json
import random
import time

from aiobotocore.session import get_session
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
PREFIX = "q14/settings/"
TENANTS = 160


async def seed(client):
    gate = asyncio.Semaphore(10)

    async def put(n):
        rng = random.Random(n)
        doc = {"tenant": n, "limit": rng.randint(10, 500), "beta": rng.random() < 0.2}
        async with gate:
            await client.put_object(Bucket=BUCKET, Key=f"{PREFIX}{n:04d}.json", Body=json.dumps(doc))

    await asyncio.gather(*(put(n) for n in range(TENANTS)))


async def fetch(client, key):
    answer = await client.get_object(Bucket=BUCKET, Key=key)
    async with answer["Body"] as body:
        return json.loads(await body.read())


async def load_settings(client):
    keys = []
    async for page in client.get_paginator("list_objects_v2").paginate(Bucket=BUCKET, Prefix=PREFIX):
        keys += [item["Key"] for item in page.get("Contents", [])]
    settings = {}
    for key in keys:
        doc = await fetch(client, key)
        settings[doc["tenant"]] = doc
    return settings


async def main():
    async with get_session().create_client("s3") as client:
        try:
            await client.create_bucket(Bucket=BUCKET)
        except ClientError:
            pass
        await seed(client)
        began = time.perf_counter()
        settings = await load_settings(client)
        took = time.perf_counter() - began
    beta = sum(doc["beta"] for doc in settings.values())
    print(f"ready: {len(settings)} tenants, {beta} in beta, {took:.1f}s")


if __name__ == "__main__":
    asyncio.run(main())
