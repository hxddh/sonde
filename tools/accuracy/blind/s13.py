"""Hot folder: a lab instrument drops result files; convert each as it comes, until the run is complete."""
import json
import random
import threading
import time
import uuid

import s3fs

BUCKET = "demo-bucket"
RUN = f"{BUCKET}/s13/runs/{uuid.uuid4().hex[:8]}"
POLL_SECONDS = 1.0
DEADLINE = 12.0


def instrument(plates):
    """Runs on the lab's machine: every plate once, then the run's summary."""
    fs = s3fs.S3FileSystem(skip_instance_cache=True)
    rng = random.Random(13)
    for n in range(plates):
        time.sleep(rng.uniform(0.1, 0.45))
        wells = "\n".join(f"{r}{c},{rng.random():.4f}" for r in "ABCDEFGH" for c in range(1, 13))
        fs.pipe_file(f"{RUN}/raw/plate-{n:03d}.csv", wells.encode())
    fs.pipe_file(f"{RUN}/raw/run-complete.json", json.dumps({"plates": plates}).encode())


def names(fs, folder):
    try:
        found = fs.ls(folder, detail=False, refresh=True)
    except FileNotFoundError:
        return set()
    return {path.rsplit("/", 1)[1] for path in found}


def convert(fs, name):
    text = fs.cat_file(f"{RUN}/raw/{name}").decode()
    wells = {w: float(v) for w, v in (line.split(",") for line in text.splitlines())}
    mean = sum(wells.values()) / len(wells)
    result = {"plate": name.removesuffix(".csv"), "mean": round(mean, 4), "wells": wells}
    fs.pipe_file(f"{RUN}/converted/{result['plate']}.json", json.dumps(result).encode())


def watch(fs):
    # After a restart, go on from what is converted already.
    done = {name.removesuffix(".json") for name in names(fs, f"{RUN}/converted")}
    give_up = time.monotonic() + DEADLINE
    while time.monotonic() < give_up:
        present = names(fs, f"{RUN}/raw")
        for name in sorted(present):
            plate = name.removesuffix(".csv")
            if name.endswith(".csv") and plate not in done:
                convert(fs, name)
                done.add(plate)
        if "run-complete.json" in present:
            expected = json.loads(fs.cat_file(f"{RUN}/raw/run-complete.json"))["plates"]
            if len(done) != expected:
                raise RuntimeError(f"{len(done)} plates of {expected}")
            return len(done)
        time.sleep(POLL_SECONDS)
    raise TimeoutError("the run did not complete")


def main():
    fs = s3fs.S3FileSystem()
    try:
        fs.call_s3("create_bucket", Bucket=BUCKET)
    except OSError:
        pass
    lab = threading.Thread(target=instrument, args=(14,))
    lab.start()
    print("converted", watch(fs), "plates")
    lab.join()


if __name__ == "__main__":
    main()
