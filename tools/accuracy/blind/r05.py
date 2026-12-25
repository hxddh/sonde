"""Ask the render farm for previews and collect each one when it is ready."""
import asyncio
import json
import random
import time
import uuid

from aiobotocore.session import get_session
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
SCENES = ["kitchen", "atrium", "garage", "terrace", "lobby", "studio"]


async def farm(client, job):
    """The render farm, elsewhere: takes a request, leaves one result object."""
    answer = await client.get_object(Bucket=BUCKET, Key=f"r05/requests/{job}.json")
    async with answer["Body"] as body:
        request = json.loads(await body.read())
    rng = random.Random(request["scene"])
    await asyncio.sleep(rng.uniform(1.0, 4.0))
    result = {"scene": request["scene"], "status": "done", "frames": rng.randint(20, 90)}
    await client.put_object(Bucket=BUCKET, Key=f"r05/results/{job}.json", Body=json.dumps(result))


async def submit(client, scene):
    job = uuid.uuid4().hex
    await client.put_object(
        Bucket=BUCKET,
        Key=f"r05/requests/{job}.json",
        Body=json.dumps({"scene": scene, "width": 640}),
    )
    return job


async def result_of(client, job, timeout=60):
    give_up = time.monotonic() + timeout
    pause = 0.5
    while True:
        try:
            answer = await client.get_object(Bucket=BUCKET, Key=f"r05/results/{job}.json")
            async with answer["Body"] as body:
                return json.loads(await body.read())
        except ClientError as err:
            if err.response["Error"]["Code"] != "NoSuchKey":
                raise
        if time.monotonic() + pause > give_up:
            raise TimeoutError(f"no result for {job} after {timeout}s")
        await asyncio.sleep(pause * random.uniform(0.8, 1.2))
        pause = min(pause * 1.6, 8)


async def preview(client, scene, farm_jobs):
    job = await submit(client, scene)
    farm_jobs.append(asyncio.create_task(farm(client, job)))
    result = await result_of(client, job)
    if result["status"] != "done":
        raise RuntimeError(f"render of {scene} failed: {result}")
    return scene, result["frames"]


async def main():
    async with get_session().create_client("s3") as client:
        try:
            await client.create_bucket(Bucket=BUCKET)
        except ClientError:
            pass
        farm_jobs = []
        previews = await asyncio.gather(*(preview(client, s, farm_jobs) for s in SCENES))
        await asyncio.gather(*farm_jobs)
    print("previews:", ", ".join(f"{scene} {frames}f" for scene, frames in previews))


if __name__ == "__main__":
    asyncio.run(main())
