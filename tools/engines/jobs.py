"""Jobs of the engines and table formats as they are today, each written as a user of it writes one.

    python jobs.py NAME     under `sonde run -e demo` (run.py does it)

What is true of each is in jobs.toml. A job checks what it made by reading it back with the engine itself.
"""

import os
import sys
import tempfile
import time
from urllib.parse import urlparse

URL = os.environ["AWS_ENDPOINT_URL"]
HOST = urlparse(URL).netloc
if urlparse(URL).hostname not in ("127.0.0.1", "localhost"):
    sys.exit(f"{HOST} is not a store on this machine: run it under `sonde run -e demo`")
KEY, SECRET = os.environ["AWS_ACCESS_KEY_ID"], os.environ["AWS_SECRET_ACCESS_KEY"]
REGION = os.environ.get("AWS_REGION") or os.environ.get("AWS_DEFAULT_REGION") or "us-east-1"
B = "lake"
# object_store's names (delta-rs, Lance, Polars)
STORE = {
    "aws_endpoint": URL,
    "aws_access_key_id": KEY,
    "aws_secret_access_key": SECRET,
    "aws_region": REGION,
    "allow_http": "true",
    "aws_virtual_hosted_style_request": "false",
}
JOBS = {}


def job(f):
    JOBS[f.__name__.replace("_", "-")] = f
    return f


def rows(first=0, n=2000):
    import pyarrow as pa

    ids = range(first, first + n)
    return pa.table({"id": list(ids), "kind": [f"k{i % 5}" for i in ids], "x": [float(i) for i in ids], "text": [f"row {i} " * 5 for i in ids]})


def arrow():
    import pyarrow.fs as fs

    return fs.S3FileSystem(endpoint_override=URL, access_key=KEY, secret_key=SECRET, region=REGION)


def duck(*extensions):
    import duckdb

    c = duckdb.connect()
    for e in ("httpfs", *extensions):
        c.execute(f"INSTALL {e}; LOAD {e}")
    c.execute(f"CREATE SECRET (TYPE s3, KEY_ID '{KEY}', SECRET '{SECRET}', REGION '{REGION}', ENDPOINT '{HOST}', URL_STYLE 'path', USE_SSL false)")
    return c


# ---------------------------------------------------------------- tables with a log


@job
def delta_rs():
    import deltalake as d

    at, how = f"s3://{B}/t", dict(STORE, conditional_put="etag")
    d.write_deltalake(at, rows(), storage_options=how, configuration={"delta.enableDeletionVectors": "true"})
    t = d.DeltaTable(at, storage_options=how)
    t.delete("id = 5")
    d.write_deltalake(t, rows(2000), mode="append")
    assert d.DeltaTable(at, storage_options=how).to_pyarrow_table(engine="datafusion").num_rows == 3999


@job
def delta_duckdb():
    import deltalake as d

    for i in range(2):
        d.write_deltalake(f"s3://{B}/t", rows(i * 2000), mode="append", storage_options=dict(STORE, conditional_put="etag"))
    assert duck("delta").sql(f"SELECT count(*) FROM delta_scan('s3://{B}/t')").fetchall() == [(4000,)]


def pyiceberg_table(**properties):
    from pyiceberg.catalog.sql import SqlCatalog

    at = {"s3.endpoint": URL, "s3.access-key-id": KEY, "s3.secret-access-key": SECRET, "s3.region": REGION}
    c = SqlCatalog("c", uri=f"sqlite:///{tempfile.mkdtemp()}/c.db", warehouse=f"s3://{B}/wh", **at)
    c.create_namespace("n")
    return c.create_table("n.t", schema=rows().schema, properties=properties)


@job
def iceberg_pyiceberg():
    t = pyiceberg_table(**{"format-version": "2"})
    t.append(rows())
    t.append(rows(2000))
    t.delete("id < 10")
    assert t.scan().to_arrow().num_rows == 3990


@job
def iceberg_late():
    import pyarrow.parquet as pq

    t = pyiceberg_table()
    t.append(rows())
    key = f"{B}/wh/n/t/data/part-z.parquet"
    pq.write_table(rows(2000), key, filesystem=arrow())
    time.sleep(4)
    t.add_files([f"s3://{key}"])
    assert t.scan().to_arrow().num_rows == 4000


def spark(**conf):
    from pyspark.sql import SparkSession

    s3a = {"endpoint": URL, "path.style.access": "true", "access.key": KEY, "secret.key": SECRET, "endpoint.region": REGION}
    of = SparkSession.builder.master("local[2]").config("spark.ui.enabled", "false").config("spark.jars", os.environ["JARS"])
    for k, v in {**{f"spark.hadoop.fs.s3a.{k}": v for k, v in s3a.items()}, **conf}.items():
        of = of.config(k, v)
    return of.getOrCreate()


@job
def iceberg_spark_v3():
    c = "spark.sql.catalog.c"
    s = spark(
        **{
            "spark.sql.extensions": "org.apache.iceberg.spark.extensions.IcebergSparkSessionExtensions",
            "spark.hadoop.fs.s3.impl": "org.apache.hadoop.fs.s3a.S3AFileSystem",
            c: "org.apache.iceberg.spark.SparkCatalog",
            f"{c}.type": "hadoop",
            f"{c}.warehouse": f"s3://{B}/wh",
            f"{c}.io-impl": "org.apache.iceberg.aws.s3.S3FileIO",
            f"{c}.s3.endpoint": URL,
            f"{c}.s3.path-style-access": "true",
        }
    )
    s.sql("create table c.n.t(id bigint, k string) using iceberg tblproperties('format-version'='3', 'write.delete.mode'='merge-on-read')")
    for i in range(2):
        s.sql(f"insert into c.n.t select id + {i} * 1000, cast(id % 5 as string) from range(1000)")
    s.sql("delete from c.n.t where id = 7")
    assert s.sql("select count(*) from c.n.t").collect()[0][0] == 1999
    # (a deletion vector, v3's)
    assert s.sql("select file_format from c.n.t.all_delete_files").collect()[0][0] == "PUFFIN"


def hudi(*writes):
    s = spark(
        **{
            "spark.serializer": "org.apache.spark.serializer.KryoSerializer",
            "spark.kryo.registrator": "org.apache.spark.HoodieSparkKryoRegistrar",
            "spark.sql.extensions": "org.apache.spark.sql.hudi.HoodieSparkSessionExtension",
        }
    )
    names = {"recordkey": "id", "precombine": "ts", "partitionpath": "p"}
    for i, how in enumerate(writes):
        w = s.range(i * 500, i * 500 + 800).selectExpr("id", "id as ts", "id % 3 as p").write.format("hudi").option("hoodie.table.name", "h")
        for k, v in names.items():
            w = w.option(f"hoodie.datasource.write.{k}.field", v)
        for k, v in how.items():
            w = w.option(f"hoodie.{k}", v)
        w.mode("append").save(f"s3a://{B}/hudi")
    assert s.read.format("hudi").load(f"s3a://{B}/hudi").count() == 300 + 500 * len(writes)


@job
def hudi_spark():
    hudi({}, {})


@job
def hudi_lock():
    lock = {
        "write.concurrency.mode": "optimistic_concurrency_control",
        "write.lock.provider": "org.apache.hudi.client.transaction.lock.StorageBasedLockProvider",
        "clean.failed.writes.policy": "LAZY",
    }
    hudi({}, lock, lock)


@job
def paimon():
    import pypaimon

    at = {"s3.endpoint": URL, "s3.access-key": KEY, "s3.secret-key": SECRET, "s3.region": REGION, "s3.path-style-access": "true"}
    at |= {"fs.s3.endpoint": URL, "fs.s3.accessKeyId": KEY, "fs.s3.accessKeySecret": SECRET, "fs.s3.region": REGION}
    c = pypaimon.CatalogFactory.create({"warehouse": f"s3://{B}/wh", **at})
    c.create_database("d", True)
    c.create_table("d.t", pypaimon.Schema.from_pyarrow_schema(rows().schema), True)
    t = c.get_table("d.t")
    for i in range(3):
        b = t.new_batch_write_builder()
        w, k = b.new_write(), b.new_commit()
        w.write_arrow(rows(i * 2000))
        k.commit(w.prepare_commit())
        w.close()
        k.close()
    r = t.new_read_builder()
    assert r.new_read().to_arrow(r.new_scan().plan().splits()).num_rows == 6000


@job
def lance():
    import lance

    at = f"s3://{B}/t.lance"
    ds = lance.write_dataset(rows(), at, storage_options=STORE)
    ds = lance.write_dataset(rows(2000), ds, mode="append")
    ds.delete("id < 10")
    assert ds.count_rows() == 3990 and ds.take([5]).num_rows == 1


@job
def lance_late():
    import lance

    at = f"s3://{B}/t.lance"
    ds = lance.write_dataset(rows(), at, storage_options=STORE)
    files = lance.fragment.write_fragments(rows(2000), at, storage_options=STORE, schema=rows().schema)
    time.sleep(4)
    ds = lance.LanceDataset.commit(at, lance.LanceOperation.Append(files), read_version=ds.version, storage_options=STORE)
    assert ds.count_rows() == 4000


@job
def lance_branch():
    import lance

    ds = lance.write_dataset(rows(), f"s3://{B}/t.lance", storage_options=STORE)
    ds.tags.create("one", 1)
    dev = lance.write_dataset(rows(2000), ds.create_branch("dev"), mode="append")
    assert (dev.count_rows(), ds.count_rows()) == (4000, 2000)


@job
def lancedb():
    import lancedb

    t = lancedb.connect(f"s3://{B}/db", storage_options=STORE).create_table("v", [{"id": i, "vector": [float(i), 1.0, 2.0, 3.0]} for i in range(500)])
    t.add([{"id": 9000, "vector": [1.0, 2.0, 3.0, 4.0]}])
    assert len(t.search([1.0, 1.0, 2.0, 3.0]).limit(3).to_list()) == 3 and t.count_rows() == 501


@job
def slatedb():
    import asyncio

    os.environ.update(AWS_ENDPOINT=URL, AWS_ALLOW_HTTP="true", AWS_BUCKET=B, AWS_REGION=REGION, CLOUD_PROVIDER="aws")
    import slatedb.uniffi as u

    async def main():
        db = await u.DbBuilder("db", u.ObjectStore.resolve(f"s3://{B}")).build()
        for i in range(50):
            await db.put(b"k%d" % i, b"v" * 100)
        await db.flush()
        assert await db.get(b"k7") == b"v" * 100
        await db.shutdown()

    asyncio.run(main())


@job
def icechunk():
    import icechunk
    import numpy as np
    import zarr

    at = icechunk.s3_storage(bucket=B, prefix="ice", endpoint_url=URL, access_key_id=KEY, secret_access_key=SECRET, region=REGION, allow_http=True, force_path_style=True)
    r = icechunk.Repository.create(at)
    for i in range(3):
        w = r.writable_session("main")
        a = zarr.create_array(w.store, name="a", shape=(200, 200), chunks=(50, 50), dtype="f4", overwrite=True)
        a[:] = np.random.rand(200, 200)
        w.commit(f"c{i}")
    assert zarr.open_group(r.readonly_session("main").store, mode="r")["a"][:10].shape == (10, 200)


@job
def ducklake():
    c = duck("ducklake")
    c.execute(f"ATTACH 'ducklake:{tempfile.mkdtemp()}/m.ducklake' AS l (DATA_PATH 's3://{B}/lake/')")
    c.execute("USE l")
    c.execute("CREATE TABLE t AS SELECT range id, range % 7 k FROM range(50000)")
    c.execute("INSERT INTO t SELECT range + 50000, 1 FROM range(20000)")
    c.execute("DELETE FROM t WHERE id < 100")
    assert c.sql("SELECT count(*) FROM t").fetchall() == [(69900,)]


# ---------------------------------------------------------------- files alone


@job
def zarr():
    import numpy as np
    import zarr

    at = {"storage_options": {"endpoint_url": URL, "key": KEY, "secret": SECRET}}
    a = zarr.create_array(f"s3://{B}/a.zarr", shape=(400, 400), chunks=(50, 50), shards=(200, 200), dtype="f4", **at)
    a[:] = np.arange(160_000).reshape(400, 400)
    assert zarr.open_array(f"s3://{B}/a.zarr", **at)[10:60, 10:60].shape == (50, 50)


@job
def polars():
    import polars as pl

    pl.from_arrow(rows()).write_parquet(f"s3://{B}/p/a.parquet", storage_options=STORE)
    assert pl.scan_parquet(f"s3://{B}/p/*.parquet", storage_options=STORE).filter(pl.col("id") < 5).collect().height == 5


@job
def daft():
    import daft
    from daft.io import IOConfig, S3Config

    io = IOConfig(s3=S3Config(endpoint_url=URL, key_id=KEY, access_key=SECRET, region_name=REGION, use_ssl=False))
    daft.from_arrow(rows()).write_parquet(f"s3://{B}/d", io_config=io)
    assert daft.read_parquet(f"s3://{B}/d/*.parquet", io_config=io).where(daft.col("id") < 9).count_rows() == 9


@job
def ray():
    os.environ["RAY_USAGE_STATS_ENABLED"] = "0"
    import ray

    ray.init(num_cpus=2, include_dashboard=False, log_to_driver=False)
    ray.data.range(5000, override_num_blocks=4).write_parquet(f"{B}/r", filesystem=arrow())
    assert ray.data.read_parquet(f"{B}/r", filesystem=arrow()).count() == 5000


def sample(i):
    return {"i": i, "x": bytes(2000)}


@job
def litdata():
    import litdata

    at = {"endpoint_url": URL, "aws_access_key_id": KEY, "aws_secret_access_key": SECRET, "region_name": REGION}
    litdata.optimize(fn=sample, inputs=list(range(400)), output_dir=f"s3://{B}/lit", chunk_bytes="200KB", num_workers=2, storage_options=at)
    ds = litdata.StreamingDataset(f"s3://{B}/lit", storage_options=at, cache_dir=tempfile.mkdtemp())
    assert sum(1 for _ in ds) == 400


# ---------------------------------------------------------------- ready-made tools, each with a store of its own

def sh(*args, **env):
    """A command of this Python's own `bin`, where run.py finds the tools too."""
    import pathlib
    import subprocess

    bin = pathlib.Path(sys.executable).parent
    env = {**os.environ, "PATH": f"{bin}{os.pathsep}{os.environ['PATH']}", **env}
    return subprocess.run(args, env=env, check=True, stdout=subprocess.PIPE, text=True).stdout


def folder(n=40, size=20_000):
    """A folder of `n` files, the same bytes in every run."""
    import pathlib
    import random

    at, some = pathlib.Path(tempfile.mkdtemp()) / "files", random.Random(7)
    at.mkdir()
    for i in range(n):
        (at / f"{i}.bin").write_bytes(some.randbytes(size))
    return at


@job
def restic():
    at = folder()
    env = {"RESTIC_REPOSITORY": f"s3:{URL}/{B}/restic", "RESTIC_PASSWORD": "test", "RESTIC_CACHE_DIR": tempfile.mkdtemp()}
    sh("restic", "init", **env)
    sh("restic", "backup", str(at), **env)
    (at / "0.bin").write_text("new")
    sh("restic", "backup", str(at), **env)
    sh("restic", "forget", "--keep-last", "1", "--prune", **env)
    assert "no errors were found" in sh("restic", "check", "--read-data", **env)


@job
def kopia():
    at, home = folder(), tempfile.mkdtemp()
    env = {"KOPIA_PASSWORD": "test", "KOPIA_CONFIG_PATH": f"{home}/kopia.config", "KOPIA_CACHE_DIRECTORY": f"{home}/cache", "KOPIA_LOG_DIR": f"{home}/log", "KOPIA_CHECK_FOR_UPDATES": "false"}
    sh("kopia", "repository", "create", "s3", "--bucket", B, "--prefix", "kopia/", "--endpoint", HOST, "--disable-tls", "--access-key", KEY, "--secret-access-key", SECRET, **env)
    sh("kopia", "snapshot", "create", str(at), **env)
    sh("kopia", "snapshot", "verify", **env)
    sh("kopia", "maintenance", "run", "--full", **env)


@job
def litestream():
    import pathlib
    import sqlite3

    at = pathlib.Path(tempfile.mkdtemp())
    (at / "ls.yml").write_text(f"dbs:\n  - path: {at}/db\n    replica:\n      url: s3://{B}/ls\n      endpoint: {URL}\n      force-path-style: true\n      region: {REGION}\n")
    # (the job it runs writes to SQLite alone)
    (at / "w.py").write_text(
        f"import sqlite3, time\nc = sqlite3.connect('{at}/db', isolation_level=None)\nc.execute('pragma journal_mode=wal')\nc.execute('create table t (a)')\n"
        "for i in range(5):\n    c.execute('insert into t values (?)', (i,))\n    time.sleep(1.1)\n"
    )
    sh("litestream", "replicate", "-config", str(at / "ls.yml"), "-exec", f"{sys.executable} {at}/w.py")
    sh("litestream", "restore", "-config", str(at / "ls.yml"), "-o", str(at / "back"), str(at / "db"))
    assert sqlite3.connect(at / "back").execute("select count(*) from t").fetchone() == (5,)


@job
def rclone():
    at = folder()
    env = {"RCLONE_S3_PROVIDER": "Other", "RCLONE_S3_ENV_AUTH": "true", "RCLONE_S3_ENDPOINT": URL, "RCLONE_S3_REGION": REGION, "RCLONE_CONFIG": os.devnull}
    sh("rclone", "sync", str(at), f":s3:{B}/rc", **env)
    sh("rclone", "check", str(at), f":s3:{B}/rc", **env)


@job
def clickhouse():
    from chdb import session

    s = session.Session(f"{tempfile.mkdtemp()}/ch")
    s.query("create database d")
    disk = f"disk(type=s3, endpoint='{URL}/{B}/ch/', access_key_id='{KEY}', secret_access_key='{SECRET}')"
    s.query(f"create table d.t (a UInt64, b String) engine = MergeTree order by a settings disk = {disk}")
    for i in range(4):
        s.query(f"insert into d.t select number + {i} * 1000, toString(number) from numbers(1000)")
    s.query("optimize table d.t final")
    assert str(s.query("select count() from d.t")).strip() == "4000"


@job
def dvc():
    import pathlib
    import shutil

    at = pathlib.Path(tempfile.mkdtemp())
    os.chdir(at)
    shutil.copytree(folder(30, 500), at / "data")
    env = {"DVC_NO_ANALYTICS": "1", "DVC_SITE_CACHE_DIR": f"{at}/site", "DVC_GLOBAL_CONFIG_DIR": f"{at}/conf", "DVC_SYSTEM_CONFIG_DIR": f"{at}/conf"}
    sh("dvc", "init", "-q", "--no-scm", **env)
    sh("dvc", "remote", "add", "-d", "r", f"s3://{B}/dvc", **env)
    sh("dvc", "remote", "modify", "r", "endpointurl", URL, **env)
    sh("dvc", "add", "-q", "data", **env)
    sh("dvc", "push", **env)
    shutil.rmtree(at / "data")
    shutil.rmtree(at / ".dvc/cache")
    sh("dvc", "pull", **env)
    assert len(list((at / "data").iterdir())) == 30


@job
def mlflow():
    os.environ.update(MLFLOW_ALLOW_FILE_STORE="true", MLFLOW_S3_ENDPOINT_URL=URL)
    import mlflow

    mlflow.set_tracking_uri(f"file://{tempfile.mkdtemp()}")
    e = mlflow.create_experiment("e", artifact_location=f"s3://{B}/ml")
    at = folder(20, 100)
    with mlflow.start_run(experiment_id=e) as r:
        for step in range(3):
            mlflow.log_artifacts(str(at), f"step/{step}")
    got = mlflow.artifacts.download_artifacts(run_id=r.info.run_id, dst_path=tempfile.mkdtemp())
    assert sum(len(f) for _, _, f in os.walk(got)) == 60


@job
def hf_datasets():
    import datasets

    at = {"storage_options": {"client_kwargs": {"endpoint_url": URL}}}
    d = datasets.Dataset.from_dict({"x": list(range(4000)), "t": ["w" * 200] * 4000})
    d.save_to_disk(f"s3://{B}/hf/d", num_shards=4, **at)
    assert len(datasets.load_from_disk(f"s3://{B}/hf/d", **at)) == 4000
    for i in range(2):
        d.shard(2, i).to_parquet(f"s3://{B}/hf/q/{i}.parquet", **at)
    it = datasets.load_dataset("parquet", data_files=f"s3://{B}/hf/q/*.parquet", streaming=True, split="train", **at)
    assert sum(1 for _ in it) == 4000


@job
def dask():
    import dask.dataframe as dd
    import pandas as pd

    at = {"storage_options": {"client_kwargs": {"endpoint_url": URL}}}
    d = dd.from_pandas(pd.DataFrame({"a": range(8000), "g": [i % 7 for i in range(8000)]}), npartitions=8)
    d.to_parquet(f"s3://{B}/dk/p", write_metadata_file=True, **at)
    assert dd.read_parquet(f"s3://{B}/dk/p", **at).groupby("g").a.sum().compute().sum() == 8000 * 7999 // 2


@job
def opendal():
    import obstore
    import opendal
    from obstore.store import S3Store

    op = opendal.Operator("s3", bucket=B, root="/op", endpoint=URL, region=REGION, access_key_id=KEY, secret_access_key=SECRET)
    for i in range(6):
        op.write(f"{i}.bin", bytes(300_000))
    assert sum(len(op.read(e.path)) for e in op.list("/") if e.path.endswith(".bin")) == 1_800_000
    st = S3Store(B, prefix="op", endpoint=URL, client_options={"allow_http": True})
    assert sum(len(obstore.get(st, f"{i}.bin").bytes()) for i in range(6)) == 1_800_000


if __name__ == "__main__":
    import botocore.session

    try:
        botocore.session.get_session().create_client("s3", endpoint_url=URL, region_name=REGION).create_bucket(Bucket=B)
    except Exception as e:
        print("bucket:", e)
    JOBS[sys.argv[1]]()
    print("done")
    # (threads of an engine's own may outlive its work)
    sys.stdout.flush()
