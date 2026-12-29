# Run by callers.rs's test with sonde's hook on PYTHONPATH: two boto3 clients
# that name a store of their own, nothing at it, beside one that takes sonde's.
import boto3
from botocore.config import Config

quick = Config(connect_timeout=1, retries={"max_attempts": 0}, proxies={"http": None})


def to(url):
    try:
        boto3.client("s3", endpoint_url=url, config=quick, region_name="us-east-1", aws_access_key_id="k", aws_secret_access_key="s").list_buckets()
    except Exception as e:
        return type(e).__name__


def own_store():
    print(to("http://127.0.0.1:9"))


own_store()
own_store()
print(to(None))
