"""Call-centre recordings: build the day's catalogue (length, rate, channels) from the WAV files."""
import json
import random
import struct

import s3fs

BUCKET = "demo-bucket"
DAY = f"{BUCKET}/s02/recordings/2024-05-14"
CATALOGUE = f"{BUCKET}/s02/catalogue/2024-05-14.json"
WAV_HEADER = struct.Struct("<4sI4s4sIHHIIHH4sI")


def wav(seconds, rate, channels):
    size = seconds * rate * channels * 2
    header = WAV_HEADER.pack(
        b"RIFF", 36 + size, b"WAVE", b"fmt ", 16, 1, channels, rate,
        rate * channels * 2, channels * 2, 16, b"data", size,
    )
    return header + random.Random(seconds).randbytes(size)


def record_calls(fs):
    calls = {}
    for n in range(20):
        rng = random.Random(n)
        calls[f"{DAY}/call-{n:04d}.wav"] = wav(rng.randint(50, 90), 8000, 1)
    fs.pipe(calls)


def describe(path, header):
    riff, _, wave, _, _, _, channels, rate, byte_rate, _, bits, _, size = WAV_HEADER.unpack(header)
    if riff != b"RIFF" or wave != b"WAVE":
        raise ValueError(f"{path} is not a WAV file")
    return {
        "call": path.rsplit("/", 1)[1].removesuffix(".wav"),
        "seconds": round(size / byte_rate, 2),
        "rate": rate,
        "channels": channels,
        "bits": bits,
    }


def main():
    fs = s3fs.S3FileSystem()
    try:
        fs.call_s3("create_bucket", Bucket=BUCKET)
    except OSError:
        pass
    record_calls(fs)

    paths = [p for p in fs.ls(DAY, refresh=True, detail=False) if p.endswith(".wav")]
    recordings = fs.cat(paths)
    calls = [
        describe(path, data[: WAV_HEADER.size])
        for path, data in sorted(recordings.items())
    ]
    fs.pipe_file(CATALOGUE, json.dumps(calls, indent=1).encode())
    minutes = sum(c["seconds"] for c in calls) / 60
    print(f"catalogued {len(calls)} calls, {minutes:.1f} minutes")


if __name__ == "__main__":
    main()
