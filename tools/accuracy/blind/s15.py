"""Invoice store: file the month's invoices, labelled for the retention and billing rules."""
import random
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass

import boto3
from botocore.config import Config
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
s3 = boto3.client("s3", config=Config(max_pool_connections=10))


@dataclass(frozen=True)
class Invoice:
    number: int
    customer: str
    country: str
    pdf: bytes

    @property
    def key(self):
        return f"s15/invoices/2024/05/{self.customer}/{self.number:08d}.pdf"


def render(number):
    rng = random.Random(number)
    lines = "\n".join(f"({rng.randint(1, 9)} x item {rng.randint(100, 999)}) Tj" for _ in range(150))
    return Invoice(
        number=number,
        customer=f"c{rng.randint(1, 30):03d}",
        country=rng.choice(["DE", "FR", "NL"]),
        pdf=f"%PDF-1.4\nstream\n{lines}\nendstream\n%%EOF\n".encode(),
    )


def labels(invoice):
    years = {"DE": 10, "FR": 10, "NL": 7}[invoice.country]
    return {"kind": "invoice", "country": invoice.country, "keep-years": str(years)}


def store(invoice):
    s3.put_object(
        Bucket=BUCKET,
        Key=invoice.key,
        Body=invoice.pdf,
        ContentType="application/pdf",
        Metadata={"customer": invoice.customer},
    )
    s3.put_object_tagging(
        Bucket=BUCKET,
        Key=invoice.key,
        Tagging={"TagSet": [{"Key": k, "Value": v} for k, v in labels(invoice).items()]},
    )
    return len(invoice.pdf)


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    invoices = [render(n) for n in range(4100, 4240)]
    with ThreadPoolExecutor(8) as pool:
        sizes = list(pool.map(store, invoices))
    print(f"filed {len(sizes)} invoices, {sum(sizes) / 1024:.0f} KB")


if __name__ == "__main__":
    main()
