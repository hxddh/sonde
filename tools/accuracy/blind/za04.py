"""Price the day's web orders and write one receipt per order."""
import json
import random
from decimal import Decimal

import boto3

BUCKET = "demo-bucket"
RATES_KEY = "reference/vat-rates.json"
s3 = boto3.client("s3")


def seed():
    rates = {"DE": "0.19", "FR": "0.20", "IE": "0.23", "ES": "0.21", "LU": "0.17"}
    notes = {code: "standard rate, reviewed quarterly " * 40 for code in rates}
    s3.put_object(
        Bucket=BUCKET,
        Key=RATES_KEY,
        Body=json.dumps({"rates": rates, "notes": notes}).encode(),
    )
    rng = random.Random(7)
    orders = []
    for n in range(20):
        lines = [
            {"sku": f"SKU-{rng.randint(100, 999)}", "qty": rng.randint(1, 4), "net": "12.50"}
            for _ in range(4)
        ]
        orders.append({"id": f"W{5000 + n}", "country": rng.choice(list(rates)), "lines": lines})
    s3.put_object(Bucket=BUCKET, Key="orders/today.json", Body=json.dumps(orders).encode())


def vat_rate(country):
    body = s3.get_object(Bucket=BUCKET, Key=RATES_KEY)["Body"].read()
    return Decimal(json.loads(body)["rates"][country])


def price_line(line, country):
    net = Decimal(line["net"]) * line["qty"]
    vat = (net * vat_rate(country)).quantize(Decimal("0.01"))
    return {"sku": line["sku"], "net": str(net), "vat": str(vat), "gross": str(net + vat)}


def main():
    seed()
    orders = json.loads(s3.get_object(Bucket=BUCKET, Key="orders/today.json")["Body"].read())
    takings = Decimal(0)
    for order in orders:
        priced = [price_line(line, order["country"]) for line in order["lines"]]
        total = sum(Decimal(p["gross"]) for p in priced)
        takings += total
        s3.put_object(
            Bucket=BUCKET,
            Key=f"receipts/{order['id']}.json",
            Body=json.dumps({"id": order["id"], "lines": priced, "total": str(total)}).encode(),
        )
    print(f"{len(orders)} receipts, {takings} EUR")


if __name__ == "__main__":
    main()
