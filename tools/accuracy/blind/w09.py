"""Fit a small churn model on the feature table and file its score sheet.

The feature team refreshes the Lance dataset whenever it likes. A score sheet
names the dataset version it was made from, so that anybody can redo it.
"""
import json
import os
import threading

import boto3
import lance
import numpy as np
import pyarrow as pa

BUCKET = "demo-bucket"
URI = f"s3://{BUCKET}/w09/features.lance"
OPTIONS = {
    "aws_endpoint": os.environ["AWS_ENDPOINT_URL"],
    "aws_access_key_id": os.environ["AWS_ACCESS_KEY_ID"],
    "aws_secret_access_key": os.environ["AWS_SECRET_ACCESS_KEY"],
    "aws_region": os.environ["AWS_DEFAULT_REGION"],
    "allow_http": "true",
}
COLUMNS = ["tenure", "tickets", "spend"]


def features(seed, rows=20_000):
    rng = np.random.default_rng(seed)
    x = rng.normal(size=(rows, 3))
    churned = (x @ np.array([-1.2, 0.8, -0.4]) + rng.normal(0, 0.5, rows)) > 0
    return pa.table(
        {
            "customer": np.arange(rows),
            **{name: x[:, i] for i, name in enumerate(COLUMNS)},
            "churned": churned,
        }
    )


def refresh_features():
    """The feature team's job."""
    lance.write_dataset(features(seed=2), URI, mode="overwrite", storage_options=OPTIONS)


def matrix(dataset, where):
    table = dataset.to_table(columns=COLUMNS + ["churned"], filter=where)
    x = np.column_stack([table[c].to_numpy() for c in COLUMNS] + [np.ones(table.num_rows)])
    return x, table["churned"].to_numpy(zero_copy_only=False).astype(float)


def main():
    s3 = boto3.client("s3", endpoint_url=os.environ["AWS_ENDPOINT_URL"])
    try:
        s3.create_bucket(Bucket=BUCKET)
    except s3.exceptions.ClientError:
        pass
    lance.write_dataset(features(seed=1), URI, mode="overwrite", storage_options=OPTIONS)

    version = lance.dataset(URI, storage_options=OPTIONS).version
    other_team = threading.Thread(target=refresh_features)
    other_team.start()

    training = lance.dataset(URI, version=version, storage_options=OPTIONS)
    x, y = matrix(training, "customer % 5 != 0")
    weights, *_ = np.linalg.lstsq(x, y, rcond=None)
    other_team.join()

    holdout = lance.dataset(URI, version=version, storage_options=OPTIONS)
    x, y = matrix(holdout, "customer % 5 = 0")
    accuracy = float((((x @ weights) > 0.5) == (y > 0.5)).mean())

    sheet = {
        "dataset": URI,
        "version": version,
        "weights": dict(zip(COLUMNS + ["bias"], weights.round(5).tolist())),
        "holdout_rows": len(y),
        "accuracy": round(accuracy, 4),
    }
    s3.put_object(
        Bucket=BUCKET,
        Key=f"w09/scores/features-v{version}.json",
        Body=json.dumps(sheet, indent=2).encode(),
        ContentType="application/json",
    )
    print(json.dumps(sheet))


if __name__ == "__main__":
    main()
