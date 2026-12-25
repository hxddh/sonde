"""Route support tickets to teams by the rules kept in S3."""
import json
import random
from collections import defaultdict

import boto3
import s3fs
from botocore.exceptions import ClientError

BUCKET = "demo-bucket"
ROOT = f"{BUCKET}/r13"
TOPICS = ["billing", "login", "shipping", "refund", "api", "mobile"]
fs = s3fs.S3FileSystem()


def seed():
    rules = {
        "default": "front-desk",
        "topics": {
            "billing": {"team": "finance", "priority": 2},
            "refund": {"team": "finance", "priority": 1},
            "login": {"team": "identity", "priority": 1},
            "api": {"team": "platform", "priority": 2},
            "mobile": {"team": "apps", "priority": 3},
        },
    }
    fs.pipe_file(f"{ROOT}/config/routing.json", json.dumps(rules).encode())
    rng = random.Random(13)
    for batch in range(3):
        tickets = [
            {"id": f"T{batch}{n:03d}", "topic": rng.choice(TOPICS), "vip": rng.random() < 0.1}
            for n in range(40)
        ]
        fs.pipe_file(f"{ROOT}/tickets/batch-{batch}.json", json.dumps(tickets).encode())


def load_rules():
    return json.loads(fs.cat_file(f"{ROOT}/config/routing.json"))


def route(ticket):
    rules = load_rules()
    rule = rules["topics"].get(ticket["topic"], {"team": rules["default"], "priority": 3})
    priority = 0 if ticket["vip"] else rule["priority"]
    return rule["team"], {"id": ticket["id"], "topic": ticket["topic"], "priority": priority}


def run_batch(path):
    queues = defaultdict(list)
    for ticket in json.loads(fs.cat_file(path)):
        team, item = route(ticket)
        queues[team].append(item)
    for items in queues.values():
        items.sort(key=lambda item: (item["priority"], item["id"]))
    name = path.rsplit("/", 1)[1]
    fs.pipe_file(f"{ROOT}/routed/{name}", json.dumps(queues, sort_keys=True).encode())
    return {team: len(items) for team, items in queues.items()}


def main():
    try:
        boto3.client("s3").create_bucket(Bucket=BUCKET)
    except ClientError:
        pass
    seed()
    totals = defaultdict(int)
    for path in sorted(fs.ls(f"{ROOT}/tickets", detail=False)):
        for team, count in run_batch(path).items():
            totals[team] += count
    print(dict(sorted(totals.items())))


if __name__ == "__main__":
    main()
