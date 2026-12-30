"""Programs that know where their own time goes, each beside a question sonde has to answer of it.

    python known.py NAME

A program prints what is true of it (JSON, by its own clock and its own count); scripts/accuracy.py holds sonde to it.
"""

import http.client
import json
import multiprocessing
import os
import socket
import subprocess
import sys
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from urllib.parse import urlsplit

import boto3
from botocore.config import Config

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


def work(ms):
    """Computes for so long, the interpreter's lock held as any Python does."""
    until = time.perf_counter() + ms / 1000
    while time.perf_counter() < until:
        pass


class Made:
    """A body made as it goes: 30 pieces, 20 ms each."""

    def __iter__(self):
        for _ in range(30):
            began = time.perf_counter()
            work(20)
            truth["working"] = truth.get("working", 0) + (time.perf_counter() - began) * 1000
            yield b"x" * (64 << 10)


def asked(method, key, wait=0, body=b"x" * 1000):
    """One request on a connection of its own, by hand: its headers, then its body `wait` ms after. How long its answer
    took once it had its body, in ms."""
    url = urlsplit(s3.generate_presigned_url(method, Params={"Bucket": B, "Key": key}))
    with socket.create_connection((url.hostname, url.port)) as c:
        c.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        c.sendall(f"PUT {url.path}?{url.query} HTTP/1.1\r\nHost: {url.netloc}\r\nContent-Length: {len(body)}\r\n\r\n".encode())
        time.sleep(wait / 1000)
        c.sendall(body)
        began = time.perf_counter()
        c.recv(4096)
        return (time.perf_counter() - began) * 1000


def a_body_made_as_it_goes():
    url = urlsplit(s3.generate_presigned_url("put_object", Params={"Bucket": B, "Key": "known/made"}))
    c = http.client.HTTPConnection(url.netloc)
    began = time.perf_counter()
    c.request("PUT", f"{url.path}?{url.query}", body=iter(Made()), headers={"Content-Length": str(30 * (64 << 10))})
    c.getresponse().read()
    truth["store"] = (time.perf_counter() - began) * 1000 - truth["working"]


def an_answer_taken_slowly():
    # (large enough that no buffer between the two holds much of it; and worked on for longer than a slow machine's
    # store takes over it, so that which of the two took more is no near thing: at 15 ms a piece it was, 53.0)
    timed("seed", lambda: s3.put_object(Bucket=B, Key="known/big", Body=b"x" * (64 << 20)))
    began = time.perf_counter()
    for piece in s3.get_object(Bucket=B, Key="known/big")["Body"].iter_chunks(1 << 20):
        timed("working", lambda: work(40))
    truth["store"] = (time.perf_counter() - began) * 1000 - truth["working"]


def bodies_late():
    with ThreadPoolExecutor(8) as pool:
        store = list(pool.map(lambda i: asked("put_object", f"known/late/{i}", wait=40), range(200)))
    truth.update({"program": 200 * 40, "store": sum(store)})


def threads_share_an_interpreter():
    s3 = boto3.client("s3", config=Config(max_pool_connections=32))
    with ThreadPoolExecutor(32) as pool:
        list(pool.map(lambda i: s3.put_object(Bucket=B, Key=f"known/t/{i}", Body=b"x" * 20000), range(600)))


def the_store_is_far():
    with ThreadPoolExecutor(8) as pool:
        list(pool.map(lambda i: asked("put_object", f"known/far/{i}"), range(200)))


if __name__ == "__main__":
    globals()[sys.argv[1].replace("-", "_")]()
    print(json.dumps(truth))
