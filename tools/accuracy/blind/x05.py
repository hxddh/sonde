"""Genome lab: find where short motifs occur in a chromosome.

The chromosome is one object of plain letters without line breaks, up to 250 MB. It is searched in pieces by
several threads, so that no machine has to hold all of it.
"""
import io
import random
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"x05/{uuid.uuid4().hex[:8]}/"
CHROMOSOME = BASE + "chr21.txt"
PIECE = 4 * 1024 * 1024
MOTIFS = [b"GAATTCGAATTC", b"TATAAATAGGCC", b"CCGCGGTTAACCGG"]
s3 = boto3.client("s3")


def store_chromosome():
    """A chromosome with the motifs here and there."""
    rng = random.Random(21)
    letters = bytes(b"ACGT"[n % 4] for n in range(256))
    sequence = bytearray(rng.randbytes(22_000_000).translate(letters))
    for motif in MOTIFS:
        for _ in range(9):
            at = rng.randrange(len(sequence) - len(motif))
            sequence[at:at + len(motif)] = motif
    for border in range(PIECE, len(sequence), PIECE):
        motif = rng.choice(MOTIFS)
        sequence[border - 5:border - 5 + len(motif)] = motif
    s3.upload_fileobj(io.BytesIO(sequence), BUCKET, CHROMOSOME, ExtraArgs={"ContentType": "text/plain"})


def positions(text, motif):
    at = text.find(motif)
    while at >= 0:
        yield at
        at = text.find(motif, at + 1)


def search(start, etag):
    """Occurrences that begin in the piece at start."""
    reach = max(map(len, MOTIFS)) - 1
    answer = s3.get_object(
        Bucket=BUCKET,
        Key=CHROMOSOME,
        Range=f"bytes={start}-{start + PIECE + reach - 1}",
        IfMatch=etag,
    )
    text = answer["Body"].read()
    return [(start + at, motif) for motif in MOTIFS for at in positions(text, motif) if at < PIECE]


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    store_chromosome()

    head = s3.head_object(Bucket=BUCKET, Key=CHROMOSOME)
    starts = range(0, head["ContentLength"], PIECE)
    with ThreadPoolExecutor(4) as pool:
        pieces = pool.map(lambda start: search(start, head["ETag"]), starts)
        found = sorted(hit for piece in pieces for hit in piece)

    for motif in MOTIFS:
        places = [at for at, which in found if which == motif]
        print(f"{motif.decode():<15} {len(places):3} times, first at {places[0]:,}")


if __name__ == "__main__":
    main()
