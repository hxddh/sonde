"""Live stream packager: cut the encoder's output into segments and publish an HLS playlist."""
import random
import time
import uuid
from collections import deque

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
SEGMENT_SECONDS = 0.5
WINDOW = 6
TYPES = {"ts": "video/mp2t", "m3u8": "application/vnd.apple.mpegurl"}
s3 = boto3.client("s3")


def encoder(count):
    """Stand-in for the encoder: a segment of video every so often."""
    rng = random.Random(17)
    for _ in range(count):
        time.sleep(SEGMENT_SECONDS)
        yield rng.randbytes(188 * rng.randint(900, 1400))


class Packager:
    def __init__(self, channel):
        self.base = f"s17/live/{channel}/{uuid.uuid4().hex[:8]}/"
        self.window = deque(maxlen=WINDOW)
        self.count = 0

    def publish(self, name, body):
        """Put a file where the CDN and the players fetch it."""
        s3.put_object(
            Bucket=BUCKET,
            Key=self.base + name,
            Body=body,
            ContentType=TYPES[name.rsplit(".", 1)[1]],
            CacheControl="public, max-age=31536000, immutable",
        )

    def playlist(self, ended=False):
        lines = [
            "#EXTM3U",
            "#EXT-X-VERSION:3",
            f"#EXT-X-TARGETDURATION:{max(1, round(SEGMENT_SECONDS))}",
            f"#EXT-X-MEDIA-SEQUENCE:{self.count - len(self.window)}",
        ]
        for name in self.window:
            lines += [f"#EXTINF:{SEGMENT_SECONDS:.3f},", name]
        if ended:
            lines.append("#EXT-X-ENDLIST")
        return ("\n".join(lines) + "\n").encode()

    def add(self, video):
        name = f"seg-{self.count:06d}.ts"
        self.publish(name, video)
        self.window.append(name)
        self.count += 1
        self.publish("index.m3u8", self.playlist())

    def end(self):
        self.publish("index.m3u8", self.playlist(ended=True))


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    packager = Packager("channel-4")
    for video in encoder(16):
        packager.add(video)
    packager.end()
    print("streamed", packager.count, "segments")


if __name__ == "__main__":
    main()
