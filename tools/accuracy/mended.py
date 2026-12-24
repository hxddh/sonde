"""Jobs of open-source data tools with a mistake their users do make, each beside itself with sonde's change made.

    python mended.py NAME|NAME-mended PREFIX

What is true of each (the root cause, its line, what the change is, how many requests are left) is in mended.toml.
"""

import atexit
import os
import pathlib
import sys

import pandas as pd
import pyarrow as pa

B = "s3://demo/"
URL = os.environ["AWS_ENDPOINT_URL"]
KEY, SECRET = os.environ["AWS_ACCESS_KEY_ID"], os.environ["AWS_SECRET_ACCESS_KEY"]
HTTP = {"AWS_ENDPOINT_URL": URL, "AWS_ALLOW_HTTP": "true"}
FRAME = pd.DataFrame({"id": range(200), "v": [1.5] * 200})
TABLE = pa.Table.from_pandas(FRAME)
JOBS = {}


def job(f):
    JOBS[f.__name__.replace("_", "-")] = f
    return f


def arrow_s3(**how):
    from pyarrow.fs import S3FileSystem

    return S3FileSystem(access_key=KEY, secret_key=SECRET, endpoint_override=URL, region="us-east-1", **how)


@job
def polars_files(t):
    import polars as pl

    for i in range(40):
        pl.from_pandas(FRAME).write_parquet(f"{B}{t}in/{i}.parquet", storage_options=HTTP)
    for i in range(40):
        pl.read_parquet(f"{B}{t}in/{i}.parquet", storage_options=HTTP)


@job
def polars_files_mended(t):
    import polars as pl

    frames = [pl.from_pandas(FRAME) for _ in range(40)]
    pl.concat(frames).write_parquet(f"{B}{t}in/all.parquet", storage_options=HTTP)
    pl.read_parquet(f"{B}{t}in/all.parquet", storage_options=HTTP)


@job
def pandas_files(t):
    for i in range(40):
        FRAME.to_parquet(f"{B}{t}in/{i}.parquet")
    pd.concat([pd.read_parquet(f"{B}{t}in/{i}.parquet") for i in range(40)])


@job
def pandas_files_mended(t):
    frames = [FRAME] * 40
    pd.concat(frames).to_parquet(f"{B}{t}in/all.parquet")
    pd.read_parquet(f"{B}{t}in/all.parquet")


@job
def delta_commits(t):
    from deltalake import DeltaTable, write_deltalake

    for _ in range(30):
        write_deltalake(f"{B}{t}tab", FRAME, mode="append", storage_options=HTTP)
    for _ in range(5):
        DeltaTable(f"{B}{t}tab", storage_options=HTTP).to_pandas()


@job
def delta_commits_mended(t):
    from deltalake import DeltaTable, write_deltalake

    batches = [TABLE] * 30
    write_deltalake(f"{B}{t}tab", pa.concat_tables(batches), mode="append", storage_options=HTTP)
    for _ in range(5):
        DeltaTable(f"{B}{t}tab", storage_options=HTTP).to_pandas()


def iceberg(t):
    from pyiceberg.catalog.sql import SqlCatalog

    db = pathlib.Path.cwd() / (t.replace("/", "_") + ".db")
    at = {"s3.endpoint": URL, "s3.access-key-id": KEY, "s3.secret-access-key": SECRET, "s3.region": "us-east-1"}
    c = SqlCatalog("c", uri=f"sqlite:///{db}", warehouse=B + t + "wh", **at)
    c.create_namespace("n")
    return c, c.create_table("n.t", TABLE.schema)


@job
def iceberg_commits(t):
    catalog, table = iceberg(t)
    for _ in range(20):
        table.append(TABLE)
    for _ in range(3):
        catalog.load_table("n.t").scan(row_filter="id = 5").to_arrow()


@job
def iceberg_commits_mended(t):
    catalog, table = iceberg(t)
    batches = [TABLE] * 20
    table.append(pa.concat_tables(batches))
    for _ in range(3):
        catalog.load_table("n.t").scan(row_filter="id = 5").to_arrow()


@job
def lance_versions(t):
    import lance

    for i in range(20):
        lance.write_dataset(TABLE, f"{B}{t}l.lance", mode="append" if i else "create", storage_options=HTTP)
    for i in range(20):
        lance.dataset(f"{B}{t}l.lance", storage_options=HTTP).take([i])


@job
def lance_versions_mended(t):
    import lance

    batches = [TABLE] * 20
    ds = lance.write_dataset(pa.concat_tables(batches), f"{B}{t}l.lance", mode="create", storage_options=HTTP)
    for i in range(20):
        ds.take([i])


@job
def s3fs_exists(t):
    import s3fs

    fs = s3fs.S3FileSystem()
    for i in range(40):
        fs.pipe(f"{B}{t}in/{i}.txt", b"x" * 500)
    fs = s3fs.S3FileSystem(skip_instance_cache=True)
    for i in range(40):
        if fs.exists(f"{B}{t}in/{i}.txt"):
            fs.cat(f"{B}{t}in/{i}.txt")


@job
def s3fs_exists_mended(t):
    import s3fs

    fs = s3fs.S3FileSystem(max_concurrency=1)
    for i in range(40):
        fs.pipe(f"{B}{t}in/{i}.txt", b"x" * 500)
    fs = s3fs.S3FileSystem(skip_instance_cache=True, max_concurrency=1)
    for i in range(40):
        try:
            fs.cat_file(f"{B}{t}in/{i}.txt")
        except FileNotFoundError:
            pass


@job
def arrow_listed(t):
    import pyarrow.dataset as ds
    import pyarrow.parquet as pq

    s3 = arrow_s3(allow_delayed_open=True)
    for day in range(20):
        pq.write_table(TABLE, f"demo/{t}days/day={day}/p.parquet", filesystem=s3)
    for day in range(20):
        ds.dataset(f"demo/{t}days", filesystem=s3, format="parquet", partitioning="hive").to_table(filter=ds.field("day") == day)


@job
def arrow_listed_mended(t):
    import pyarrow.dataset as ds
    import pyarrow.parquet as pq

    s3 = arrow_s3(allow_delayed_open=True)
    for day in range(20):
        pq.write_table(TABLE, f"demo/{t}days/day={day}/p.parquet", filesystem=s3)
    days = ds.dataset(f"demo/{t}days", filesystem=s3, format="parquet", partitioning="hive")
    for day in range(20):
        days.to_table(filter=ds.field("day") == day)


def zarr_array(t, chunks):
    import numpy as np
    import zarr

    store = zarr.storage.FsspecStore.from_url(f"{B}{t}a.zarr")
    a = zarr.create_array(store, shape=(100, 100), chunks=chunks, dtype="f4", overwrite=True)
    a[:] = np.ones((100, 100))
    return a


@job
def zarr_chunks(t):
    a = zarr_array(t, (10, 10))
    for i in range(20):
        a[i]


@job
def zarr_chunks_mended(t):
    a = zarr_array(t, (100, 100))
    block = a[0:20]
    for i in range(20):
        block[i]


if __name__ == "__main__":
    JOBS[sys.argv[1]](sys.argv[2])
    # The work is done and what is to run at exit has: end here. One run in fifty of delta-rs's hangs in the
    # interpreter's own end, with sonde or without it
    atexit._run_exitfuncs()
    sys.stdout.flush()
    os._exit(0)
