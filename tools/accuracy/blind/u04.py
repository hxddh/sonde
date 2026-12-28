"""Forestry: work out the green cover of a district from its satellite tiles."""
import json
import random
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
import numpy as np
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"u04/{uuid.uuid4().hex[:8]}/"
DISTRICT = "upper-valley"
SIDE = 96
COLUMNS, ROWS = 28, 20
WORKERS = 48

s3 = boto3.client("s3")


def tile_key(column, row):
    return f"{BASE}tiles/{DISTRICT}/{column:03}/{row:03}.raw"


def satellite_pass():
    """Store the tiles of one pass: two bands, red and near infrared, one byte a pixel."""
    rng = np.random.default_rng(28)
    bands = [rng.integers(0, 256, (2, SIDE, SIDE), dtype=np.uint8).tobytes() for _ in range(12)]
    pick = random.Random(20)
    cells = [(column, row) for column in range(COLUMNS) for row in range(ROWS)]

    def store(cell):
        s3.put_object(Bucket=BUCKET, Key=tile_key(*cell), Body=pick.choice(bands))

    with ThreadPoolExecutor(8) as pool:
        list(pool.map(store, cells))
    return cells


def green_share(cell):
    """The share of the tile's pixels that are vegetation."""
    raw = s3.get_object(Bucket=BUCKET, Key=tile_key(*cell))["Body"].read()
    red, infrared = np.frombuffer(raw, np.uint8).reshape(2, SIDE, SIDE).astype(np.float32)
    ndvi = (infrared - red) / np.maximum(infrared + red, 1)
    return float((ndvi > 0.3).mean())


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    cells = satellite_pass()

    with ThreadPoolExecutor(max_workers=WORKERS) as pool:
        shares = list(pool.map(green_share, cells))

    grid = np.array(shares).reshape(COLUMNS, ROWS)
    result = {
        "district": DISTRICT,
        "tiles": len(cells),
        "green_percent": round(100 * float(grid.mean()), 2),
        "by_column": [round(100 * float(value), 1) for value in grid.mean(axis=1)],
    }
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{BASE}cover/{DISTRICT}.json",
        Body=json.dumps(result, indent=2),
        ContentType="application/json",
    )
    print(f"{DISTRICT}: {result['tiles']} tiles, {result['green_percent']} % green")


if __name__ == "__main__":
    main()
