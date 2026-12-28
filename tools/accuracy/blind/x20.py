"""Mountain rescue: issue the avalanche bulletin.

The bulletin is read under latest.json, by the website and by the displays in the valley stations. Each one is
also kept for good under the number it was issued with, which insurers and courts refer to. Bulletins are issued
by the one forecaster on duty; if anything goes wrong, the same bulletin is issued again.
"""
import json
import random
import time
import uuid
from datetime import datetime, timedelta

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"x20/{uuid.uuid4().hex[:8]}/"
REGIONS = ["north ridge", "glacier basin", "sunny side", "forest belt", "pass road"]
LEVELS = {1: "low", 2: "moderate", 3: "considerable", 4: "high", 5: "very high"}
s3 = boto3.client("s3")


class Forecaster:
    """The person on duty, who sees the danger change over the winter's day."""

    def __init__(self):
        self.rng = random.Random(1999)
        self.danger = {region: self.rng.choice([2, 3]) for region in REGIONS}
        self.clock = datetime(2026, 12, 12, 7, 0)
        self.number = 0

    def next_bulletin(self):
        for region in REGIONS:
            self.danger[region] = min(5, max(1, self.danger[region] + self.rng.choice([-1, 0, 0, 1])))
        self.number += 1
        self.clock += timedelta(hours=self.rng.choice([2, 3, 4]))
        return {
            "number": f"2026-{self.number:04}",
            "issued": self.clock.isoformat(timespec="minutes"),
            "regions": [
                {
                    "region": region,
                    "level": level,
                    "danger": LEVELS[level],
                    "above_m": self.rng.randrange(1400, 2600, 100),
                }
                for region, level in self.danger.items()
            ],
        }


def issue(bulletin):
    text = json.dumps(bulletin, indent=1).encode()
    s3.put_object(
        Bucket=BUCKET,
        Key=f"{BASE}bulletins/{bulletin['number']}.json",
        Body=text,
        ContentType="application/json",
        CacheControl="public, max-age=31536000, immutable",
    )
    s3.put_object(
        Bucket=BUCKET,
        Key=BASE + "latest.json",
        Body=text,
        ContentType="application/json",
        CacheControl="public, max-age=60",
    )


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    forecaster = Forecaster()
    for _ in range(14):
        bulletin = forecaster.next_bulletin()
        issue(bulletin)
        worst = max(bulletin["regions"], key=lambda region: region["level"])
        print(f"{bulletin['number']} issued: {worst['danger']} at the {worst['region']}")
        time.sleep(0.1)


if __name__ == "__main__":
    main()
