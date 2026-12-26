"""Team settings back end: members are added to a team's document by several web workers."""
import json
import random
import time
import uuid
from concurrent.futures import ThreadPoolExecutor

import boto3
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
s3 = boto3.client("s3")


class Conflict(Exception):
    """Someone else saved the document first."""


class TeamStore:
    def __init__(self, prefix):
        self.prefix = prefix

    def key(self, team):
        return f"{self.prefix}{team}.json"

    def create(self, team):
        doc = {"team": team, "members": [], "rev": 0}
        s3.put_object(Bucket=BUCKET, Key=self.key(team), Body=json.dumps(doc))

    def load(self, team):
        return json.loads(s3.get_object(Bucket=BUCKET, Key=self.key(team))["Body"].read())

    def save(self, team, doc):
        current = s3.head_object(Bucket=BUCKET, Key=self.key(team))
        try:
            s3.put_object(
                Bucket=BUCKET,
                Key=self.key(team),
                Body=json.dumps(doc),
                ContentType="application/json",
                IfMatch=current["ETag"],
            )
        except ClientError as err:
            if err.response["Error"]["Code"] in ("PreconditionFailed", "ConditionalRequestConflict"):
                raise Conflict(team) from err
            raise


def add_member(store, team, email, role):
    for attempt in range(12):
        doc = store.load(team)
        if any(m["email"] == email for m in doc["members"]):
            return doc["rev"]
        doc["members"].append({"email": email, "role": role})
        doc["members"].sort(key=lambda m: m["email"])
        doc["rev"] += 1
        try:
            store.save(team, doc)
            return doc["rev"]
        except Conflict:
            time.sleep(random.uniform(0.02, 0.08) * (attempt + 1))
    raise RuntimeError(f"{team} is too busy")


def main():
    try:
        s3.create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    store = TeamStore(f"s03/{uuid.uuid4().hex[:8]}/teams/")
    teams = ["billing", "platform", "support"]
    for team in teams:
        store.create(team)
    invites = [(t, f"user{n:02d}@example.com", "admin" if n == 0 else "member")
               for n in range(12) for t in teams]
    with ThreadPoolExecutor(6) as workers:
        list(workers.map(lambda i: add_member(store, *i), invites))
    print("members:", {t: len(store.load(t)["members"]) for t in teams})


if __name__ == "__main__":
    main()
