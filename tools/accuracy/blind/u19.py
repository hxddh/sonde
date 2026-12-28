"""Cookery school: bring the course folder on the office computer to the bucket, changed files only."""
import mimetypes
import random
import tempfile
import uuid
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
PREFIX = f"u19/{uuid.uuid4().hex[:8]}/courses/"
COURSES = ["bread", "fish", "pastry", "sauces", "vegetables"]
s3 = boto3.client("s3")


def office_folder(root):
    """Handouts and pictures as the teachers have them."""
    rng = random.Random(12)
    for course in COURSES:
        folder = root / course
        folder.mkdir()
        for lesson in range(1, 9):
            handout = f"# {course.title()}, lesson {lesson}\n" + "Stir, then rest.\n" * rng.randrange(50, 400)
            (folder / f"lesson-{lesson}.md").write_text(handout)
            (folder / f"lesson-{lesson}.jpg").write_bytes(rng.randbytes(rng.randrange(120_000, 380_000)))


def teachers_work(root):
    """What changes between two evenings."""
    with (root / "bread" / "lesson-2.md").open("a") as handout:
        handout.write("Use less salt.\n")
    (root / "fish" / "lesson-9.md").write_text("# Fish, lesson 9\nSmoking at home.\n")


def stored_content(key):
    """What the bucket has under this key, or None."""
    try:
        return s3.get_object(Bucket=BUCKET, Key=key)["Body"].read()
    except s3.exceptions.NoSuchKey:
        return None


def sync_file(root, path):
    """Upload one file if the bucket has something else. Returns the bytes sent."""
    key = PREFIX + path.relative_to(root).as_posix()
    content = path.read_bytes()
    if stored_content(key) == content:
        return 0
    kind = "text/markdown" if path.suffix == ".md" else mimetypes.guess_type(path.name)[0]
    s3.put_object(
        Bucket=BUCKET, Key=key, Body=content, ContentType=kind or "application/octet-stream"
    )
    return len(content)


def sync(root):
    files = sorted(path for path in root.rglob("*") if path.is_file())
    with ThreadPoolExecutor(8) as pool:
        sent = list(pool.map(lambda path: sync_file(root, path), files))
    print(f"{len(files)} files looked at, {sum(1 for size in sent if size)} sent, {sum(sent) / 1e6:.2f} MB")


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        office_folder(root)
        sync(root)
        for _ in range(2):
            teachers_work(root)
            sync(root)


if __name__ == "__main__":
    main()
