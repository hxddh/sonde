"""Programs that know where their own time goes, each beside a question sonde has to answer of it.

    python known.py NAME

A program prints what is true of it (JSON, by its own clock and its own count); scripts/accuracy.py holds sonde to it.
"""

import json
import multiprocessing
import os
import subprocess
import sys
import threading
import time
from concurrent.futures import ThreadPoolExecutor

import boto3

B = "demo"
s3 = boto3.client("s3")
truth = {}


def timed(state, f):
    """Does `f`, and keeps how long it took as the time in `state`."""
    began = time.perf_counter()
    f()
    truth[state] = truth.get(state, 0) + (time.perf_counter() - began) * 1000


def fetch(key):
    return s3.get_object(Bucket=B, Key=key)["Body"].read()


def orders():
    for _ in range(30):
        fetch("known/a")


def users():
    for _ in range(10):
        fetch("known/a")


def pooled():
    # (the helper itself handed to a pool: its threads have it alone on their stacks)
    with ThreadPoolExecutor(4) as pool:
        list(pool.map(fetch, ["known/a"] * 20))


def who_sent_it():
    s3.put_object(Bucket=B, Key="known/a", Body=b"x" * 1000)
    orders()
    users()
    pooled()
    truth.update({"orders": 30, "users": 10, "pooled": 20})


def nap():
    time.sleep(float(os.environ.get("KNOWN_NAP", "0.6")))


def crunch():
    n, until = 0, time.perf_counter() + 0.7
    while time.perf_counter() < until:
        n = (n * 31 + 7) % 1000003


def child():
    subprocess.run([sys.executable, "-S", "-c", "import time; time.sleep(0.5)"], check=True)


def join():
    t = threading.Thread(target=time.sleep, args=(0.4,))
    t.start()
    t.join()


def with_no_request():
    s3.put_object(Bucket=B, Key="known/a", Body=b"x" * 1000)
    timed("sleeping", nap)
    timed("computing", crunch)
    timed("children", child)
    timed("threads", join)


def part(n):
    for i in range(12):
        s3.put_object(Bucket=B, Key=f"known/{n}/{i}", Body=b"x" * 1000)
    time.sleep(0.4)


def each_process():
    with multiprocessing.get_context("spawn").Pool(3) as p:
        p.map(part, range(3), chunksize=1)
    truth.update({"processes": 3, "requests": 12})


def held():
    threading.Event().wait(12.5)


def where_it_is_stuck():
    s3.put_object(Bucket=B, Key="known/a", Body=b"x" * 1000)
    held()


def which_step_moved():
    s3.put_object(Bucket=B, Key="known/a", Body=b"x" * 1000)
    orders()
    timed("sleeping", nap)


if __name__ == "__main__":
    globals()[sys.argv[1].replace("-", "_")]()
    print(json.dumps(truth))
