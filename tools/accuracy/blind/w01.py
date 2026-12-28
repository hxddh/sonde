"""Interpolate the daily soil-moisture grid (day x station) and store it as one Zarr array.

The stations are split between a few workers, each of which computes its own
block of stations and stores it in the shared array.
"""
import os
from concurrent.futures import ThreadPoolExecutor

import boto3
import numpy as np
import zarr
from zarr.storage import FsspecStore

BUCKET = "demo-bucket"
URL = f"s3://{BUCKET}/w01/soil_moisture.zarr"
DAYS, STATIONS = 360, 1200
WORKERS = 5
STORAGE = {
    "key": os.environ["AWS_ACCESS_KEY_ID"],
    "secret": os.environ["AWS_SECRET_ACCESS_KEY"],
    "client_kwargs": {
        "endpoint_url": os.environ["AWS_ENDPOINT_URL"],
        "region_name": os.environ["AWS_DEFAULT_REGION"],
    },
}


def ensure_bucket():
    s3 = boto3.client("s3", endpoint_url=os.environ["AWS_ENDPOINT_URL"])
    try:
        s3.create_bucket(Bucket=BUCKET)
    except s3.exceptions.ClientError:
        pass


def interpolate(first, last):
    rng = np.random.default_rng(first)
    season = 0.25 + 0.1 * np.sin(np.arange(DAYS) / 58.0)[:, None]
    noise = rng.normal(0, 0.02, size=(DAYS, last - first))
    return (season + noise).astype("float32")


def fill_block(bounds):
    first, last = bounds
    grid = zarr.open_array(FsspecStore.from_url(URL, storage_options=STORAGE), mode="r+")
    grid[:, first:last] = interpolate(first, last)
    return last - first


def main():
    ensure_bucket()
    store = FsspecStore.from_url(URL, storage_options=STORAGE)
    zarr.create_array(
        store,
        shape=(DAYS, STATIONS),
        chunks=(90, 400),
        dtype="float32",
        fill_value=np.nan,
        overwrite=True,
    )

    per_worker = STATIONS // WORKERS
    blocks = [(i * per_worker, (i + 1) * per_worker) for i in range(WORKERS)]
    with ThreadPoolExecutor(max_workers=WORKERS) as pool:
        stored = sum(pool.map(fill_block, blocks))
    print(f"stored {stored} stations x {DAYS} days in {URL}")


if __name__ == "__main__":
    main()
