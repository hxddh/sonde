"""Programs whose mistakes are known, each beside a right one that looks like it.

    python cases.py NAME PREFIX

What sonde should say of each is in cases.toml, written from what the program
does, never from what sonde said of it.
"""

import gzip
import io
import json
import sys
import time
import uuid
from concurrent.futures import ThreadPoolExecutor
from datetime import UTC, datetime, timedelta
from threading import Barrier
from urllib.parse import quote_plus, unquote_plus

import boto3
from botocore.config import Config
from botocore.exceptions import ClientError

B = "demo"
s3 = boto3.client("s3", config=Config(max_pool_connections=16))
CASES = {}


def case(f):
    CASES[f.__name__.replace("_", "-")] = f
    return f


def put(k, body, client=None, **kw):
    body = body if isinstance(body, bytes) else json.dumps(body).encode()
    return (client or s3).put_object(Bucket=B, Key=k, Body=body, **kw)


def get(k, **kw):
    return s3.get_object(Bucket=B, Key=k, **kw)["Body"].read()


def load(k, default):
    """A JSON object and its ETag, or `default` and none."""
    try:
        r = s3.get_object(Bucket=B, Key=k)
        return json.loads(r["Body"].read()), r["ETag"]
    except s3.exceptions.NoSuchKey:
        return default, None


def on(etag):
    return {"IfMatch": etag} if etag else {"IfNoneMatch": "*"}


def many(f, items, n=8):
    with ThreadPoolExecutor(n) as pool:
        return list(pool.map(f, items))


KB, MB = 1024, 1024 * 1024
BIG = b"x" * (70 * KB)

# ---------------------------------------------------------------- one key


@case
def config_read_each_time(t):
    put(t + "conf.json", {"a": 1})
    for _ in range(40):
        get(t + "conf.json")


@case
def config_watched_with_its_etag(t):
    etag = put(t + "conf.json", {"a": 1})["ETag"]
    for _ in range(40):
        try:
            get(t + "conf.json", IfNoneMatch=etag)
        except ClientError as e:
            assert e.response["ResponseMetadata"]["HTTPStatusCode"] == 304


@case
def three_lookups_read_for_every_row(t):
    for n in "abc":
        put(f"{t}dim/{n}.json", {n: 1})
    for _ in range(20):
        for n in "abc":
            get(f"{t}dim/{n}.json")


@case
def state_read_after_each_write_of_it(t):
    etag = put(t + "state.json", {"n": 0})["ETag"]
    for n in range(15):
        get(t + "state.json")
        etag = put(t + "state.json", {"n": n + 1}, IfMatch=etag)["ETag"]


@case
def exists_asked_again_and_again(t):
    put(t + "ready", b"1")
    for _ in range(40):
        s3.head_object(Bucket=B, Key=t + "ready")


@case
def every_version_of_a_key_read_once(t):
    s3.create_bucket(Bucket="versions")
    s3.put_bucket_versioning(Bucket="versions", VersioningConfiguration={"Status": "Enabled"})
    ids = [s3.put_object(Bucket="versions", Key="doc", Body=str(n).encode())["VersionId"] for n in range(15)]
    for v in ids:
        s3.get_object(Bucket="versions", Key="doc", VersionId=v)["Body"].read()


# ---------------------------------------------------------------- listing


@case
def a_folder_listed_for_every_file(t):
    for n in range(12):
        put(f"{t}in/{n}.json", {"n": n})
    for n in range(12):
        keys = [o["Key"] for o in s3.list_objects_v2(Bucket=B, Prefix=t + "in/")["Contents"]]
        assert f"{t}in/{n}.json" in keys


@case
def a_folder_listed_after_each_write_in_it(t):
    for n in range(12):
        put(f"{t}in/{n}.json", {"n": n})
        s3.list_objects_v2(Bucket=B, Prefix=t + "in/")


@case
def partitions_found_by_listing_each(t):
    many(lambda n: put(f"{t}tab/day={n:02}/p.bin", BIG), range(40))
    for n in range(40):
        s3.list_objects_v2(Bucket=B, Prefix=f"{t}tab/day={n:02}/")


@case
def one_listing_read_page_by_page(t):
    many(lambda n: put(f"{t}in/{n:03}", b"x"), range(40))
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=B, Prefix=t + "in/", PaginationConfig={"PageSize": 5})
    assert sum(p["KeyCount"] for p in pages) == 40


@case
def a_folder_listed_two_names_a_page(t):
    many(lambda n: put(f"{t}in/{n:03}", b"x"), range(160))
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=B, Prefix=t + "in/", PaginationConfig={"PageSize": 2})
    assert sum(p["KeyCount"] for p in pages) == 160


@case
def the_first_names_of_a_folder(t):
    # one of each folder is what it wants: a small page is right
    many(lambda n: put(f"{t}in/{n % 40:02}/{n}", b"x"), range(160))
    for n in range(40):
        assert s3.list_objects_v2(Bucket=B, Prefix=f"{t}in/{n:02}/", MaxKeys=1)["KeyCount"] == 1


# ---------------------------------------------------------------- ranges


@case
def a_footer_read_for_every_query(t):
    put(t + "t.parquet", b"x" * (2 * MB))
    for _ in range(40):
        get(t + "t.parquet", Range="bytes=-4096")


@case
def the_footer_of_each_file_read_once(t):
    many(lambda n: put(f"{t}f/{n:02}.parquet", b"x" * MB), range(30))
    many(lambda n: get(f"{t}f/{n:02}.parquet", Range="bytes=-4096"), range(30))


@case
def neighbouring_ranges_one_request_each(t):
    put(t + "col.bin", b"x" * (8 * MB))
    for n in range(40):
        get(t + "col.bin", Range=f"bytes={n * 64 * KB}-{(n + 1) * 64 * KB - 1}")


@case
def a_large_object_downloaded_in_parts(t):
    put(t + "big.bin", b"x" * (32 * MB))
    many(lambda n: get(t + "big.bin", Range=f"bytes={n * 4 * MB}-{(n + 1) * 4 * MB - 1}"), range(8))


@case
def files_read_whole_for_a_part_of_them(t):
    many(lambda n: put(f"{t}f/{n}.parquet", b"x" * (12 * MB)), range(3), 3)
    for n in range(3):
        get(f"{t}f/{n}.parquet", Range="bytes=-65536")
        get(f"{t}f/{n}.parquet", Range="bytes=0-1048575")
    for n in range(3):
        get(f"{t}f/{n}.parquet")


# ---------------------------------------------------------------- HEAD


@case
def a_head_before_every_get(t):
    many(lambda n: put(f"{t}in/{n}.json", {"n": n}), range(20))
    for n in range(20):
        s3.head_object(Bucket=B, Key=f"{t}in/{n}.json")
        get(f"{t}in/{n}.json")


@case
def sizes_asked_and_a_few_read(t):
    many(lambda n: put(f"{t}in/{n}.json", {"n": n}), range(40))
    for n in range(40):
        s3.head_object(Bucket=B, Key=f"{t}in/{n}.json")
        if n % 10 == 0:
            get(f"{t}in/{n}.json")


@case
def a_size_asked_then_the_object_in_ranges(t):
    many(lambda n: put(f"{t}in/{n}.bin", b"x" * (4 * MB)), range(5), 5)
    for n in range(5):
        size = s3.head_object(Bucket=B, Key=f"{t}in/{n}.bin")["ContentLength"]
        half = size // 2
        many(lambda r: get(f"{t}in/{n}.bin", Range=r), [f"bytes=0-{half - 1}", f"bytes={half}-{size - 1}"])


# ---------------------------------------------------------------- small objects


@case
def one_object_a_record(t):
    for n in range(120):
        put(f"{t}events/{n:04}.json", {"n": n, "text": "x" * 200})


@case
def records_in_one_file(t):
    rows = b"\n".join(json.dumps({"n": n, "text": "x" * 200}).encode() for n in range(120))
    put(t + "events.jsonl", rows)


@case
def thousands_of_small_files_read_one_by_one(t):
    many(lambda n: put(f"{t}in/{n:04}.json", {"n": n}), range(600), 16)
    many(lambda n: get(f"{t}in/{n:04}.json"), range(600), 16)


@case
def a_multipart_upload_for_a_small_file(t):
    for n in range(5):
        k = f"{t}out/{n}.bin"
        u = s3.create_multipart_upload(Bucket=B, Key=k)["UploadId"]
        p = s3.upload_part(Bucket=B, Key=k, UploadId=u, PartNumber=1, Body=b"x" * 1000)
        s3.complete_multipart_upload(Bucket=B, Key=k, UploadId=u, MultipartUpload={"Parts": [{"PartNumber": 1, "ETag": p["ETag"]}]})


@case
def a_large_file_in_parts(t):
    k = t + "out/big.bin"
    u = s3.create_multipart_upload(Bucket=B, Key=k)["UploadId"]
    parts = many(
        lambda n: {"PartNumber": n, "ETag": s3.upload_part(Bucket=B, Key=k, UploadId=u, PartNumber=n, Body=b"x" * (5 * MB))["ETag"]},
        [1, 2, 3, 4],
    )
    s3.complete_multipart_upload(Bucket=B, Key=k, UploadId=u, MultipartUpload={"Parts": parts})


# ---------------------------------------------------------------- deletes


@case
def deletes_one_at_a_time(t):
    many(lambda n: put(f"{t}tmp/{n}", BIG), range(40))
    for n in range(40):
        s3.delete_object(Bucket=B, Key=f"{t}tmp/{n}")


@case
def deletes_in_one_request(t):
    many(lambda n: put(f"{t}tmp/{n}", BIG), range(40))
    s3.delete_objects(Bucket=B, Delete={"Objects": [{"Key": f"{t}tmp/{n}"} for n in range(40)]})


@case
def locks_let_go_on_a_condition(t):
    for n in range(25):
        etag = put(f"{t}lock/{n}", b"me", IfNoneMatch="*")["ETag"]
        s3.delete_object(Bucket=B, Key=f"{t}lock/{n}", IfMatch=etag)


# ---------------------------------------------------------------- writes back


@case
def a_counter_written_back_blind(t):
    for n in range(6):
        v, _ = load(t + "count.json", 0)
        put(t + "count.json", v + 1)


@case
def a_counter_written_back_on_its_etag(t):
    for n in range(6):
        v, etag = load(t + "count.json", 0)
        put(t + "count.json", v + 1, **on(etag))


@case
def two_workers_lose_an_update(t):
    put(t + "count.json", 0)
    read = many(lambda _: load(t + "count.json", 0)[0], range(2), 2)
    for v in read:
        put(t + "count.json", v + 1)


# ---------------------------------------------------------------- waiting


@case
def a_manifest_added_to_by_five_on_its_etag(t):
    k = f"{t}manifest.json"
    put(k, [])

    def writer(w):
        for n in range(5):
            while True:
                names, etag = load(k, [])
                try:
                    put(k, [*names, f"{w}-{n}"], **on(etag))
                    break
                except ClientError as e:
                    if e.response["ResponseMetadata"]["HTTPStatusCode"] != 412:
                        raise
                time.sleep(0.01 * (w + 1))

    many(writer, range(5), 5)
    assert len(load(k, [])[0]) == 25


@case
def a_result_polled_every_moment(t):
    for n in range(60):
        if n == 50:
            put(t + "done", b"1")
        try:
            get(t + "done")
            break
        except s3.exceptions.NoSuchKey:
            time.sleep(0.02)


@case
def a_result_looked_for_twice(t):
    for n in range(2):
        try:
            get(t + "done")
        except s3.exceptions.NoSuchKey:
            put(t + "done", b"1")


# ---------------------------------------------------------------- uploads


@case
def an_upload_never_finished(t):
    k = t + "out/half.bin"
    u = s3.create_multipart_upload(Bucket=B, Key=k)["UploadId"]
    s3.upload_part(Bucket=B, Key=k, UploadId=u, PartNumber=1, Body=b"x" * (5 * MB))


@case
def an_upload_given_up(t):
    k = t + "out/half.bin"
    u = s3.create_multipart_upload(Bucket=B, Key=k)["UploadId"]
    s3.upload_part(Bucket=B, Key=k, UploadId=u, PartNumber=1, Body=b"x" * (5 * MB))
    s3.abort_multipart_upload(Bucket=B, Key=k, UploadId=u)


# ---------------------------------------------------------------- bytes


@case
def files_copied_through_the_program(t):
    many(lambda n: put(f"{t}in/{n}", bytes([n]) * 2 * MB), range(12))
    many(lambda n: put(f"{t}done/{n}", get(f"{t}in/{n}")), range(12))


@case
def files_changed_on_their_way(t):
    many(lambda n: put(f"{t}in/{n}", bytes([n]) * 2 * MB), range(12))
    many(lambda n: put(f"{t}done/{n}", get(f"{t}in/{n}")[::-1] + b"."), range(12))


@case
def files_opened_for_their_size(t):
    many(lambda n: put(f"{t}in/{n}", b"x" * 12 * MB), range(12))
    assert sum(s3.get_object(Bucket=B, Key=f"{t}in/{n}")["ContentLength"] for n in range(12)) == 144 * MB


@case
def files_read_to_their_end(t):
    many(lambda n: put(f"{t}in/{n}", b"x" * 4 * MB), range(12))
    assert sum(len(get(f"{t}in/{n}")) for n in range(12)) == 48 * MB


@case
def a_state_written_again_as_it_was(t):
    for _ in range(8):
        many(lambda n: put(f"{t}state/{n}", bytes([n]) * 300 * KB), range(10))


@case
def a_state_written_as_it_changes(t):
    for r in range(8):
        many(lambda n: put(f"{t}state/{n}", bytes([n, r]) * 150 * KB), range(10))


# ---------------------------------------------------------------- at once


@case
def uploads_one_after_another(t):
    # (three times what a quick machine needs to wait the tenth of a second it is told of)
    for n in range(750):
        put(f"{t}out/{n:03}.bin", BIG)


@case
def uploads_eight_at_once(t):
    many(lambda n: put(f"{t}out/{n:03}.bin", BIG), range(250))


@case
def a_client_made_for_each_request(t):
    session = boto3.session.Session()
    for n in range(40):
        put(f"{t}out/{n}.bin", BIG, session.client("s3"))


# ---------------------------------------------------------------- tables


def delta(t, commit):
    log = {"metaData": {"id": "t"}}
    put(t + "tab/_delta_log/00000000000000000000.json", log, IfNoneMatch="*")
    parts = [f"part-0000{n}-{uuid.uuid4()}-c000.snappy.parquet" for n in range(4)]
    many(lambda p: put(t + "tab/" + p, BIG), parts)
    if commit:
        body = "\n".join(json.dumps({"add": {"path": p}}) for p in parts).encode()
        put(t + "tab/_delta_log/00000000000000000001.json", body, IfNoneMatch="*")


@case
def table_files_never_committed(t):
    delta(t, False)


@case
def table_files_committed(t):
    delta(t, True)


# ---------------------------------------------------------------- right, and close to a mistake


@case
def a_heartbeat_written_over_itself(t):
    for n in range(80):
        put(t + "worker-1/alive.json", {"beat": n})


@case
def each_object_names_the_next(t):
    many(lambda n: put(f"{t}chain/{n:03}", {"next": f"{t}chain/{n + 1:03}", "pad": "x" * MB}), range(250))
    k = f"{t}chain/000"
    for _ in range(249):
        k = json.loads(get(k))["next"]


@case
def as_many_uploads_at_once_as_there_are(t):
    c = boto3.client("s3", config=Config(max_pool_connections=24))
    many(lambda n: put(f"{t}out/{n}.bin", BIG, c), range(24), 24)


@case
def columns_far_apart_in_one_file(t):
    put(t + "t.parquet", b"x" * (48 * MB))
    many(lambda n: get(t + "t.parquet", Range=f"bytes={n * 4 * MB}-{n * 4 * MB + 64 * KB - 1}"), range(12))


@case
def a_large_object_streamed_in_chunks(t):
    put(t + "big.bin", b"x" * (32 * MB))
    for n in range(16):
        get(t + "big.bin", Range=f"bytes={n * 2 * MB}-{(n + 1) * 2 * MB - 1}")


@case
def each_input_read_twice(t):
    many(lambda n: put(f"{t}in/{n}.bin", BIG), range(20))
    for _ in range(2):
        many(lambda n: get(f"{t}in/{n}.bin"), range(20))


@case
def names_looked_for_and_then_made(t):
    for n in range(20):
        try:
            s3.head_object(Bucket=B, Key=f"{t}out/{n}.bin")
        except ClientError:
            put(f"{t}out/{n}.bin", BIG)


@case
def one_file_in_one_out(t):
    many(lambda n: put(f"{t}in/{n}.bin", BIG), range(30))
    many(lambda n: put(f"{t}out/{n}.bin", get(f"{t}in/{n}.bin")), range(30))


@case
def a_folder_listed_until_it_has_its_file(t):
    for n in range(12):
        r = s3.list_objects_v2(Bucket=B, Prefix=t + "in/")
        if n == 10:
            put(t + "in/done", b"1")
        if r["KeyCount"]:
            break


@case
def one_config_read_by_every_worker(t):
    put(t + "conf.json", {"a": 1})
    many(lambda n: (get(t + "conf.json"), put(f"{t}out/{n}.bin", BIG)), range(40), 8)


# ================================================================ the data
# A job of four rows. What it should leave is what one run of it leaves.

ROWS = [1, 2, 3, 4]


@case
def job_keeps_a_total_and_a_state_apart(t):
    done, _ = load(t + "state.json", [])
    for n in ROWS:
        if n in done:
            continue
        put(f"{t}out/{n}.json", {"n": n})
        total, _ = load(t + "total.json", 0)
        put(t + "total.json", total + n)
        done.append(n)
        put(t + "state.json", done)


@case
def job_keeps_the_total_with_what_it_counts(t):
    for n in ROWS:
        put(f"{t}out/{n}.json", {"n": n})
        while True:
            state, etag = load(t + "state.json", {"done": [], "total": 0})
            if n in state["done"]:
                break
            state = {"done": sorted(state["done"] + [n]), "total": state["total"] + n}
            try:
                put(t + "state.json", state, **on(etag))
                break
            except ClientError as e:
                assert e.response["Error"]["Code"] in ("PreconditionFailed", "ConditionalRequestConflict"), e


@case
def job_marks_a_row_done_before_it_is(t):
    for n in ROWS:
        try:
            put(f"{t}done/{n}", b"", IfNoneMatch="*")
        except ClientError:
            continue
        put(f"{t}out/{n}.json", {"n": n})


@case
def job_marks_a_row_done_once_it_is(t):
    for n in ROWS:
        put(f"{t}out/{n}.json", {"n": n})
        put(f"{t}done/{n}", b"")


@case
def job_names_its_outputs_by_chance(t):
    for n in ROWS:
        put(f"{t}out/part-{uuid.uuid4()}.json", {"n": n})


@case
def job_names_its_outputs_by_chance_and_a_manifest(t):
    keys = [f"{t}out/part-{uuid.uuid4()}.json" for _ in ROWS]
    for k, n in zip(keys, ROWS):
        put(k, {"n": n})
    put(t + "manifest.json", {"files": keys})


@case
def job_names_its_outputs_by_their_input(t):
    for n in ROWS:
        put(f"{t}out/part-{n}.json", {"n": n, "square": n * n})


@case
def job_appends_to_one_object(t):
    for n in ROWS:
        try:
            old = get(t + "log.txt")
        except s3.exceptions.NoSuchKey:
            old = b""
        put(t + "log.txt", old + f"row {n}\n".encode())


@case
def job_adds_on_a_condition_and_again(t):
    for n in ROWS:
        while True:
            v, etag = load(t + "sum.json", 0)
            try:
                put(t + "sum.json", v + n, **on(etag))
                break
            except ClientError:
                continue


@case
def job_writes_when_it_ran(t):
    for n in ROWS:
        put(f"{t}out/{n}.json", {"n": n})
    put(t + "report.json", {"at": time.time(), "took": time.perf_counter()})


@case
def job_holds_a_lock_for_ever(t):
    try:
        put(t + "lock", b"", IfNoneMatch="*")
    except ClientError:
        print("another run has it")
        return
    for n in ROWS:
        put(f"{t}out/{n}.json", {"n": n})
    s3.delete_object(Bucket=B, Key=t + "lock")


@case
def job_writes_then_renames(t):
    for n in ROWS:
        put(f"{t}tmp/{n}.json", {"n": n})
        s3.copy_object(Bucket=B, Key=f"{t}out/{n}.json", CopySource={"Bucket": B, "Key": f"{t}tmp/{n}.json"})
        s3.delete_object(Bucket=B, Key=f"{t}tmp/{n}.json")


@case
def job_fails_on_the_input_it_moved(t):
    body = s3.get_object(Bucket=B, Key="README.md")["Body"].read()
    put(t + "archive/README.md", body)
    s3.delete_object(Bucket=B, Key="README.md")


@case
def job_writes_its_rows_at_once(t):
    many(lambda n: put(f"{t}out/{n}.json", {"n": n}), ROWS, 4)
    put(t + "_SUCCESS", b"")


@case
def job_uploads_in_parts(t):
    k = t + "out/big.bin"
    u = s3.create_multipart_upload(Bucket=B, Key=k)["UploadId"]
    parts = [{"PartNumber": n, "ETag": s3.upload_part(Bucket=B, Key=k, UploadId=u, PartNumber=n, Body=bytes([n]) * (5 * MB))["ETag"]} for n in (1, 2)]
    s3.complete_multipart_upload(Bucket=B, Key=k, UploadId=u, MultipartUpload={"Parts": parts})


# ================================================================ under faults

once = Config(retries={"total_max_attempts": 1})


@case
def errors_swallowed(t):
    c = boto3.client("s3", config=once)
    for n in ROWS:
        try:
            put(f"{t}out/{n}.json", {"n": n}, c)
        except ClientError as e:
            print("skipped", n, e)


@case
def errors_left_to_the_sdk(t):
    for n in ROWS:
        put(f"{t}out/{n}.json", {"n": n})


@case
def errors_retried_by_hand(t):
    c = boto3.client("s3", config=once)
    for n in ROWS:
        for wait in (0.05, 0.1, 0.2, 0):
            try:
                put(f"{t}out/{n}.json", {"n": n}, c)
                break
            except ClientError:
                if not wait:
                    raise
                time.sleep(wait)


@case
def errors_end_the_program(t):
    c = boto3.client("s3", config=once)
    for n in ROWS:
        put(f"{t}out/{n}.json", {"n": n}, c)


@case
def an_optional_read_given_up(t):
    c = boto3.client("s3", config=once)
    put(t + "hints.json", {"a": 1})
    try:
        c.get_object(Bucket=B, Key=t + "hints.json")["Body"].read()
    except ClientError:
        print("no hints")
    put(t + "out.json", {"n": 1})


@case
def half_a_download_kept(t):
    put(t + "in.bin", BIG)
    body = s3.get_object(Bucket=B, Key=t + "in.bin")["Body"]
    got = b""
    try:
        for chunk in body.iter_chunks(4096):
            got += chunk
    except Exception as e:  # noqa: BLE001
        print("the download ended early", e)
    put(t + "out.bin", got)


@case
def half_a_download_read_again(t):
    put(t + "in.bin", BIG)
    for _ in range(3):
        try:
            put(t + "out.bin", get(t + "in.bin"))
            return
        except Exception as e:  # noqa: BLE001
            print("again", e)
    sys.exit(1)


@case
def a_lost_race_ignored(t):
    put(t + "tab/_delta_log/00000000000000000000.json", {"v": 0}, IfNoneMatch="*")
    try:
        put(t + "tab/_delta_log/00000000000000000001.json", {"v": 1}, IfNoneMatch="*")
    except ClientError as e:
        print("someone else committed", e)


@case
def a_lost_race_run_again(t):
    for v in (0, 1):
        for _ in range(5):
            try:
                put(f"{t}tab/_delta_log/{v:020}.json", {"v": v}, IfNoneMatch="*")
                break
            except ClientError:
                s3.list_objects_v2(Bucket=B, Prefix=t + "tab/_delta_log/")


# ---------------------------------------------------------------- what is left


def parts_of(t, n=40, size=30 * KB):
    keys = [f"{t}day=1/{i:03}.jsonl" for i in range(n)]
    many(lambda k: put(k, b"r" * size), keys)
    return keys


@case
def small_files_deleted_then_merged(t):
    keys = parts_of(t)
    merged = b"".join(many(get, keys))
    s3.delete_objects(Bucket=B, Delete={"Objects": [{"Key": k} for k in keys]})
    put(f"{t}day=1/merged.jsonl", merged)


@case
def small_files_merged_then_deleted(t):
    keys = parts_of(t)
    merged = b"".join(many(get, keys))
    put(f"{t}day=1/merged.jsonl", merged)
    s3.delete_objects(Bucket=B, Delete={"Objects": [{"Key": k} for k in keys]})


@case
def a_marker_while_the_parts_are_on_their_way(t):
    with ThreadPoolExecutor(4) as pool:
        parts = [pool.submit(put, f"{t}out/part-{i:03}.bin", BIG) for i in range(24)]
        put(f"{t}out/_SUCCESS", b"")
        for p in parts:
            p.result()


@case
def a_marker_once_every_part_is_there(t):
    many(lambda i: put(f"{t}out/part-{i:03}.bin", BIG), range(24), 4)
    put(f"{t}out/_SUCCESS", b"")


def replaced_while_read(t, held):
    k, size, chunk = f"{t}prices.bin", 4 * MB, MB
    put(k, b"0" * size)
    for n in (1, 2):
        etag = s3.head_object(Bucket=B, Key=k)["ETag"]
        on_it = {"IfMatch": etag} if held else {}
        try:
            for at in range(0, size, chunk):
                if at == size // 2:
                    put(k, str(n).encode() * size)  # its publisher, meanwhile
                get(k, Range=f"bytes={at}-{at + chunk - 1}", **on_it)
        except ClientError as e:
            if e.response["ResponseMetadata"]["HTTPStatusCode"] != 412:
                raise


@case
def an_object_replaced_between_its_ranges(t):
    replaced_while_read(t, False)


@case
def ranges_held_to_the_version_first_seen(t):
    replaced_while_read(t, True)


def jobs(t):
    many(lambda k: put(k, b"x" * 2000), [f"{t}job-{j}/{i:02}" for j in (1, 2, 10, 11) for i in range(12)])


def cleaned(prefix):
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=B, Prefix=prefix)
    keys = [{"Key": o["Key"]} for page in pages for o in page.get("Contents", [])]
    s3.delete_objects(Bucket=B, Delete={"Objects": keys})


@case
def a_job_cleaned_by_a_prefix_with_no_slash(t):
    jobs(t)
    cleaned(f"{t}job-1")


@case
def a_job_cleaned_by_its_folder(t):
    jobs(t)
    cleaned(f"{t}job-1/")


def receipts(t):
    many(lambda i: put(f"{t}in/{i:04}", b"x" * 300), range(1100), 16)


@case
def the_first_page_taken_for_all(t):
    receipts(t)
    keys = [o["Key"] for o in s3.list_objects_v2(Bucket=B, Prefix=f"{t}in/")["Contents"]]
    many(get, keys[:300], 16)


@case
def every_page_gone_through(t):
    receipts(t)
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=B, Prefix=f"{t}in/")
    keys = [o["Key"] for page in pages for o in page["Contents"]]
    many(get, keys[-300:], 16)


def audited(t, **kw):
    many(lambda i: put(f"{t}in/{i:03}", BIG, **kw), range(60))
    keys = [o["Key"] for o in s3.list_objects_v2(Bucket=B, Prefix=f"{t}in/")["Contents"]]
    return many(lambda k: s3.head_object(Bucket=B, Key=k), keys)


@case
def the_size_of_each_key_listed_asked_again(t):
    print(sum(h["ContentLength"] for h in audited(t)))


@case
def the_owner_of_each_key_listed(t):
    print({h["Metadata"]["owner"] for h in audited(t, Metadata={"owner": "a"})})


@case
def a_log_written_whole_for_each_line(t):
    log = b""
    for _ in range(40):
        log += b"l" * 20 * KB
        put(f"{t}run.log", log)


@case
def a_log_in_pieces(t):
    for i in range(40):
        put(f"{t}run/{i:04}.log", b"l" * 70 * KB)


def of_its_own(k, n=0):
    return f"{k}{n}".encode() + BIG


def arrives(t, sites, hours):
    many(lambda at: put(f"{t}in/{at[1]:02}-{at[0]}.csv", of_its_own(at)), [(s, h) for s in sites for h in hours])


def polled(t, new):
    """A tick at a time: two sites on time, one an hour late."""
    for h in range(8, 14):
        arrives(t, ("ams", "lon"), [h])
        arrives(t, ("dub",), [h - 1])
        many(get, new())


@case
def files_that_come_late_behind_the_last_key_seen(t):
    seen = [f"{t}in/"]

    def new():
        page = s3.list_objects_v2(Bucket=B, Prefix=f"{t}in/", StartAfter=seen[0])
        keys = [o["Key"] for o in page.get("Contents", [])]
        seen[0] = max(keys, default=seen[0])
        return keys

    polled(t, new)


@case
def files_that_come_late_told_by_what_was_done(t):
    done = set()

    def new():
        page = s3.list_objects_v2(Bucket=B, Prefix=f"{t}in/")
        keys = [o["Key"] for o in page.get("Contents", []) if o["Key"] not in done]
        done.update(keys)
        return keys

    polled(t, new)


def built_twice(t, clean):
    def build(n):
        keys = [f"{t}day=1/part-{i:04}.bin" for i in range(n)]
        many(lambda k: put(k, of_its_own(k, n)), keys)
        return keys

    before, now = build(24), build(15)
    if clean:
        left = [k for k in before if k not in now]
        s3.delete_objects(Bucket=B, Delete={"Objects": [{"Key": k} for k in left]})
    page = s3.list_objects_v2(Bucket=B, Prefix=f"{t}day=1/")
    many(get, [o["Key"] for o in page["Contents"]])


@case
def a_shorter_build_over_a_longer_one(t):
    built_twice(t, False)


@case
def a_shorter_build_and_the_rest_deleted(t):
    built_twice(t, True)


def site(t, **again):
    keys = [f"{t}site/{i:02}.css" for i in range(12)]
    many(lambda k: put(k, BIG, ContentType="text/css", ContentEncoding="gzip"), keys)
    copy = {"MetadataDirective": "REPLACE", "CacheControl": "max-age=60", **again}
    many(lambda k: s3.copy_object(Bucket=B, Key=k, CopySource={"Bucket": B, "Key": k}, **copy), keys)


@case
def a_cache_time_that_drops_the_type(t):
    site(t)


@case
def a_cache_time_and_all_it_had(t):
    site(t, ContentType="text/css", ContentEncoding="gzip")


def partials(t, bytes, **kw):
    keys = [f"{t}tmp/{i:02}.bin" for i in range(20)]
    many(lambda k: put(k, b"p" * bytes, **kw), keys)
    put(f"{t}all.bin", b"".join(many(get, keys)))
    s3.delete_objects(Bucket=B, Delete={"Objects": [{"Key": k} for k in keys]})


@case
def a_jobs_scratch_in_a_cold_class(t):
    partials(t, 200, StorageClass="STANDARD_IA")


@case
def a_jobs_scratch_in_standard(t):
    partials(t, 200)


@case
def a_chunk_filled_a_step_at_a_time(t):
    k = f"{t}a.zarr/c/0"
    put(k, b"0" * 24 * 32 * KB)
    for step in range(24):
        chunk = bytearray(get(k))
        chunk[step * 32 * KB : (step + 1) * 32 * KB] = b"1" * 32 * KB
        put(k, bytes(chunk))


@case
def a_chunk_filled_and_then_written(t):
    chunk = b"".join(b"1" * 32 * KB for _ in range(24))
    put(f"{t}a.zarr/c/0", chunk)


# ---------------------------------------------------------------- what passes unseen (48.0)


def logged(t, name):
    def one(n):
        for i in range(12):
            put(f"{t}log/{name()}.json", {"writer": n, "line": i})
            time.sleep(0.05)

    many(one, range(3), 3)


@case
def a_log_named_by_the_second(t):
    logged(t, lambda: time.strftime("%Y%m%dT%H%M%S", time.gmtime()))


@case
def a_log_named_by_the_second_and_by_chance(t):
    logged(t, lambda: time.strftime("%Y%m%dT%H%M%S", time.gmtime()) + "-" + uuid.uuid4().hex)


def newest(t, by):
    for n in range(1, 13):
        put(f"{t}releases/v{n}.json", {"version": n})
        keys = [o["Key"] for o in s3.list_objects_v2(Bucket=B, Prefix=f"{t}releases/")["Contents"]]
        get(max(keys, key=by))


@case
def the_newest_by_its_name(t):
    newest(t, str)


@case
def the_newest_by_its_number(t):
    newest(t, lambda k: int(k.rsplit("/v", 1)[1].removesuffix(".json")))


def claimed(t, **held):
    gate = Barrier(2)

    def worker(n):
        for i in range(6):
            k = f"{t}claims/{i}.json"
            gate.wait()
            try:
                s3.head_object(Bucket=B, Key=k)
                missing = False
            except ClientError:
                missing = True
            gate.wait()
            if missing:
                try:
                    put(k, {"by": n}, **held)
                except ClientError as e:
                    if e.response["ResponseMetadata"]["HTTPStatusCode"] != 412:
                        raise

    many(worker, range(2), 2)


@case
def a_claim_looked_for_and_then_written(t):
    claimed(t)


@case
def a_claim_made_on_the_condition_it_is_not_there(t):
    claimed(t, IfNoneMatch="*")


def watched(t, taken_first):
    since, done = datetime.fromtimestamp(0, UTC), set()
    n = 0
    for _ in range(4):
        now = datetime.now(UTC)
        page = s3.list_objects_v2(Bucket=B, Prefix=f"{t}inbox/")
        for o in page.get("Contents", []):
            if o["LastModified"] > since and o["Key"] not in done:
                get(o["Key"])
                done.add(o["Key"])
        # what others send while this round is at work
        for _ in range(3):
            put(f"{t}inbox/{uuid.uuid4()}.json", {"n": (n := n + 1)})
        time.sleep(1.1)
        # (S3 says a time to the second: a little before the round began, and what it sees twice it reads once)
        since = now - timedelta(seconds=2) if taken_first else datetime.now(UTC)
        time.sleep(1.1)
        for _ in range(3):
            put(f"{t}inbox/{uuid.uuid4()}.json", {"n": (n := n + 1)})


@case
def files_since_the_last_round_ended(t):
    watched(t, False)


@case
def files_since_the_last_round_began(t):
    watched(t, True)


def moved(t, first):
    keys = [f"{t}inbox/{n}.json" for n in range(8)]
    for n, k in enumerate(keys):
        put(k, {"n": n})
    for k in keys:
        done = k.replace("/inbox/", "/done/")

        def move():
            s3.copy_object(Bucket=B, Key=done, CopySource={"Bucket": B, "Key": k})
            s3.delete_object(Bucket=B, Key=k)

        if first:
            move()
        put(k.replace("/inbox/", "/out/"), {"square": json.loads(get(done if first else k))["n"] ** 2})
        if not first:
            move()


@case
def an_input_moved_to_done_before_it_is_read(t):
    moved(t, True)


@case
def an_input_moved_to_done_once_it_is_dealt_with(t):
    moved(t, False)


@case
def a_client_made_for_each_upload_alone(t):
    for n in range(60):
        put(f"{t}in/{n}.bin", BIG)
    for n in range(24):
        put(f"{t}out/{n}.bin", BIG, boto3.client("s3"))


def forgotten(t, looked_at):
    keys = [f"{t}people/p-1041/{n}.json" for n in range(6)]
    for n, k in enumerate(keys):
        put(k, {"n": n})
    r = s3.delete_objects(Bucket=B, Delete={"Objects": [{"Key": k} for k in keys]})
    if looked_at and r.get("Errors"):
        raise SystemExit(f"not deleted: {r['Errors']}")
    put(t + "receipts/p-1041.json", {"forgotten": len(keys)})


@case
def a_batch_of_deletes_taken_at_its_status(t):
    forgotten(t, False)


@case
def a_batch_of_deletes_and_its_errors_read(t):
    forgotten(t, True)


@case
def scratch_left_where_its_delete_was_refused(t):
    keys = [f"{t}tmp/{n}.json" for n in range(6)]
    for n, k in enumerate(keys):
        put(k, {"n": n})
    put(t + "sum.json", {"sum": sum(json.loads(get(k))["n"] for k in keys)})
    s3.delete_objects(Bucket=B, Delete={"Objects": [{"Key": k} for k in keys]})


def totals(t, missing):
    for day in range(3):
        try:
            state = json.loads(get(t + "totals.json"))
        except missing:
            state = {}
        state[str(day)] = day * 10
        put(t + "totals.json", state)


@case
def any_error_taken_for_nothing_there_yet(t):
    totals(t, ClientError)


@case
def a_missing_key_alone_taken_for_nothing_there_yet(t):
    totals(t, s3.exceptions.NoSuchKey)


# ---------------------------------------------------------------- what a request says wrong (48.0)


def cut(t, last):
    size, piece = 8 * MB, MB
    put(t + "big.bin", b"b" * size)
    many(lambda at: get(t + "big.bin", Range=f"bytes={at}-{min(at + piece, size) - last}"), range(0, size, piece), 4)


@case
def ranges_that_end_where_the_next_begins(t):
    cut(t, 0)


@case
def ranges_that_end_a_byte_before_the_next(t):
    cut(t, 1)


def edited(t, looks_again):
    k = t + "team.json"
    put(k, [])

    def save(members, etag):
        if looks_again:
            etag = s3.head_object(Bucket=B, Key=k)["ETag"]
        put(k, members, IfMatch=etag)

    def member(n):
        for _ in range(40):
            members, etag = load(k, [])
            time.sleep(0.03 + 0.01 * n)
            try:
                return save([*members, n], etag)
            except ClientError as e:
                if e.response["ResponseMetadata"]["HTTPStatusCode"] != 412:
                    raise

    many(member, range(8), 8)


@case
def an_edit_held_to_a_look_just_before_it_is_saved(t):
    edited(t, True)


@case
def an_edit_held_to_the_version_it_was_made_from(t):
    edited(t, False)


def inbox(t, held):
    names = ["alder", "birch", "cedar", "maple", "olive"]
    for n in names:
        put(f"{t}inbox/{n}.csv", {"of": n, "issue": 1})
    for n in names:
        k = f"{t}inbox/{n}.csv"
        r = s3.get_object(Bucket=B, Key=k)
        price = json.loads(r["Body"].read())
        if n in ("birch", "maple"):
            put(k, {"of": n, "issue": 2})  # its supplier, meanwhile
        put(f"{t}shop/{n}.json", {"price of": price["of"]})
        try:
            s3.delete_object(Bucket=B, Key=k, **({"IfMatch": r["ETag"]} if held else {}))
        except ClientError as e:
            if e.response["ResponseMetadata"]["HTTPStatusCode"] != 412:
                raise


@case
def an_inbox_emptied_by_name(t):
    inbox(t, False)


@case
def an_inbox_emptied_of_what_was_read(t):
    inbox(t, True)


def published(t, typed):
    kinds = {"html": "text/html", "css": "text/css", "js": "text/javascript"}
    for name in ["index.html", "about.html", "site.css", "app.js"]:
        kind = {"ContentType": kinds[name.rsplit(".", 1)[1]]} if typed else {}
        put(f"{t}www/{name}", BIG, **kind)


@case
def a_site_sent_with_no_types(t):
    published(t, False)


@case
def a_site_sent_with_its_types(t):
    published(t, True)


def aired(t, playlist):
    year = "public, max-age=31536000, immutable"
    for n in range(8):
        put(f"{t}live/seg-{n:04}.ts", BIG, CacheControl=year)
        put(f"{t}live/index.m3u8", {"last": n}, CacheControl=playlist or year)


@case
def a_playlist_kept_in_caches_for_a_year(t):
    aired(t, None)


@case
def a_playlist_asked_for_anew_each_time(t):
    aired(t, "no-cache")


def filed(t, together):
    def one(n):
        k = f"{t}invoices/{n}.pdf"
        put(k, BIG, **({"Tagging": "keep-years=10"} if together else {}))
        if not together:
            s3.put_object_tagging(Bucket=B, Key=k, Tagging={"TagSet": [{"Key": "keep-years", "Value": "10"}]})

    many(one, range(40))


@case
def tags_sent_after_each_object(t):
    filed(t, False)


@case
def tags_sent_with_each_object(t):
    filed(t, True)


def ticked(t, again):
    newest, done, n = datetime.fromtimestamp(0, UTC), set(), 0
    for _ in range(4):
        # what others send, a file every tenth of a second or so
        for _ in range(9):
            put(f"{t}rides/{uuid.uuid4()}.json", {"n": (n := n + 1)})
            time.sleep(0.12)
        page = s3.list_objects_v2(Bucket=B, Prefix=f"{t}rides/").get("Contents", [])
        new = [o for o in page if (o["LastModified"] >= newest if again else o["LastModified"] > newest)]
        for o in new:
            if o["Key"] not in done:
                get(o["Key"])
                done.add(o["Key"])
        newest = max([newest, *(o["LastModified"] for o in new)])


@case
def files_later_than_the_newest_seen(t):
    ticked(t, False)


@case
def files_of_the_newest_second_seen_looked_at_again(t):
    ticked(t, True)



def counted(t, by_count):
    """Goes on from how many names it has dealt with: one that sorts among those done moves the count past another."""
    folder, done = f"{t}orders/", []
    for r in range(5):
        for n in reversed(range(4)):
            put(f"{folder}{(n * 5 + r):03}.json", {"order": n * 5 + r})
        names = [o["Key"] for o in s3.list_objects_v2(Bucket=B, Prefix=folder).get("Contents", [])]
        new = names[len(done) :] if by_count else [k for k in names if k not in done]
        for k in new:
            get(k)
        done = names if by_count else done + new


@case
def files_told_new_by_their_count(t):
    counted(t, True)


@case
def files_told_new_by_their_names(t):
    counted(t, False)


def seen_there(t, by_listing):
    """Is each file it wrote there? By its folder's names, or by its own."""
    folder = f"{t}library/"
    many(lambda n: put(f"{folder}{n:04}.txt", {"n": n}), range(90))
    for n in range(20):
        k = f"{folder}new-{n}.txt"
        put(k, {"new": n})
        if by_listing:
            assert k in {o["Key"] for o in s3.list_objects_v2(Bucket=B, Prefix=folder).get("Contents", [])}
        else:
            s3.head_object(Bucket=B, Key=k)


@case
def a_file_looked_for_among_its_folders_names(t):
    seen_there(t, True)


@case
def a_file_looked_for_by_its_name(t):
    seen_there(t, False)


def rows_of(t, to_the_end):
    k = f"{t}prices.bin"
    put(k, bytes(range(256)) * (16 * KB))
    for n in range(30):
        start = n * 64 * KB
        get(k, Range=f"bytes={start}-" if to_the_end else f"bytes={start}-{start + 64 * KB - 1}")


@case
def a_file_read_on_to_its_end_for_each_row(t):
    rows_of(t, True)


@case
def a_file_read_a_row_at_a_time(t):
    rows_of(t, False)


# ---- what a right run rests on (49.0)


@case
def an_edit_no_other_may_make(t):
    k = f"{t}report.json"
    put(k, {"rows": []})
    rows = json.loads(get(k))["rows"]
    put(k, {"rows": [*rows, 1]})


@case
def an_edit_held_to_what_was_read(t):
    k = f"{t}report.json"
    put(k, {"rows": []})
    while True:
        r = s3.get_object(Bucket=B, Key=k)
        rows = json.loads(r["Body"].read())["rows"]
        try:
            return put(k, {"rows": [*rows, 1]}, IfMatch=r["ETag"])
        except ClientError as e:
            if e.response["ResponseMetadata"]["HTTPStatusCode"] != 412:
                raise


def in_pieces(t, held):
    k = f"{t}scan.bin"
    put(k, b"x" * (6 * MB))
    tag = {}
    for n in range(3):
        r = s3.get_object(Bucket=B, Key=k, Range=f"bytes={n * 2 * MB}-{(n + 1) * 2 * MB - 1}", **tag)
        r["Body"].read()
        if held:
            tag = {"IfMatch": r["ETag"]}


@case
def a_file_read_in_pieces(t):
    in_pieces(t, False)


@case
def a_file_read_in_pieces_of_one_version(t):
    in_pieces(t, True)


# ---- by what a run did to its data (50.0)


def numbered(t, by_count):
    """Quotes numbered in turn, one of them withdrawn, and two more."""
    folder = f"{t}quotes/"

    def store(body):
        there = [o["Key"] for o in s3.list_objects_v2(Bucket=B, Prefix=folder).get("Contents", [])]
        n = len(there) if by_count else max((int(k[-9:-5]) for k in there), default=0)
        put(f"{folder}{n + 1:04}.json", {"quote": body, "lines": "x" * 600})

    for n in range(6):
        store(n)
    s3.delete_object(Bucket=B, Key=f"{folder}0002.json")
    for n in range(2):
        store(f"late {n}")


@case
def numbers_told_by_a_count(t):
    numbered(t, True)


@case
def numbers_told_by_the_highest(t):
    numbered(t, False)


def evenings(t, own_folder):
    """Parts scored each evening and merged once they are there; on the second, the merge begins first."""

    def folder(evening):
        return f"{t}parts/{evening}/" if own_folder else f"{t}parts/"

    def score(evening):
        for n in range(6):
            put(f"{folder(evening)}{n}.json", {"evening": evening, "part": n, "scores": "x" * (600 + evening)})

    def merge(evening):
        while s3.list_objects_v2(Bucket=B, Prefix=folder(evening)).get("KeyCount", 0) < 6:
            time.sleep(0.05)
        whole = [json.loads(get(f"{folder(evening)}{n}.json")) for n in range(6)]
        put(f"{t}merged/{evening}.json", whole)

    score(1)
    merge(1)
    with ThreadPoolExecutor(1) as pool:
        merging = pool.submit(merge, 2)
        time.sleep(0.6)
        score(2)
        merging.result()


@case
def a_merge_that_waits_for_the_last_evenings_parts(t):
    evenings(t, False)


@case
def a_merge_that_waits_for_its_own_evenings_parts(t):
    evenings(t, True)


def previews(t, out):
    many(lambda n: put(f"{t}in/IMG_{n:04}.jpg", bytes([n]) * 5000), range(12))
    for _ in range(2):
        for page in s3.get_paginator("list_objects_v2").paginate(Bucket=B, Prefix=f"{t}in/"):
            for o in page.get("Contents", []):
                name = o["Key"].rsplit("/", 1)[1]
                put(f"{t}{out}preview_{name}", get(o["Key"])[:900])


@case
def previews_stored_among_the_pictures(t):
    previews(t, "in/")


@case
def previews_stored_in_a_folder_of_their_own(t):
    previews(t, "previews/")


def events(t, decode):
    """Drawings indexed by the keys of their events, which come percent-encoded."""
    keys = [f"{t}in/{street}/plan.dxf" for street in ("Elm Street 4", "Oak Lane 1", "Mill+Weir 9", "harbour")]
    for k in keys:
        put(k, b"d" * 3000)
    for k in keys:
        k = quote_plus(k, safe="/")
        try:
            put(f"{t}index/{uuid.uuid5(uuid.NAMESPACE_URL, k)}.json", {"bytes": len(get(unquote_plus(k) if decode else k))})
        except s3.exceptions.NoSuchKey:
            print(k, "was withdrawn")


@case
def keys_of_events_used_as_they_come(t):
    events(t, False)


@case
def keys_of_events_decoded(t):
    events(t, True)


def sets(t, at_once):
    """Prices published as a set and a pointer, while a shop loads the set before."""

    def publish(version):
        many(lambda n: put(f"{t}prices/{version}/{n:02}.json", {"prices": "x" * 900, "version": version}), range(20))
        put(f"{t}prices/current.json", {"set": version})

    def tidy(version):
        for n in range(20):
            s3.delete_object(Bucket=B, Key=f"{t}prices/{version}/{n:02}.json")

    def load():
        version = json.loads(get(f"{t}prices/current.json"))["set"]
        try:
            for n in range(20):
                get(f"{t}prices/{version}/{n:02}.json")
                time.sleep(0.03)
        except s3.exceptions.NoSuchKey:
            print("no new prices")

    publish(1)
    with ThreadPoolExecutor(1) as pool:
        shop = pool.submit(load)
        time.sleep(0.2)
        publish(2)
        if not at_once:
            shop.result()  # (as long as a load takes)
        tidy(1)
        shop.result()


@case
def the_set_before_deleted_at_once(t):
    sets(t, True)


@case
def the_set_before_deleted_once_out_of_use(t):
    sets(t, False)


def letters(t, whole):
    for n in range(4):
        k = f"{t}letters/{n}.txt"
        put(k, b"l" * 2000, Tagging="client=K1&retention=7y")
        tags = s3.get_object_tagging(Bucket=B, Key=k)["TagSet"] if whole else []
        s3.put_object_tagging(Bucket=B, Key=k, Tagging={"TagSet": [*tags, {"Key": "state", "Value": "sent"}]})


@case
def a_tag_set_that_takes_the_others_away(t):
    letters(t, False)


@case
def a_tag_added_to_those_there(t):
    letters(t, True)


def builds(t, by_time):
    """The newest build, once the old ones were moved to a colder class."""
    for v in ("2.8.0", "2.8.1", "2.10.0"):
        put(f"{t}builds/lift-{v}.bin", v.encode() * (60 * KB))
        time.sleep(1.1)  # (a listing's times are of a second)
    for v in ("2.8.0", "2.8.1"):
        k = f"{t}builds/lift-{v}.bin"
        s3.copy_object(Bucket=B, Key=k, CopySource={"Bucket": B, "Key": k}, StorageClass="STANDARD_IA")
    there = s3.list_objects_v2(Bucket=B, Prefix=f"{t}builds/")["Contents"]
    version = lambda o: [int(n) for n in o["Key"].rsplit("-", 1)[1].removesuffix(".bin").split(".")]  # noqa: E731
    get(max(there, key=(lambda o: o["LastModified"]) if by_time else version)["Key"])


@case
def the_newest_by_a_time_a_copy_renews(t):
    builds(t, True)


@case
def the_newest_by_its_version(t):
    builds(t, False)


def hours(t, merged):
    """Readings stored under their hour; a second batch comes for each hour."""
    for batch in range(2):
        for hour in range(3):
            k, body = f"{t}readings/{hour:02}.jsonl", b"r" * (900 + 50 * batch + hour)
            try:
                put(k, body, IfNoneMatch="*")
            except ClientError as e:
                if e.response["Error"]["Code"] != "PreconditionFailed":
                    raise
                if merged:
                    r = s3.get_object(Bucket=B, Key=k)
                    put(k, r["Body"].read() + body, IfMatch=r["ETag"])


@case
def a_second_batch_taken_for_stored(t):
    hours(t, False)


@case
def a_second_batch_put_with_the_first(t):
    hours(t, True)


def batches(t, own_names):
    """A data set's part files, a call a batch."""
    for batch, rows in enumerate((900, 700, 800)):
        for shop in "abc":
            name = f"{batch}-0" if own_names else "part-0"
            put(f"{t}sales/shop={shop}/{name}.parquet", b"PAR1" * rows)


@case
def every_batch_under_the_name_of_the_one_before(t):
    batches(t, False)


@case
def every_batch_under_a_name_of_its_own(t):
    batches(t, True)


def two_places(t, rewound):
    """One gzipped statement, stored in the archive and for the portal."""
    for flat in range(3):
        f = io.BytesIO(gzip.compress(f"rent,{flat}\n".encode() * 200))
        s3.put_object(Bucket=B, Key=f"{t}archive/{flat}.csv.gz", Body=f)
        if rewound:
            f.seek(0)
        s3.put_object(Bucket=B, Key=f"{t}portal/{flat}.csv.gz", Body=f)


@case
def a_stream_sent_twice(t):
    two_places(t, False)


@case
def a_stream_sent_twice_from_its_start(t):
    two_places(t, True)


def swept(t, by_a_new_look):
    """An inbox folded into one table while more comes in."""
    look = lambda: [o["Key"] for o in s3.list_objects_v2(Bucket=B, Prefix=f"{t}inbox/")["Contents"]]  # noqa: E731
    for n in range(8):
        put(f"{t}inbox/{n:03}.json", {"n": n})
    keys = look()
    rows = [get(k).decode() for k in keys[:4]]
    for n in range(8, 11):
        put(f"{t}inbox/{n:03}.json", {"n": n})
    rows += [get(k).decode() for k in keys[4:]]
    put(f"{t}table.jsonl", "\n".join(rows).encode())
    s3.delete_objects(Bucket=B, Delete={"Objects": [{"Key": k} for k in (look() if by_a_new_look else keys)]})


@case
def an_inbox_swept_by_a_new_look(t):
    swept(t, True)


@case
def an_inbox_swept_of_what_was_read(t):
    swept(t, False)


def follow(t, starts_again):
    """A log read on from where the last read ended; it is begun anew."""
    k, at = f"{t}router.log", 0
    for size in (4000, 9000, 1500, 3000):
        put(k, b"x" * size)
        try:
            at += len(get(k, Range=f"bytes={at}-"))
        except ClientError as e:
            if e.response["Error"]["Code"] != "InvalidRange":
                raise
            if starts_again:
                at = len(get(k, Range="bytes=0-"))


@case
def a_log_begun_anew_read_from_the_old_end(t):
    follow(t, False)


@case
def a_log_begun_anew_read_from_its_start(t):
    follow(t, True)


def stations(t, all_of_them):
    """A station clears what was left half sent, while another one sends."""

    def send(k):
        u = {"Bucket": B, "Key": k}
        u["UploadId"] = s3.create_multipart_upload(**u)["UploadId"]
        parts = []
        try:
            for n in (1, 2):
                r = s3.upload_part(**u, PartNumber=n, Body=b"c" * (5 << 20))
                parts.append({"ETag": r["ETag"], "PartNumber": n})
                time.sleep(0.4)
            s3.complete_multipart_upload(**u, MultipartUpload={"Parts": parts})
        except ClientError as e:
            print("not archived", k, e)

    def clear():
        old = datetime.now(UTC) - timedelta(days=2)
        for u in s3.list_multipart_uploads(Bucket=B, Prefix=f"{t}rushes/").get("Uploads", []):
            if all_of_them or u["Initiated"] < old:
                s3.abort_multipart_upload(Bucket=B, Key=u["Key"], UploadId=u["UploadId"])

    with ThreadPoolExecutor(1) as pool:
        first = pool.submit(send, f"{t}rushes/a.mxf")
        time.sleep(0.25)
        clear()
        first.result()


@case
def half_sent_uploads_cleared_whoever_sends_them(t):
    stations(t, True)


@case
def half_sent_uploads_cleared_once_old(t):
    stations(t, False)


def refile(t, says_it):
    """Closed files moved from a folder a client to one a year."""
    for n in range(4):
        put(f"{t}by-client/{n}.pdf", b"p" * 200_000, StorageClass="GLACIER_IR")
    kind = {"StorageClass": "GLACIER_IR"} if says_it else {}
    for n in range(4):
        src = {"Bucket": B, "Key": f"{t}by-client/{n}.pdf"}
        s3.copy_object(Bucket=B, Key=f"{t}by-year/{n}.pdf", CopySource=src, **kind)
        s3.delete_object(**src)


@case
def a_move_that_leaves_the_class_behind(t):
    refile(t, False)


@case
def a_move_that_takes_the_class_along(t):
    refile(t, True)


def certificates(t, replaced):
    """Drafts copied to where the released ones are, marked as such."""
    how = {"MetadataDirective": "REPLACE"} if replaced else {}
    for n in range(4):
        k = f"{t}review/{n}.pdf"
        put(k, b"%PDF" * 500, Metadata={"status": "draft"})
        src = {"Bucket": B, "Key": k}
        s3.copy_object(Bucket=B, Key=f"{t}released/{n}.pdf", CopySource=src, Metadata={"status": "released"}, **how)


@case
def a_copy_with_metadata_let_go(t):
    certificates(t, False)


@case
def a_copy_with_metadata_of_its_own(t):
    certificates(t, True)


def tickets(t, waits):
    for n in range(40):
        put(f"{t}tickets/{n}.html", b"<h1>Row 1</h1>" * 6000)
        if waits:
            s3.get_waiter("object_exists").wait(Bucket=B, Key=f"{t}tickets/{n}.html")


@case
def every_write_waited_for(t):
    tickets(t, True)


@case
def every_write_taken_at_its_answer(t):
    tickets(t, False)


def website(t, together):
    """Two departments' pages brought into one website."""
    names = lambda p: {  # noqa: E731
        o["Key"].removeprefix(p) for o in s3.list_objects_v2(Bucket=B, Prefix=p).get("Contents", [])
    }
    of = {"press": [f"news/{n}.html" for n in range(5)], "clerk": [f"minutes/{n}.html" for n in range(3)]}
    for who, pages in of.items():
        for page in pages:
            put(f"{t}{who}/{page}", b"<p>" * 900)
    for who in of:
        wanted = names(f"{t}{who}/")
        for page in wanted:
            s3.copy_object(Bucket=B, Key=f"{t}www/{page}", CopySource={"Bucket": B, "Key": f"{t}{who}/{page}"})
        if together:
            wanted = names(f"{t}press/") | names(f"{t}clerk/")
        gone = names(f"{t}www/") - wanted
        if gone:
            s3.delete_objects(Bucket=B, Delete={"Objects": [{"Key": f"{t}www/{page}"} for page in gone]})


@case
def two_sources_mirrored_over_each_other(t):
    website(t, False)


@case
def two_sources_mirrored_together(t):
    website(t, True)


def vouchers(t, until_one_is_missing):
    for n in range(1, 20):
        put(f"{t}vouchers/{n:05}.json", {"n": n})
    s3.delete_object(Bucket=B, Key=f"{t}vouchers/00012.json")
    if until_one_is_missing:
        for n in range(1, 100):
            try:
                get(f"{t}vouchers/{n:05}.json")
            except s3.exceptions.NoSuchKey:
                break
    else:
        for o in s3.list_objects_v2(Bucket=B, Prefix=f"{t}vouchers/")["Contents"]:
            get(o["Key"])


@case
def counted_up_to_the_first_one_missing(t):
    vouchers(t, True)


@case
def counted_by_what_is_there(t):
    vouchers(t, False)


def cards(t, by_hash):
    """Cards in folders by their name; who reads works the folder out anew."""
    wrote = lambda name: sum(map(ord, name)) % 7  # noqa: E731
    reads = (lambda name: (sum(map(ord, name)) + 3) % 7) if by_hash else wrote  # (a hash() of another process)
    names = [f"cat-{n * 37:04}" for n in range(12)]
    for name in names:
        put(f"{t}cards/{wrote(name)}/{name}.json", {"name": name})
    for name in names:
        try:
            get(f"{t}cards/{reads(name)}/{name}.json")
        except s3.exceptions.NoSuchKey:
            print("no card of", name)


@case
def names_looked_for_in_another_folder(t):
    cards(t, True)


@case
def names_looked_for_where_they_were_put(t):
    cards(t, False)


def blobs(t, at_random):
    """A few of many scans: from anywhere, or the first ones a page each."""
    names = sorted(uuid.uuid5(uuid.NAMESPACE_URL, str(n)).hex for n in range(60))
    for name in names:
        put(f"{t}blobs/{name}", b"s" * 100_000)
    after = f"{t}blobs/"
    for n in range(20):
        start = f"{t}blobs/{uuid.uuid5(uuid.NAMESPACE_DNS, str(n)).hex}" if at_random else after
        found = s3.list_objects_v2(Bucket=B, Prefix=f"{t}blobs/", MaxKeys=1, StartAfter=start).get("Contents")
        if found:
            after = found[0]["Key"]


@case
def a_page_of_one_begun_anywhere(t):
    blobs(t, True)


@case
def a_page_of_one_after_another(t):
    blobs(t, False)


# ---------------------------------------------------------------- what failed (56.0)


def archive(t, drop):
    """Statements copied to the year's bucket, which one year has none of."""
    names = [f"{t}live/{year}-{n}.json" for year in (2029, 2030) for n in range(4)]
    for k in names:
        put(k, {"k": k, "text": "x" * 2000})
    left = []
    for k in names:
        to = B if "2030" in k else "no-such-bucket-here"
        try:
            s3.copy_object(Bucket=to, Key=k.replace("live/", "kept/"), CopySource={"Bucket": B, "Key": k})
        except ClientError as e:
            print("not copied", k, e.response["Error"]["Code"])
            left.append(k)
            continue
    if left and not drop:
        sys.exit(f"{len(left)} not copied")


@case
def copies_that_failed_and_were_only_printed(t):
    archive(t, True)


@case
def copies_that_failed_and_ended_the_run(t):
    archive(t, False)


@case
def written_elsewhere_where_the_first_refused(t):
    for n in range(6):
        for to in ("no-such-bucket-here", B):
            try:
                s3.put_object(Bucket=to, Key=f"{t}out/{n}.json", Body=b"x" * (70_000 + n))
                break
            except ClientError:
                continue


@case
def a_flag_looked_at_while_it_waits(t):
    put(f"{t}flags.json", {"on": False})
    for _ in range(12):
        get(f"{t}flags.json")
        time.sleep(1.1)


if __name__ == "__main__":
    CASES[sys.argv[1]](sys.argv[2])
