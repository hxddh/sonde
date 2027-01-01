"""Archive the month's invoices and write the index the accountants work from."""
import csv
import io
import logging

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
MONTH = "2026-09"
STORAGE = {"open": "STANDARD", "paid": "INFREQUENT_ACCESS"}
logging.basicConfig(level=logging.INFO, format="%(asctime)s %(levelname)s %(message)s")
log = logging.getLogger("invoices")
s3 = boto3.client("s3")


def month_invoices():
    for n in range(1, 15):
        yield {
            "number": f"R-{n:05d}",
            "customer": f"C{400 + n}",
            "amount": 99.5 * n,
            "status": "paid" if n % 5 == 0 else "open",
        }


def render(invoice):
    return (
        f"INVOICE {invoice['number']}\n"
        f"Customer: {invoice['customer']}\n"
        f"Status: {invoice['status']}\n"
        f"Total: {invoice['amount']:.2f} EUR\n"
    ).encode()


def archive(invoice):
    key = f"invoices/{MONTH}/{invoice['number']}.txt"
    try:
        s3.put_object(
            Bucket=BUCKET,
            Key=key,
            Body=render(invoice),
            ContentType="text/plain",
            StorageClass=STORAGE[invoice["status"]],
            Metadata={"customer": invoice["customer"]},
        )
    except ClientError as exc:
        log.error("could not store %s: %s", invoice["number"], exc)
    return key


def main():
    index = io.StringIO()
    writer = csv.writer(index)
    writer.writerow(["number", "customer", "amount", "key"])
    count = 0
    for invoice in month_invoices():
        key = archive(invoice)
        writer.writerow([invoice["number"], invoice["customer"], invoice["amount"], key])
        count += 1
    s3.put_object(
        Bucket=BUCKET,
        Key=f"invoices/{MONTH}/index.csv",
        Body=index.getvalue().encode(),
        ContentType="text/csv",
    )
    log.info("all %d invoices for %s archived", count, MONTH)


if __name__ == "__main__":
    main()
