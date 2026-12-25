"""Incremental load: every round, take the click files that are new since the last one."""
import asyncio
import json
import random
import uuid
from datetime import datetime, timezone

from aiobotocore.session import get_session
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
ROUNDS = 5


async def trackers(client, inbox, stop):
    """The web trackers: drop a file of clicks every now and then."""
    sent = 0
    while not stop.is_set():
        rng = random.Random(sent)
        clicks = [{"page": f"/p/{rng.randint(1, 50)}", "ms": rng.randint(5, 900)} for _ in range(25)]
        await client.put_object(
            Bucket=BUCKET, Key=f"{inbox}{uuid.uuid4().hex}.json", Body=json.dumps(clicks)
        )
        sent += 1
        await asyncio.sleep(0.12)
    return sent


async def read_json(client, key):
    answer = await client.get_object(Bucket=BUCKET, Key=key)
    async with answer["Body"] as body:
        return json.loads(await body.read())


async def load_state(client, key):
    try:
        return await read_json(client, key)
    except ClientError as err:
        if err.response["Error"]["Code"] != "NoSuchKey":
            raise
    return {"round": 0, "since": "2000-01-01T00:00:00+00:00"}


async def load_round(client, base):
    state = await load_state(client, f"{base}state.json")
    since = datetime.fromisoformat(state["since"])
    fresh = []
    async for page in client.get_paginator("list_objects_v2").paginate(
        Bucket=BUCKET, Prefix=f"{base}inbox/"
    ):
        fresh += [o["Key"] for o in page.get("Contents", []) if o["LastModified"] > since]

    gate = asyncio.Semaphore(4)

    async def take(key):
        async with gate:
            clicks = await read_json(client, key)
            await asyncio.sleep(0.15)  # parse, look up the visitor, clean
            return [c for c in clicks if c["ms"] > 20]

    rows = [row for part in await asyncio.gather(*map(take, fresh)) for row in part]
    await client.put_object(
        Bucket=BUCKET, Key=f"{base}table/part-{state['round']:05d}.json", Body=json.dumps(rows)
    )
    state = {"round": state["round"] + 1, "since": datetime.now(timezone.utc).isoformat()}
    await client.put_object(Bucket=BUCKET, Key=f"{base}state.json", Body=json.dumps(state))
    return len(fresh)


async def main():
    base = f"r12/{uuid.uuid4().hex[:8]}/"
    async with get_session().create_client("s3") as client:
        try:
            await client.create_bucket(Bucket=BUCKET)
        except ClientError:
            pass
        stop = asyncio.Event()
        sender = asyncio.create_task(trackers(client, f"{base}inbox/", stop))
        loaded = 0
        for _ in range(ROUNDS):
            await asyncio.sleep(1)
            loaded += await load_round(client, base)
        stop.set()
        await sender
        await asyncio.sleep(1)
        loaded += await load_round(client, base)
    print("files loaded:", loaded)


if __name__ == "__main__":
    asyncio.run(main())
