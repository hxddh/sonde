"""Weather model output: store each time step of a run in a chunked array."""
import boto3
import numpy as np
import zarr
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
STEPS, LAT, LON = 96, 40, 60


def step_forward(field, rng):
    drift = np.roll(field, 1, axis=1) * 0.98
    return drift + rng.normal(0, 0.1, field.shape).astype("float32")


def simulate(url):
    out = zarr.create_array(
        url,
        shape=(STEPS, LAT, LON),
        chunks=(24, LAT, LON),
        dtype="float32",
        overwrite=True,
    )
    rng = np.random.default_rng(42)
    field = rng.normal(15, 5, (LAT, LON)).astype("float32")
    for step in range(STEPS):
        field = step_forward(field, rng)
        out[step] = field
    out.attrs["units"] = "degC"
    return field


def summarise(url):
    data = zarr.open_array(url, mode="r")
    values = data[:]
    return data.attrs["units"], values.mean(axis=(1, 2)), values[-1]


def main():
    try:
        boto3.client("s3").create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    url = f"s3://{BUCKET}/q10/runs/2024-07-01.zarr"
    last = simulate(url)
    units, means, stored = summarise(url)
    assert np.array_equal(last, stored)
    print(f"{len(means)} steps, first {means[0]:.2f} {units}, last {means[-1]:.2f} {units}")


if __name__ == "__main__":
    main()
