"""Land registry: hand out single map sheets from the yearly ZIP archives without unpacking them."""
import io
import random
import uuid
import zipfile
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"u02/{uuid.uuid4().hex[:8]}/"
ARCHIVE = BASE + "sheets-2019.zip"
TAIL = 64 * 1024
s3 = boto3.client("s3")


def build_archive():
    rng = random.Random(19)
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w", zipfile.ZIP_DEFLATED) as archive:
        for n in range(240):
            sheet = b"SHEET %04d\n" % n + rng.randbytes(rng.randrange(20_000, 60_000))
            archive.writestr(f"parish-{n // 20:02}/sheet-{n:04}.tif", sheet)
    s3.put_object(Bucket=BUCKET, Key=ARCHIVE, Body=buffer.getvalue(), ContentType="application/zip")


class RemoteFile(io.RawIOBase):
    """A read-only file over an object, which keeps the pieces it has fetched."""

    def __init__(self, bucket, key):
        self.bucket, self.key = bucket, key
        answer = s3.get_object(Bucket=bucket, Key=key, Range=f"bytes=-{TAIL}")
        self.etag = answer["ETag"]
        self.size = int(answer["ContentRange"].rsplit("/", 1)[1])
        tail = answer["Body"].read()
        self.pieces = [(self.size - len(tail), tail)]
        self.position = 0

    def fetch(self, start, end):
        """Get the bytes from start up to, not including, end."""
        answer = s3.get_object(
            Bucket=self.bucket, Key=self.key, Range=f"bytes={start}-{end - 1}", IfMatch=self.etag
        )
        self.pieces.append((start, answer["Body"].read()))

    def seekable(self):
        return True

    def readable(self):
        return True

    def tell(self):
        return self.position

    def seek(self, offset, whence=io.SEEK_SET):
        origin = {io.SEEK_SET: 0, io.SEEK_CUR: self.position, io.SEEK_END: self.size}[whence]
        self.position = max(0, origin + offset)
        return self.position

    def read(self, count=-1):
        start = self.position
        end = self.size if count is None or count < 0 else min(self.size, start + count)
        if end <= start:
            return b""
        if not any(at <= start and end <= at + len(data) for at, data in self.pieces):
            self.fetch(start, end)
        at, data = next(p for p in self.pieces if p[0] <= start and end <= p[0] + len(p[1]))
        self.position = end
        return data[start - at:end - at]


def sheets(key, names):
    """The content of the named sheets, as a dictionary."""
    remote = RemoteFile(BUCKET, key)
    with zipfile.ZipFile(remote) as archive:
        starts = sorted(info.header_offset for info in archive.infolist()) + [archive.start_dir]
        spans = []
        for name in names:
            start = archive.getinfo(name).header_offset
            spans.append((start, starts[starts.index(start) + 1]))
        with ThreadPoolExecutor(4) as pool:
            list(pool.map(lambda span: remote.fetch(*span), spans))
        return {name: archive.read(name) for name in names}


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    build_archive()
    wanted = ["parish-01/sheet-0031.tif", "parish-05/sheet-0117.tif", "parish-11/sheet-0226.tif"]
    for name, content in sheets(ARCHIVE, wanted).items():
        title = content.split(b"\n", 1)[0].decode()
        print(f"{name}: {title}, {len(content)} bytes")


if __name__ == "__main__":
    main()
