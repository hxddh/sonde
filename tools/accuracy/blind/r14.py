"""Package registry: a version, once published, never changes."""
import hashlib
import json
import random
import time
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.config import Config
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
s3 = boto3.client("s3", config=Config(max_pool_connections=24))


class VersionExists(Exception):
    pass


def put_blob(data):
    digest = hashlib.sha256(data).hexdigest()
    s3.put_object(Bucket=BUCKET, Key=f"r14/blobs/{digest}", Body=data)
    return digest


def claim_version(key, manifest):
    """Create the manifest if there is none yet; the same one again is no error."""
    for attempt in range(6):
        try:
            s3.put_object(
                Bucket=BUCKET,
                Key=key,
                Body=manifest,
                ContentType="application/json",
                IfNoneMatch="*",
            )
            return "published"
        except ClientError as err:
            status = err.response["ResponseMetadata"]["HTTPStatusCode"]
            if status == 409:
                time.sleep(random.uniform(0.05, 0.2) * 2**attempt)
                continue
            if status != 412:
                raise
        there = s3.get_object(Bucket=BUCKET, Key=key)["Body"].read()
        if there == manifest:
            return "already there"
        raise VersionExists(key)
    raise RuntimeError(f"{key}: too many conflicts")


def publish(name, version, files):
    paths = sorted(files)
    with ThreadPoolExecutor(4) as pool:
        digests = list(pool.map(put_blob, [files[path] for path in paths]))
    manifest = json.dumps(
        {"name": name, "version": version, "files": dict(zip(paths, digests))}, sort_keys=True
    ).encode()
    return claim_version(f"r14/packages/{name}/{version}.json", manifest)


def install(name, version):
    body = s3.get_object(Bucket=BUCKET, Key=f"r14/packages/{name}/{version}.json")["Body"].read()
    wanted = json.loads(body)["files"]

    def fetch(path):
        digest = wanted[path]
        data = s3.get_object(Bucket=BUCKET, Key=f"r14/blobs/{digest}")["Body"].read()
        if hashlib.sha256(data).hexdigest() != digest:
            raise ValueError(f"{path} does not match its digest")
        return data

    with ThreadPoolExecutor(4) as pool:
        return dict(zip(wanted, pool.map(fetch, wanted)))


def build(name, version, flavour=""):
    rng = random.Random(f"{name}{version}{flavour}")
    return {f"{name}/mod{n}.py": rng.randbytes(6000) for n in range(4)}


def ci_job(job):
    name, version, flavour = job
    try:
        return publish(name, version, build(name, version, flavour))
    except VersionExists:
        return "refused"


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    jobs = []
    for name in ("parser", "router", "colors"):
        for version in ("1.0.0", "1.1.0", "2.0.0"):
            jobs += [(name, version, ""), (name, version, "")]  # push build and tag build
    with ThreadPoolExecutor(6) as runners:
        answers = list(runners.map(ci_job, jobs))
    answers.append(ci_job(("parser", "1.0.0", "patched")))
    assert install("router", "2.0.0") == build("router", "2.0.0")
    print({word: answers.count(word) for word in sorted(set(answers))})


if __name__ == "__main__":
    main()
