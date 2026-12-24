"""Jobs of open-source projects that write to object storage, as a job of theirs is written: programs that are not ours.

    python projects.py NAME PREFIX

What is true of each is in projects.toml, from what the project's own documentation says the call does and from what
the store and the table held after it, read back with the project itself.
"""

import os
import pathlib
import sys
import tempfile
import time

import pyarrow as pa

B = "s3://demo/"
URL = os.environ["AWS_ENDPOINT_URL"]
KEY, SECRET = os.environ["AWS_ACCESS_KEY_ID"], os.environ["AWS_SECRET_ACCESS_KEY"]
JOBS = {}


def job(f):
    JOBS[f.__name__.replace("_", "-")] = f
    return f


def rows(n=300):
    return pa.table({"id": list(range(n)), "day": [f"d{i % 3}" for i in range(n)], "v": [i * i for i in range(n)]})


# ---------------------------------------------------------------- tables with a log

DELTA = {"AWS_ALLOW_HTTP": "true", "AWS_S3_ADDRESSING_STYLE": "path", "conditional_put": "etag", "AWS_ENDPOINT_URL": URL}


@job
def delta_append(t):
    from deltalake import write_deltalake

    for _ in range(3):
        write_deltalake(B + t + "tab", rows(), mode="append", storage_options=DELTA)


@job
def delta_overwrite(t):
    from deltalake import write_deltalake

    write_deltalake(B + t + "tab", rows(), mode="overwrite", storage_options=DELTA)


def iceberg(t, how):
    from pyiceberg.catalog.sql import SqlCatalog

    # the catalog is the team's database: it outlives a killed run, and each place has its own
    db = pathlib.Path.cwd() / (t.replace("/", "_") + ".db")
    at = {"s3.endpoint": URL, "s3.access-key-id": KEY, "s3.secret-access-key": SECRET, "s3.region": "us-east-1"}
    c = SqlCatalog("c", uri=f"sqlite:///{db}", warehouse=B + t + "wh", **at)
    c.create_namespace_if_not_exists("n")
    with c.create_table_if_not_exists("n.t", rows().schema).transaction() as change:
        getattr(change, how)(rows())
        # each copy takes seconds to import the project, and one is begun half-way through the other: this one commits
        # once the other has read the table, or they would be two runs one after the other, not two at once
        if "two-copies" in t:
            time.sleep(6)


@job
def iceberg_append(t):
    iceberg(t, "append")


@job
def iceberg_overwrite(t):
    iceberg(t, "overwrite")


@job
def lance_overwrite(t):
    import lance

    at = {"allow_http": "true", "aws_endpoint": URL, "aws_region": "us-east-1"}
    lance.write_dataset(rows(), B + t + "tab.lance", mode="overwrite", storage_options=at)


def loads(t, how):
    os.environ["RUNTIME__DLTHUB_TELEMETRY"] = "false"
    import dlt
    from dlt.destinations import filesystem

    at = {"aws_access_key_id": KEY, "aws_secret_access_key": SECRET, "endpoint_url": URL, "region_name": "us-east-1"}
    items = dlt.resource([{"id": i, "v": i * i} for i in range(50)], name="items", write_disposition=how)
    # a new machine each time: what the pipeline knew of itself is in the store alone
    p = dlt.pipeline("p", destination=filesystem(bucket_url=B + t + "lake", credentials=at), dataset_name="d", pipelines_dir=tempfile.mkdtemp())
    p.run(items)


@job
def dlt_replace(t):
    loads(t, "replace")


@job
def dlt_append(t):
    loads(t, "append")


# ---------------------------------------------------------------- files

def duck():
    import duckdb

    c = duckdb.connect()
    c.execute("INSTALL httpfs; LOAD httpfs")
    c.execute(f"CREATE SECRET (TYPE s3, KEY_ID '{KEY}', SECRET '{SECRET}', REGION 'us-east-1', ENDPOINT '{URL.split('//')[1]}', URL_STYLE 'path', USE_SSL false)")
    c.register("rows", rows())
    return c


@job
def duckdb_one_file(t):
    duck().execute(f"COPY (FROM rows) TO '{B}{t}out.parquet'")


@job
def duckdb_partitions_overwritten(t):
    duck().execute(f"COPY (FROM rows) TO '{B}{t}out' (FORMAT parquet, PARTITION_BY (day), OVERWRITE_OR_IGNORE)")


@job
def duckdb_partitions_appended(t):
    duck().execute(f"COPY (FROM rows) TO '{B}{t}out' (FORMAT parquet, PARTITION_BY (day), APPEND)")


@job
def polars_one_file(t):
    import polars

    polars.from_arrow(rows()).write_parquet(B + t + "out.parquet", storage_options={"aws_endpoint_url": URL, "aws_allow_http": "true"})


@job
def pandas_one_file(t):
    rows().to_pandas().to_parquet(B + t + "out.parquet", storage_options={"client_kwargs": {"endpoint_url": URL}})


def arrow(t, **how):
    import pyarrow.dataset as ds
    from pyarrow.fs import S3FileSystem

    fs = S3FileSystem(access_key=KEY, secret_key=SECRET, endpoint_override=URL, region="us-east-1")
    ds.write_dataset(rows(), "demo/" + t + "out", format="parquet", partitioning=["day"], filesystem=fs, **how)


@job
def arrow_dataset_as_it_comes(t):
    arrow(t)


@job
def arrow_dataset_overwritten(t):
    arrow(t, existing_data_behavior="overwrite_or_ignore")


@job
def arrow_partitions_replaced(t):
    arrow(t, existing_data_behavior="delete_matching")


@job
def zarr_array_made_again(t):
    import numpy
    import zarr

    a = zarr.create_array(B + t + "a.zarr", shape=(400,), chunks=(100,), dtype="i8", overwrite=True, storage_options={"client_kwargs": {"endpoint_url": URL}})
    a[:] = numpy.arange(400)


@job
def smart_open_lines(t):
    import boto3
    from smart_open import open as sopen

    with sopen(B + t + "out.jsonl", "w", transport_params={"client": boto3.client("s3")}) as f:
        for i in range(300):
            f.write(f'{{"id": {i}}}\n')


if __name__ == "__main__":
    JOBS[sys.argv[1]](sys.argv[2])
