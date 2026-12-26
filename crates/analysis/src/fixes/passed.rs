//! The fixes for what a program takes for granted of names, times and order
//! ([`crate::detect`]'s `passed`, 48.0): each in boto3, aiobotocore, Java,
//! Go, JavaScript and the AWS SDK for Rust.

use super::{ASYNCIO, Fix, RUST_AWS, f};

pub(super) fn for_key(key: &str) -> Vec<Fix> {
    match key {
        "obs.clockkeys" => vec![
            f(
                "python",
                r##"# a name no other write has: the time to order them, and an id beside it; IfNoneMatch refuses a second of one name
import uuid
from datetime import datetime, timezone
key = f"{prefix}{datetime.now(timezone.utc):%H%M%S}-{uuid.uuid4().hex}.json"
s3.put_object(Bucket=b, Key=key, Body=body, IfNoneMatch="*")"##,
            ),
            f(
                ASYNCIO,
                r##"# a name no other write has: the time to order them, and an id beside it; IfNoneMatch refuses a second of one name
import uuid
from datetime import datetime, timezone
key = f"{prefix}{datetime.now(timezone.utc):%H%M%S}-{uuid.uuid4().hex}.json"
await s3.put_object(Bucket=b, Key=key, Body=body, IfNoneMatch="*")"##,
            ),
            f(
                "java",
                r##"// a name no other write has: the time to order them, and an id beside it; ifNoneMatch refuses a second of one name
String name = prefix + Instant.now().getEpochSecond() + "-" + UUID.randomUUID() + ".json";
s3.putObject(r -> r.bucket(b).key(name).ifNoneMatch("*"), RequestBody.fromBytes(body));"##,
            ),
            f(
                "go",
                r##"// a name no other write has: the time in nanoseconds to order them, and a random part beside it; IfNoneMatch refuses a second of one name
name := fmt.Sprintf("%s%d-%08x.json", prefix, time.Now().UnixNano(), rand.Uint32())
_, err := s3c.PutObject(ctx, &s3.PutObjectInput{Bucket: &b, Key: &name, Body: bytes.NewReader(body), IfNoneMatch: aws.String("*")})
if err != nil {
    return err
}"##,
            ),
            f(
                "js",
                r##"// a name no other write has: the time to order them, and an id beside it; IfNoneMatch refuses a second of one name
const name = `${prefix}${Date.now()}-${crypto.randomUUID()}.json`;
await s3.send(new PutObjectCommand({ Bucket: b, Key: name, Body: body, IfNoneMatch: "*" }));"##,
            ),
            f(
                RUST_AWS,
                r##"// a name no other write has: the time to the nanosecond to order them, and the process beside it; if_none_match refuses a second of one name
let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
let name = format!("{prefix}{at}-{}.json", std::process::id());
s3.put_object().bucket(b).key(name).if_none_match("*").body(body.into()).send().await?;"##,
            ),
        ],
        "obs.nameorder" => vec![
            f(
                "python",
                r##"# names sort by their characters (v10 before v9): take the number out, or write it with leading zeros (v{n:06})
import re
keys = [o["Key"] for page in s3.get_paginator("list_objects_v2").paginate(Bucket=b, Prefix=p) for o in page.get("Contents", [])]
newest = max(keys, key=lambda key: int((re.findall(r"\d+", key) or [-1])[-1]))"##,
            ),
            f(
                ASYNCIO,
                r##"# names sort by their characters (v10 before v9): take the number out, or write it with leading zeros (v{n:06})
import re
keys = [o["Key"] async for page in s3.get_paginator("list_objects_v2").paginate(Bucket=b, Prefix=p) for o in page.get("Contents", [])]
newest = max(keys, key=lambda key: int((re.findall(r"\d+", key) or [-1])[-1]))"##,
            ),
            f(
                "java",
                r##"// names sort by their characters (v10 before v9): take the number out, or write it with leading zeros (%06d)
Function<String, Long> number = name -> Long.parseLong(name.replaceAll("^.*?(\\d+)\\D*$", "$1"));
String newest = s3.listObjectsV2Paginator(r -> r.bucket(b).prefix(p)).contents().stream().map(S3Object::key).max(Comparator.comparing(number)).orElseThrow();"##,
            ),
            f(
                "go",
                r##"// names sort by their characters (v10 before v9): take the number out, or write it with leading zeros (%06d)
digits := regexp.MustCompile(`\d+`)
newest, top := "", -1
for _, k := range keys {
    all := digits.FindAllString(k, -1)
    if len(all) == 0 {
        continue
    }
    if n, err := strconv.Atoi(all[len(all)-1]); err == nil && n > top {
        newest, top = k, n
    }
}"##,
            ),
            f(
                "js",
                r##"// names sort by their characters (v10 before v9): take the number out, or write it with leading zeros (padStart(6, "0"))
const number = (name) => Number(name.match(/\d+/g)?.at(-1) ?? -1);
const newest = keys.reduce((a, c) => (number(c) > number(a) ? c : a));"##,
            ),
            f(
                RUST_AWS,
                r##"// names sort by their characters (v10 before v9): take the number out, or write it with leading zeros ({n:06})
let number = |name: &str| -> Option<u64> {
    name.split(|c: char| !c.is_ascii_digit()).filter(|d| !d.is_empty()).next_back()?.parse().ok()
};
let newest = keys.iter().max_by_key(|key| number(key));"##,
            ),
        ],
        "obs.raced" => vec![
            f(
                "python",
                r##"# let the store look and write in one: IfNoneMatch="*" writes only where nothing is, and 412 says it is taken
from botocore.exceptions import ClientError
try:
    s3.put_object(Bucket=b, Key=k, Body=body, IfNoneMatch="*")
    taken = False
except ClientError as e:
    if e.response["Error"]["Code"] not in ("PreconditionFailed", "ConditionalRequestConflict"):
        raise
    taken = True  # another wrote it first"##,
            ),
            f(
                ASYNCIO,
                r##"# let the store look and write in one: IfNoneMatch="*" writes only where nothing is, and 412 says it is taken
from botocore.exceptions import ClientError
try:
    await s3.put_object(Bucket=b, Key=k, Body=body, IfNoneMatch="*")
    taken = False
except ClientError as e:
    if e.response["Error"]["Code"] not in ("PreconditionFailed", "ConditionalRequestConflict"):
        raise
    taken = True  # another wrote it first"##,
            ),
            f(
                "java",
                r##"// let the store look and write in one: ifNoneMatch("*") writes only where nothing is, and 412 says it is taken
boolean taken = false;
try {
    s3.putObject(r -> r.bucket(b).key(k).ifNoneMatch("*"), RequestBody.fromBytes(body));
} catch (S3Exception e) {
    if (e.statusCode() != 412 && e.statusCode() != 409) throw e;
    taken = true; // another wrote it first
}"##,
            ),
            f(
                "go",
                r##"// let the store look and write in one: IfNoneMatch "*" writes only where nothing is, and 412 says it is taken
_, err := s3c.PutObject(ctx, &s3.PutObjectInput{Bucket: &b, Key: &k, Body: bytes.NewReader(body), IfNoneMatch: aws.String("*")})
var answer *awshttp.ResponseError
taken := errors.As(err, &answer) && (answer.HTTPStatusCode() == 412 || answer.HTTPStatusCode() == 409) // another wrote it first
if err != nil && !taken {
    return err
}"##,
            ),
            f(
                "js",
                r##"// let the store look and write in one: IfNoneMatch "*" writes only where nothing is, and 412 says it is taken
let taken = false;
try {
  await s3.send(new PutObjectCommand({ Bucket: b, Key: k, Body: body, IfNoneMatch: "*" }));
} catch (e) {
  if (![409, 412].includes(e.$metadata?.httpStatusCode)) throw e;
  taken = true; // another wrote it first
}"##,
            ),
            f(
                RUST_AWS,
                r##"// let the store look and write in one: if_none_match("*") writes only where nothing is, and 412 says it is taken
let taken = match s3.put_object().bucket(b).key(k).if_none_match("*").body(body.into()).send().await {
    Ok(_) => false,
    Err(e) if e.raw_response().is_some_and(|r| matches!(r.status().as_u16(), 409 | 412)) => true, // another wrote it first
    Err(e) => return Err(e.into()),
};"##,
            ),
        ],
        "obs.passedover" => vec![
            f(
                "python",
                r##"# go on from what was done, not from the time it was done: what comes while a round is at work is older than its end
done = set(keys)  # those the rounds before finished, kept with their results
found = [o["Key"] for page in s3.get_paginator("list_objects_v2").paginate(Bucket=b, Prefix=p) for o in page.get("Contents", [])]
new = [key for key in found if key not in done]"##,
            ),
            f(
                ASYNCIO,
                r##"# go on from what was done, not from the time it was done: what comes while a round is at work is older than its end
done = set(keys)  # those the rounds before finished, kept with their results
found = [o["Key"] async for page in s3.get_paginator("list_objects_v2").paginate(Bucket=b, Prefix=p) for o in page.get("Contents", [])]
new = [key for key in found if key not in done]"##,
            ),
            f(
                "java",
                r##"// go on from what was done, not from the time it was done: what comes while a round is at work is older than its end
Set<String> done = new HashSet<>(keys); // those the rounds before finished, kept with their results
List<String> fresh = s3.listObjectsV2Paginator(r -> r.bucket(b).prefix(p)).contents().stream().map(S3Object::key).filter(found -> !done.contains(found)).toList();"##,
            ),
            f(
                "go",
                r##"// go on from what was done, not from the time it was done: what comes while a round is at work is older than its end
done := map[string]bool{} // those the rounds before finished, kept with their results
for _, k := range keys {
    done[k] = true
}
var fresh []string
for pages := s3.NewListObjectsV2Paginator(s3c, &s3.ListObjectsV2Input{Bucket: &b, Prefix: &prefix}); pages.HasMorePages(); {
    page, err := pages.NextPage(ctx)
    if err != nil {
        return err
    }
    for _, o := range page.Contents {
        if !done[*o.Key] {
            fresh = append(fresh, *o.Key)
        }
    }
}"##,
            ),
            f(
                "js",
                r##"// go on from what was done, not from the time it was done: what comes while a round is at work is older than its end
const done = new Set(keys); // those the rounds before finished, kept with their results
const fresh = [];
for await (const page of paginateListObjectsV2({ client: s3 }, { Bucket: b, Prefix: p })) {
  fresh.push(...(page.Contents ?? []).map((o) => o.Key).filter((found) => !done.has(found)));
}"##,
            ),
            f(
                RUST_AWS,
                r##"// go on from what was done, not from the time it was done: what comes while a round is at work is older than its end
let done: HashSet<&str> = keys.iter().map(String::as_str).collect(); // those the rounds before finished, kept with their results
let mut fresh = Vec::new();
let mut pages = s3.list_objects_v2().bucket(b).prefix(p).into_paginator().send();
while let Some(page) = pages.try_next().await? {
    fresh.extend(page.contents().iter().filter_map(|o| o.key()).filter(|k| !done.contains(k)).map(str::to_owned));
}"##,
            ),
        ],
        "obs.movedfirst" => vec![
            f(
                "python",
                r##"# write what is made of it first; move it away last, once that is there (a run started again does it over, to the same name)
s3.put_object(Bucket=b, Key=out, Body=body)
s3.copy_object(Bucket=b, Key=done, CopySource={"Bucket": b, "Key": k})
s3.delete_object(Bucket=b, Key=k)"##,
            ),
            f(
                ASYNCIO,
                r##"# write what is made of it first; move it away last, once that is there (a run started again does it over, to the same name)
await s3.put_object(Bucket=b, Key=out, Body=body)
await s3.copy_object(Bucket=b, Key=done, CopySource={"Bucket": b, "Key": k})
await s3.delete_object(Bucket=b, Key=k)"##,
            ),
            f(
                "java",
                r##"// write what is made of it first; move it away last, once that is there (a run started again does it over, to the same name)
s3.putObject(r -> r.bucket(b).key(out), RequestBody.fromBytes(body));
s3.copyObject(r -> r.sourceBucket(b).sourceKey(k).destinationBucket(b).destinationKey(done));
s3.deleteObject(r -> r.bucket(b).key(k));"##,
            ),
            f(
                "go",
                r##"// write what is made of it first; move it away last, once that is there (a run started again does it over, to the same name)
if _, err := s3c.PutObject(ctx, &s3.PutObjectInput{Bucket: &b, Key: &out, Body: bytes.NewReader(body)}); err != nil {
    return err
}
if _, err := s3c.CopyObject(ctx, &s3.CopyObjectInput{Bucket: &b, Key: &done, CopySource: aws.String(b + "/" + url.PathEscape(k))}); err != nil {
    return err
}
if _, err := s3c.DeleteObject(ctx, &s3.DeleteObjectInput{Bucket: &b, Key: &k}); err != nil {
    return err
}"##,
            ),
            f(
                "js",
                r##"// write what is made of it first; move it away last, once that is there (a run started again does it over, to the same name)
await s3.send(new PutObjectCommand({ Bucket: b, Key: out, Body: body }));
await s3.send(new CopyObjectCommand({ Bucket: b, Key: done, CopySource: `${b}/${encodeURIComponent(k)}` }));
await s3.send(new DeleteObjectCommand({ Bucket: b, Key: k }));"##,
            ),
            f(
                RUST_AWS,
                r##"// write what is made of it first; move it away last, once that is there (a run started again does it over, to the same name)
s3.put_object().bucket(b).key(out).body(body.into()).send().await?;
s3.copy_object().bucket(b).key(done).copy_source(format!("{b}/{k}")).send().await?;
s3.delete_object().bucket(b).key(k).send().await?;"##,
            ),
        ],
        _ => Vec::new(),
    }
}
