"""Score customer shards in parallel, every process with the same model settings."""
import json
import multiprocessing as mp

import boto3

BUCKET = "demo-bucket"
CONFIG = "scoring/config.json"
SHARDS = 12


def seed(s3):
    config = {"weights": {"age": 0.2, "orders": 0.5, "returns": -0.7}, "bias": 1.5}
    s3.put_object(Bucket=BUCKET, Key=CONFIG, Body=json.dumps(config).encode())
    for shard in range(SHARDS):
        rows = [
            {"id": shard * 100 + n, "age": 20 + n, "orders": n % 7, "returns": n % 3}
            for n in range(50)
        ]
        s3.put_object(
            Bucket=BUCKET,
            Key=f"scoring/in/{shard:02d}.json",
            Body=json.dumps(rows).encode(),
        )


_s3 = None
_config = None


def start_worker():
    global _s3, _config
    _s3 = boto3.client("s3")
    _config = json.loads(_s3.get_object(Bucket=BUCKET, Key=CONFIG)["Body"].read())


def score(shard):
    rows = json.loads(
        _s3.get_object(Bucket=BUCKET, Key=f"scoring/in/{shard:02d}.json")["Body"].read()
    )
    weights = _config["weights"]
    scored = [
        {"id": r["id"], "score": round(_config["bias"] + sum(w * r[k] for k, w in weights.items()), 3)}
        for r in rows
    ]
    _s3.put_object(
        Bucket=BUCKET,
        Key=f"scoring/out/{shard:02d}.json",
        Body=json.dumps(scored).encode(),
    )
    return len(scored)


def main():
    seed(boto3.client("s3"))
    with mp.Pool(processes=6, initializer=start_worker) as pool:
        counts = pool.map(score, range(SHARDS), chunksize=1)
    print(f"{sum(counts)} customers scored in {len(counts)} shards")


if __name__ == "__main__":
    main()
