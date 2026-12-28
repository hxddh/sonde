"""Parish office: keep the member register's last five nightly exports.

The newest is always register.1.csv, the one of the night before register.2.csv, and so on to register.5.csv,
as the secretary is used to from the old file server. Runs once a night on the office machine.
"""
import random
import uuid

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
BASE = f"x02/{uuid.uuid4().hex[:8]}/"
KEEP = 5
s3 = boto3.client("s3")


class Register:
    """The members as the office's database has them; a few change every day."""

    def __init__(self):
        self.rng = random.Random(77)
        self.members = {n: [f"Member {n}", self.rng.choice("ABC"), 1950 + n % 60] for n in range(1, 900)}

    def a_day_passes(self):
        for _ in range(self.rng.randrange(1, 6)):
            self.members.pop(self.rng.choice(list(self.members)))
        for _ in range(self.rng.randrange(1, 6)):
            number = max(self.members) + 1
            self.members[number] = [f"Member {number}", self.rng.choice("ABC"), 2026]

    def export(self):
        lines = ["number,name,district,since"]
        lines += [f"{number},{name},{district},{since}" for number, (name, district, since) in self.members.items()]
        return "\n".join(lines).encode() + b"\n"


def generation(number):
    return f"{BASE}register.{number}.csv"


def move_up():
    """Give every export the next higher number; the oldest drops out."""
    moved = 0
    for number in range(1, KEEP):
        try:
            s3.copy_object(
                Bucket=BUCKET,
                Key=generation(number + 1),
                CopySource={"Bucket": BUCKET, "Key": generation(number)},
            )
        except ClientError as error:
            if error.response["Error"]["Code"] != "NoSuchKey":
                raise
            break
        moved += 1
    return moved


def nightly(register):
    older = move_up()
    s3.put_object(
        Bucket=BUCKET,
        Key=generation(1),
        Body=register.export(),
        ContentType="text/csv; charset=utf-8",
    )
    return older + 1


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    register = Register()
    for night in range(1, 9):
        register.a_day_passes()
        kept = nightly(register)
        print(f"night {night}: {len(register.members)} members exported, {kept} exports kept")

    answer = s3.list_objects_v2(Bucket=BUCKET, Prefix=BASE + "register.")
    for obj in answer["Contents"]:
        print(f"{obj['Key'].removeprefix(BASE)}  {obj['Size']:>7} bytes")


if __name__ == "__main__":
    main()
