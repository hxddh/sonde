"""Loaders write partitions and register each one in the table's catalog."""
import asyncio
import json

from aiobotocore.session import get_session
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
CATALOG = "p09/catalog.json"


async def register(s3, partition, rows):
    res = await s3.get_object(Bucket=BUCKET, Key=CATALOG)
    async with res["Body"] as body:
        catalog = json.loads(await body.read())
    catalog["partitions"][partition] = rows
    await s3.put_object(Bucket=BUCKET, Key=CATALOG, Body=json.dumps(catalog))


async def loader(s3, region):
    for hour in range(8):
        partition = f"region={region}/hour={hour:02d}"
        rows = [{"region": region, "hour": hour, "v": i * hour} for i in range(150 + 10 * region)]
        await s3.put_object(Bucket=BUCKET, Key=f"p09/data/{partition}/part-0.json", Body=json.dumps(rows))
        await register(s3, partition, len(rows))


async def main():
    async with get_session().create_client("s3") as s3:
        try:
            await s3.create_bucket(Bucket=BUCKET)
        except ClientError:
            pass
        await s3.put_object(Bucket=BUCKET, Key=CATALOG, Body=json.dumps({"partitions": {}}))
        await asyncio.gather(*(loader(s3, r) for r in range(8)))
        res = await s3.get_object(Bucket=BUCKET, Key=CATALOG)
        async with res["Body"] as body:
            catalog = json.loads(await body.read())
        print(len(catalog["partitions"]), "partitions,", sum(catalog["partitions"].values()), "rows")


asyncio.run(main())
