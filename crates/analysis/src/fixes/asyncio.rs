//! The fixes for a Python program that awaits its requests (aiobotocore,
//! aioboto3): boto3's code would block its loop, or not run at all. `s3` is
//! its open client. A change with no request in it (a key's name, a
//! library's own) is Python's, and is not said twice.

use super::Fix;

/// `python-asyncio`, as [`Fix::sdk`] names it.
pub const ASYNCIO: &str = "python-asyncio";

pub(super) fn aio(code: impl Into<std::borrow::Cow<'static, str>>) -> Fix {
    Fix {
        sdk: ASYNCIO,
        code: code.into(),
        setting: None,
    }
}

/// A client made with `config`, as aiobotocore opens one.
pub(crate) fn client(config: &str) -> String {
    format!(
        "from aiobotocore.config import AioConfig\nfrom aiobotocore.session import get_session\nasync with get_session().create_client(\"s3\", config=AioConfig({config})) as s3:\n    await work(s3)  # the program, on this one client"
    )
}

/// The change that acts on a finding, by its phrase key: none where
/// Python's own stands ([`super::for_sdk`]).
pub(super) fn for_key(key: &str) -> Option<Fix> {
    let code = match key {
        "obs.headget" | "obs.headget.one" => {
            "# GET alone: its response carries what HEAD would\nobj = await s3.get_object(Bucket=b, Key=k)\nsize, etag = obj[\"ContentLength\"], obj[\"ETag\"]\nbody = await obj[\"Body\"].read()"
        }
        "obs.hot.head" => {
            r##"# ask HEAD once and keep what it said (size, ETag) until the program writes the object
said = {}
async def head(key):
    if key not in said:
        h = await s3.head_object(Bucket=b, Key=key)
        said[key] = (h["ContentLength"], h["ETag"])
    return said[key]
async def write(key, body):
    await s3.put_object(Bucket=b, Key=key, Body=body)
    said.pop(key, None)  # after a delete or a copy onto it too"##
        }
        "obs.nearranges" => {
            r##"# read neighbouring ranges in one request: ask from the first byte to the last, then slice
ranges = [(0, 65535), (81920, 163839), (200000, 262143)]
start, end = ranges[0][0], ranges[-1][1]
obj = await s3.get_object(Bucket=b, Key=k, Range=f"bytes={start}-{end}")
span = await obj["Body"].read()
parts = [span[a - start:z - start + 1] for a, z in ranges]"##
        }
        "obs.connections" | "obs.connections.line" => {
            "# one client for the whole program, opened once: each new client opens connections of its own\nfrom aiobotocore.session import get_session\nasync with get_session().create_client(\"s3\") as s3:\n    await work(s3)  # the program, on this one client; each body read to its end"
        }
        "obs.checksum" => {
            return Some(aio(format!(
                "# send a checksum only where the operation needs one: the store is not AWS and refuses the one newer SDKs add unasked\n# (or AWS_REQUEST_CHECKSUM_CALCULATION=when_required in the environment)\n{}",
                client(
                    "request_checksum_calculation=\"when_required\", response_checksum_validation=\"when_required\""
                )
            )));
        }
        "obs.throttled" | "obs.throttled.rate" => {
            return Some(aio(format!(
                "# adaptive retries back off on 503 SlowDown\n{}",
                client("retries={\"mode\": \"adaptive\", \"max_attempts\": 10}")
            )));
        }
        "obs.listed" => {
            "# list the prefix once; look keys up in the result\nkeys = {o[\"Key\"] async for page in s3.get_paginator(\"list_objects_v2\").paginate(Bucket=b, Prefix=p) for o in page.get(\"Contents\", [])}"
        }
        "obs.pages" => {
            "# pages of 1,000 keys, S3's most: no MaxKeys, no PageSize\nkeys = [o[\"Key\"] async for page in s3.get_paginator(\"list_objects_v2\").paginate(Bucket=b, Prefix=p) for o in page.get(\"Contents\", [])]"
        }
        "obs.deletes" => {
            "# up to 1,000 keys a request; a key not deleted is in Errors, not raised\nfor i in range(0, len(keys), 1000):\n    out = await s3.delete_objects(Bucket=b, Delete={\"Objects\": [{\"Key\": k} for k in keys[i:i + 1000]], \"Quiet\": True})\n    if out.get(\"Errors\"):\n        raise RuntimeError(f\"not deleted: {out['Errors']}\")"
        }
        "obs.rmw" | "obs.rmw.log" | "obs.rmw.one" => {
            "# write back only over what was read: another writer's change fails it (412), not lost\nobj = await s3.get_object(Bucket=b, Key=k)\nwas = await obj[\"Body\"].read()\nawait s3.put_object(Bucket=b, Key=k, Body=changed(was), IfMatch=obj[\"ETag\"])  # on 412, read again"
        }
        "obs.polled" => {
            r##"# back off between tries (1 s, doubling, up to a minute) until your loop's own deadline
# (`deadline`, in seconds: its tries times its wait): fewer requests, not less time (it may
# see the key a wait late); better, an event from its writer
import asyncio, time
from botocore.exceptions import ClientError
wait, until = 1, time.monotonic() + deadline
while True:
    try:
        await s3.head_object(Bucket=b, Key=k)
        break
    except ClientError as e:
        if e.response["Error"]["Code"] != "404" or time.monotonic() > until:
            raise
        await asyncio.sleep(wait)
        wait = min(wait * 2, 60)"##
        }
        "obs.small.parts" => {
            "# one PUT under 64 MB, not an upload in parts\nfrom pathlib import Path\nawait s3.put_object(Bucket=b, Key=k, Body=Path(path).read_bytes())"
        }
        "obs.crawl" => {
            "# one manifest names the files: read it, not every prefix (or the table's metadata: Iceberg, Delta)\nimport json\nobj = await s3.get_object(Bucket=b, Key=f\"{prefix}_manifest.json\")\nfiles = json.loads(await obj[\"Body\"].read())"
        }
        "obs.copied" => {
            "# the store copies it: its bytes never leave it (up to 5 GB; larger, upload_part_copy)\nawait s3.copy_object(CopySource={\"Bucket\": b, \"Key\": k}, Bucket=b, Key=key)"
        }
        "obs.rewritten" => {
            r##"# keep a hash of what was last written of each key, and write only what differs
import hashlib
wrote = {}
async def write(key, body):
    was = hashlib.sha256(body).digest()
    if wrote.get(key) != was:
        await s3.put_object(Bucket=b, Key=key, Body=body)
        wrote[key] = was"##
        }
        "obs.unread" => {
            r##"# HEAD for what the object is; for a part of it, a GET of those bytes alone
size = (await s3.head_object(Bucket=b, Key=k))["ContentLength"]
obj = await s3.get_object(Bucket=b, Key=k, Range=f"bytes={start}-{end}")
part = await obj["Body"].read()"##
        }
        _ => return None,
    };
    Some(aio(code))
}

/// [`super::cached`]'s.
pub(super) fn cached(what: &str, range: bool, rewritten: bool) -> Fix {
    let (args, at, asked) = match range {
        false => ("key", "key", ""),
        true => (
            "key, start, end",
            "(key, start, end)",
            ", Range=f\"bytes={start}-{end}\"",
        ),
    };
    let name = if range { "read_range" } else { "read" };
    let mut code = format!(
        "# {what}\nkept = {{}}\nasync def {name}({args}):\n    if {at} not in kept:\n        obj = await s3.get_object(Bucket=b, Key=key{asked})\n        kept[{args}] = await obj[\"Body\"].read()\n    return kept[{args}]"
    );
    if rewritten {
        code.push_str("\nasync def write(key, body):\n    await s3.put_object(Bucket=b, Key=key, Body=body)\n");
        code.push_str(match range {
            false => "    kept.pop(key, None)  # after a delete or a copy onto it too",
            true => "    for at in [at for at in kept if at[0] == key]:  # after a delete or a copy onto it too\n        del kept[at]",
        });
    }
    aio(code)
}

/// [`super::kept_a_minute`]'s.
pub(super) fn kept_a_minute(what: &str) -> Fix {
    aio(format!(
        "# {what}\nimport time\nkept = {{}}\nasync def read(key, seconds=60):\n    until, body = kept.get(key, (0, None))\n    if body is None or time.monotonic() >= until:\n        obj = await s3.get_object(Bucket=b, Key=key)\n        body = await obj[\"Body\"].read()\n        kept[key] = (time.monotonic() + seconds, body)\n    return body"
    ))
}

/// [`super::packed`]'s.
pub(super) fn packed(head: &str, write: bool, media: bool) -> Fix {
    let code = match (write, media) {
        (true, false) => {
            r##"import json
body = "\n".join(json.dumps(e) for e in batch).encode()
await s3.put_object(Bucket=b, Key=f"{prefix}{batch_id}.jsonl", Body=body)"##
        }
        (true, true) => {
            r##"import io, tarfile
body = io.BytesIO()
with tarfile.open(fileobj=body, mode="w") as tar:
    for name, path in files:
        tar.add(path, arcname=name)
await s3.put_object(Bucket=b, Key=f"{prefix}{batch_id}.tar", Body=body.getvalue())"##
        }
        (false, false) => {
            r##"import json
obj = await s3.get_object(Bucket=b, Key=f"{prefix}{batch_id}.jsonl")
records = [json.loads(line) for line in (await obj["Body"].read()).splitlines() if line]"##
        }
        (false, true) => {
            r##"import io, tarfile
obj = await s3.get_object(Bucket=b, Key=f"{prefix}{batch_id}.tar")
tar = tarfile.open(fileobj=io.BytesIO(await obj["Body"].read()))  # each member a file"##
        }
    };
    aio(format!("# {head}\n{code}"))
}

/// [`super::at_once`]'s: tasks, eight of them asking at a time.
pub(super) fn at_once(head: &str, op: &str, rounds: Option<(&str, &str)>) -> Fix {
    let ask = match op {
        "LIST" => {
            "return [o async for page in s3.get_paginator(\"list_objects_v2\").paginate(Bucket=b, Prefix=k) for o in page.get(\"Contents\", [])]"
        }
        "PUT" => "return await s3.put_object(Bucket=b, Key=k, Body=bodies[k])",
        "HEAD" => "return await s3.head_object(Bucket=b, Key=k)",
        "DELETE" => "return await s3.delete_object(Bucket=b, Key=k)",
        _ => {
            "obj = await s3.get_object(Bucket=b, Key=k)\n        return await obj[\"Body\"].read()"
        }
    };
    let each = if op == "LIST" { "prefixes" } else { "keys" };
    let start = "import asyncio\neight = asyncio.Semaphore(8)";
    let code = match rounds {
        None => format!(
            "{start}\nasync def one(k):\n    async with eight:\n        {ask}\nresults = await asyncio.gather(*(one(k) for k in {each}))"
        ),
        Some((each, all)) => {
            let (args, given) = match each {
                "bodies" => ("k, bodies", "k, bodies"),
                _ => ("k", "k"),
            };
            format!(
                "{start}\nasync def one({args}):\n    async with eight:\n        {ask}\nfor {each} in {all}:  # a round: each key in it once\n    results = await asyncio.gather(*(one({given}) for k in {each}))"
            )
        }
    };
    aio(format!("# {head}\n{code}"))
}

/// [`super::parts_at_once`]'s.
pub(super) fn parts_at_once(head: &str, with: &str) -> Fix {
    aio(format!(
        r##"# {head}; {with}
import asyncio
eight = asyncio.Semaphore(8)
async def upload(n):  # part numbers start at 1
    async with eight:
        out = await s3.upload_part(Bucket=b, Key=key, UploadId=upload_id, PartNumber=n, Body=chunks[n - 1])
    return {{"PartNumber": n, "ETag": out["ETag"]}}
parts = await asyncio.gather(*(upload(n) for n in range(1, len(chunks) + 1)))
await s3.complete_multipart_upload(Bucket=b, Key=key, UploadId=upload_id, MultipartUpload={{"Parts": parts}})"##
    ))
}
