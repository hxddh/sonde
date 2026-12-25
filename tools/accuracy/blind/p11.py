"""Look up a set of customers in a packed profile file."""
import asyncio
import json
import random

from aiobotocore.session import get_session
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
PACK, INDEX = "p11/profiles.pack", "p11/profiles.idx"


def build(n):
    rng, index, blobs, at = random.Random(11), {}, [], 0
    for i in range(n):
        blob = json.dumps({"id": i, "tags": rng.randbytes(rng.randint(400, 1100)).hex()}).encode()
        index[str(i)] = [at, len(blob)]
        blobs.append(blob)
        at += len(blob)
    return b"".join(blobs), index


async def body_of(response):
    async with response["Body"] as body:
        return await body.read()


async def main():
    async with get_session().create_client("s3") as s3:
        try:
            await s3.create_bucket(Bucket=BUCKET)
        except ClientError:
            pass
        pack, index = build(10_000)
        put = await s3.put_object(Bucket=BUCKET, Key=PACK, Body=pack)
        await s3.put_object(Bucket=BUCKET, Key=INDEX,
                            Body=json.dumps({"etag": put["ETag"], "entries": index}))

        idx = json.loads(await body_of(await s3.get_object(Bucket=BUCKET, Key=INDEX)))
        gate = asyncio.Semaphore(10)

        async def lookup(customer):
            at, size = idx["entries"][str(customer)]
            async with gate:
                res = await s3.get_object(Bucket=BUCKET, Key=PACK, IfMatch=idx["etag"],
                                          Range=f"bytes={at}-{at + size - 1}")
                return json.loads(await body_of(res))

        wanted = random.Random(5).sample(range(10_000), 150)
        found = await asyncio.gather(*(lookup(c) for c in wanted))
        print(len(found), "profiles,", sum(len(p["tags"]) for p in found), "characters of tags")


asyncio.run(main())
