"""Nightly export: stream each table to S3 as CSV while rows are produced."""
import asyncio
import logging

from aiobotocore.session import get_session
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
PART = 5 * 1024 * 1024
TABLES = ["accounts", "invoices", "ledger", "orders", "payments", "refunds", "shipments", "users"]
log = logging.getLogger("export")


class BadRow(Exception):
    pass


def rows(table):
    """Stand-in for a database cursor; yields blocks of encoded rows."""
    for block in range(12):
        if table in ("ledger", "refunds", "users") and block == 9:
            raise BadRow(f"{table}: cannot decode row {block * 8192}")
        yield (f"{table},{block:06d},".encode() + b"x" * 48 + b"\n") * 14000


async def export(s3, table):
    key = f"p03/export/{table}.csv"
    upload = await s3.create_multipart_upload(Bucket=BUCKET, Key=key)
    ref = {"Bucket": BUCKET, "Key": key, "UploadId": upload["UploadId"]}
    parts, buf = [], bytearray()

    async def flush():
        number = len(parts) + 1
        res = await s3.upload_part(**ref, PartNumber=number, Body=bytes(buf))
        parts.append({"PartNumber": number, "ETag": res["ETag"]})
        buf.clear()

    for block in rows(table):
        buf += block
        if len(buf) >= PART:
            await flush()
    if buf:
        await flush()
    await s3.complete_multipart_upload(**ref, MultipartUpload={"Parts": parts})
    return key


async def export_or_skip(s3, table):
    try:
        return await export(s3, table)
    except BadRow as err:
        log.warning("table left out tonight: %s", err)
        return None


async def main():
    async with get_session().create_client("s3") as s3:
        try:
            await s3.create_bucket(Bucket=BUCKET)
        except ClientError:
            pass
        done = await asyncio.gather(*(export_or_skip(s3, t) for t in TABLES))
        print("exported", [k for k in done if k])


logging.basicConfig()
asyncio.run(main())
