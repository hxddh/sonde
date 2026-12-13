# A wrapper with a helper of its own, in a file of its own: callers_check.py
# sends through it, and the request names its caller there.


def put_json(s3, key):
    return _put(s3, key)


def _put(s3, key):
    s3.put_object(Bucket="b", Key=key, Body=b"{}")
