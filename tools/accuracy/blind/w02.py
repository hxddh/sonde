"""Bring the billing system's invoices into the lake each morning.

The billing API hands out the complete list of issued invoices (an invoice never
changes once issued). Finance sums the `amount` of the table to get revenue.
"""
import os
import tempfile

import boto3

os.environ["RUNTIME__DLTHUB_TELEMETRY"] = "false"
os.environ["RUNTIME__LOG_LEVEL"] = "ERROR"

import dlt
from dlt.destinations import filesystem

BUCKET = "demo-bucket"


def ensure_bucket():
    s3 = boto3.client("s3", endpoint_url=os.environ["AWS_ENDPOINT_URL"])
    try:
        s3.create_bucket(Bucket=BUCKET)
    except s3.exceptions.ClientError:
        pass


def billing_api(issued_until):
    """Stand-in for GET /v1/invoices, paged."""
    page = []
    for number in range(1, issued_until + 1):
        page.append(
            {
                "invoice_id": number,
                "customer": f"cust-{number % 37:03d}",
                "issued_on": f"2025-03-{1 + number // 150:02d}",
                "amount": round(20 + (number * 7.31) % 480, 2),
            }
        )
        if len(page) == 200:
            yield page
            page = []
    if page:
        yield page


@dlt.resource(name="invoices", write_disposition="append")
def invoices(issued_until):
    yield from billing_api(issued_until)


def morning_load(workdir, issued_until):
    destination = filesystem(
        bucket_url=f"s3://{BUCKET}/w02/lake",
        credentials={
            "aws_access_key_id": os.environ["AWS_ACCESS_KEY_ID"],
            "aws_secret_access_key": os.environ["AWS_SECRET_ACCESS_KEY"],
            "endpoint_url": os.environ["AWS_ENDPOINT_URL"],
            "region_name": os.environ["AWS_DEFAULT_REGION"],
        },
    )
    pipeline = dlt.pipeline(
        pipeline_name="billing",
        pipelines_dir=workdir,
        destination=destination,
        dataset_name="finance",
    )
    info = pipeline.run(invoices(issued_until), loader_file_format="jsonl")
    info.raise_on_failed_jobs()
    return info.loads_ids


def main():
    ensure_bucket()
    with tempfile.TemporaryDirectory() as workdir:
        for morning, issued_until in (("2025-03-08", 1100), ("2025-03-09", 1250)):
            loads = morning_load(workdir, issued_until)
            print(f"{morning}: load {', '.join(loads)} done")


if __name__ == "__main__":
    main()
