"""Average the six vitals columns of a wide readings table."""
import os
from urllib.parse import urlparse

import boto3
import pyarrow as pa
import pyarrow.compute as pc
import pyarrow.parquet as pq
from botocore.exceptions import ClientError
from pyarrow import fs

BUCKET = "demo-bucket"
PATH = f"{BUCKET}/p07/readings.parquet"
VITALS = [f"v{i:02d}" for i in range(8, 14)]


def filesystem():
    url = urlparse(os.environ["AWS_ENDPOINT_URL"])
    return fs.S3FileSystem(endpoint_override=url.netloc, scheme=url.scheme,
                           region=os.environ.get("AWS_DEFAULT_REGION", "us-east-1"))


def seed(s3):
    rows = 200_000
    table = pa.table({f"v{c:02d}": pa.array([(r * (c + 3) % 9973) / 7 for r in range(rows)])
                      for c in range(20)})
    pq.write_table(table, PATH, filesystem=s3, row_group_size=5_000)


def averages(s3):
    sums, count = dict.fromkeys(VITALS, 0.0), 0
    with s3.open_input_file(PATH) as f:
        # one row group in memory at a time
        reader = pq.ParquetFile(f, pre_buffer=False)
        for i in range(reader.num_row_groups):
            group = reader.read_row_group(i, columns=VITALS)
            count += group.num_rows
            for name in VITALS:
                sums[name] += pc.sum(group[name]).as_py()
    return {name: total / count for name, total in sums.items()}


def main():
    try:
        boto3.client("s3").create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    s3 = filesystem()
    seed(s3)
    print(averages(s3))


main()
