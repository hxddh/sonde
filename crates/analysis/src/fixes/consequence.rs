//! The fixes for what a run did to its data ([`crate::detect`]'s
//! `consequence`, 50.0): each in boto3, aiobotocore, Java, Go, JavaScript and
//! the AWS SDK for Rust.

use super::{ASYNCIO, Fix, RUST_AWS, f};

pub(super) fn for_key(key: &str) -> Vec<Fix> {
    match key {
        "obs.nameinuse" => vec![
            f(
                "python",
                r##"# the highest number there is plus one, stored only where nothing stands: a 412 says it was taken meanwhile, so look again
import re
pages = s3.get_paginator("list_objects_v2").paginate(Bucket=b, Prefix=p)
taken = [int(n) for page in pages for o in page.get("Contents", []) for n in re.findall(r"\d+", o["Key"].removeprefix(p))[-1:]]
s3.put_object(Bucket=b, Key=f"{p}{max(taken, default=0) + 1:04}.json", Body=body, IfNoneMatch="*")"##,
            ),
            f(
                ASYNCIO,
                r##"# the highest number there is plus one, stored only where nothing stands: a 412 says it was taken meanwhile, so look again
import re
pages = s3.get_paginator("list_objects_v2").paginate(Bucket=b, Prefix=p)
taken = [int(n) async for page in pages for o in page.get("Contents", []) for n in re.findall(r"\d+", o["Key"].removeprefix(p))[-1:]]
await s3.put_object(Bucket=b, Key=f"{p}{max(taken, default=0) + 1:04}.json", Body=body, IfNoneMatch="*")"##,
            ),
            f(
                "java",
                r##"// the highest number there is plus one, stored only where nothing stands: a 412 says it was taken meanwhile, so look again
int next = 1 + s3.listObjectsV2Paginator(r -> r.bucket(b).prefix(p)).contents().stream()
    .map(o -> o.key().substring(p.length()).replaceAll("\\D", "")).filter(n -> !n.isEmpty()).mapToInt(Integer::parseInt).max().orElse(0);
s3.putObject(r -> r.bucket(b).key(p + String.format("%04d.json", next)).ifNoneMatch("*"), RequestBody.fromBytes(body));"##,
            ),
            f(
                "go",
                r##"// the highest number there is plus one, stored only where nothing stands: a 412 says it was taken meanwhile, so look again
last := 0
for pages := s3.NewListObjectsV2Paginator(s3c, &s3.ListObjectsV2Input{Bucket: &b, Prefix: &prefix}); pages.HasMorePages(); {
    page, err := pages.NextPage(ctx)
    if err != nil {
        return err
    }
    for _, o := range page.Contents {
        n, _ := strconv.Atoi(strings.TrimSuffix(strings.TrimPrefix(*o.Key, prefix), ".json"))
        last = max(last, n)
    }
}
next := fmt.Sprintf("%s%04d.json", prefix, last+1)
if _, err := s3c.PutObject(ctx, &s3.PutObjectInput{Bucket: &b, Key: &next, Body: bytes.NewReader(body), IfNoneMatch: aws.String("*")}); err != nil {
    return err
}"##,
            ),
            f(
                "js",
                r##"// the highest number there is plus one, stored only where nothing stands: a 412 says it was taken meanwhile, so look again
let last = 0;
for await (const page of paginateListObjectsV2({ client: s3 }, { Bucket: b, Prefix: p })) {
  for (const o of page.Contents ?? []) last = Math.max(last, Number(o.Key.slice(p.length).match(/\d+/)?.[0] ?? 0));
}
await s3.send(new PutObjectCommand({ Bucket: b, Key: `${p}${String(last + 1).padStart(4, "0")}.json`, Body: body, IfNoneMatch: "*" }));"##,
            ),
            f(
                RUST_AWS,
                r##"// the highest number there is plus one, stored only where nothing stands: a 412 says it was taken meanwhile, so look again
let mut last = 0u64;
let mut pages = s3.list_objects_v2().bucket(b).prefix(p).into_paginator().send();
while let Some(page) = pages.next().await {
    for o in page?.contents() {
        let name = o.key().unwrap_or_default().trim_start_matches(p).trim_end_matches(".json");
        last = last.max(name.parse().unwrap_or(0));
    }
}
s3.put_object().bucket(b).key(format!("{p}{:04}.json", last + 1)).if_none_match("*").body(body.into()).send().await?;"##,
            ),
        ],
        "obs.staleround" => vec![
            f(
                "python",
                r##"# a folder for each round: who waits for its parts counts those of this round alone
import uuid
parts = f"{p}{uuid.uuid4()}/"  # or the round's date
for name, data in bodies.items():
    s3.put_object(Bucket=b, Key=parts + name, Body=data)
there = s3.list_objects_v2(Bucket=b, Prefix=parts).get("Contents", [])
whole = {o["Key"].removeprefix(parts) for o in there} >= bodies.keys()"##,
            ),
            f(
                ASYNCIO,
                r##"# a folder for each round: who waits for its parts counts those of this round alone
import uuid
parts = f"{p}{uuid.uuid4()}/"  # or the round's date
for name, data in bodies.items():
    await s3.put_object(Bucket=b, Key=parts + name, Body=data)
pages = s3.get_paginator("list_objects_v2").paginate(Bucket=b, Prefix=parts)
there = {o["Key"].removeprefix(parts) async for page in pages for o in page.get("Contents", [])}
whole = there >= bodies.keys()"##,
            ),
            f(
                "java",
                r##"// a folder for each round: who waits for its parts counts those of this round alone
String parts = p + UUID.randomUUID() + "/"; // or the round's date
bodies.forEach((part, data) -> s3.putObject(r -> r.bucket(b).key(parts + part), RequestBody.fromBytes(data)));
boolean whole = s3.listObjectsV2Paginator(r -> r.bucket(b).prefix(parts)).contents().stream().count() == bodies.size();"##,
            ),
            f(
                "go",
                r##"// a folder for each round: who waits for its parts counts those of this round alone
parts := prefix + batchID + "/" // the round's date, or its id
for part, data := range bodies {
    if _, err := s3c.PutObject(ctx, &s3.PutObjectInput{Bucket: &b, Key: aws.String(parts + part), Body: bytes.NewReader(data)}); err != nil {
        return err
    }
}
page, err := s3c.ListObjectsV2(ctx, &s3.ListObjectsV2Input{Bucket: &b, Prefix: &parts})
if err != nil {
    return err
}
whole := int(*page.KeyCount) == len(bodies)
_ = whole"##,
            ),
            f(
                "js",
                r##"// a folder for each round: who waits for its parts counts those of this round alone
const parts = `${p}${batchId}/`; // the round's date, or its id
await Promise.all(Object.entries(bodies).map(([part, Body]) => s3.send(new PutObjectCommand({ Bucket: b, Key: parts + part, Body }))));
let there = 0;
for await (const page of paginateListObjectsV2({ client: s3 }, { Bucket: b, Prefix: parts })) there += page.KeyCount ?? 0;
const whole = there === Object.keys(bodies).length;"##,
            ),
            f(
                RUST_AWS,
                r##"// a folder for each round: who waits for its parts counts those of this round alone
let parts = format!("{p}{batch_id}/"); // the round's date, or its id
for (part, data) in bodies {
    s3.put_object().bucket(b).key(format!("{parts}{part}")).body(data.clone().into()).send().await?;
}
let there = s3.list_objects_v2().bucket(b).prefix(&parts).send().await?.key_count().unwrap_or(0);
let whole = there as usize == bodies.len();"##,
            ),
        ],
        "obs.ownoutput" => vec![
            f(
                "python",
                r##"# results under a prefix of their own, which no listing of the inputs names
s3.put_object(Bucket=b, Key="made/" + k, Body=body)"##,
            ),
            f(
                ASYNCIO,
                r##"# results under a prefix of their own, which no listing of the inputs names
await s3.put_object(Bucket=b, Key="made/" + k, Body=body)"##,
            ),
            f(
                "java",
                r##"// results under a prefix of their own, which no listing of the inputs names
s3.putObject(r -> r.bucket(b).key("made/" + k), RequestBody.fromBytes(body));"##,
            ),
            f(
                "go",
                r##"// results under a prefix of their own, which no listing of the inputs names
if _, err := s3c.PutObject(ctx, &s3.PutObjectInput{Bucket: &b, Key: aws.String("made/" + k), Body: bytes.NewReader(body)}); err != nil {
    return err
}"##,
            ),
            f(
                "js",
                r##"// results under a prefix of their own, which no listing of the inputs names
await s3.send(new PutObjectCommand({ Bucket: b, Key: "made/" + k, Body: body }));"##,
            ),
            f(
                RUST_AWS,
                r##"// results under a prefix of their own, which no listing of the inputs names
s3.put_object().bucket(b).key(format!("made/{k}")).body(body.into()).send().await?;"##,
            ),
        ],
        "obs.misspelt" => vec![
            f(
                "python",
                r##"# an event's key is percent-encoded, a space as +: undo it once, before the key is used
from urllib.parse import unquote_plus
r = s3.get_object(Bucket=b, Key=unquote_plus(k))"##,
            ),
            f(
                ASYNCIO,
                r##"# an event's key is percent-encoded, a space as +: undo it once, before the key is used
from urllib.parse import unquote_plus
r = await s3.get_object(Bucket=b, Key=unquote_plus(k))"##,
            ),
            f(
                "java",
                r##"// an event's key is percent-encoded, a space as +: undo it once, before the key is used
String real = java.net.URLDecoder.decode(k, StandardCharsets.UTF_8);
byte[] read = s3.getObjectAsBytes(r -> r.bucket(b).key(real)).asByteArray();"##,
            ),
            f(
                "go",
                r##"// an event's key is percent-encoded, a space as +: undo it once, before the key is used
real, err := url.QueryUnescape(k)
if err != nil {
    return err
}
read, err := s3c.GetObject(ctx, &s3.GetObjectInput{Bucket: &b, Key: &real})
if err != nil {
    return err
}
defer read.Body.Close()"##,
            ),
            f(
                "js",
                r##"// an event's key is percent-encoded, a space as +: undo it once, before the key is used
const real = decodeURIComponent(k.replaceAll("+", " "));
const read = await s3.send(new GetObjectCommand({ Bucket: b, Key: real }));"##,
            ),
            f(
                RUST_AWS,
                r##"// an event's key is percent-encoded, a space as +: undo it once, before the key is used (percent-encoding)
let spaced = k.replace('+', " ");
let real = percent_encoding::percent_decode_str(&spaced).decode_utf8()?;
let read = s3.get_object().bucket(b).key(real).send().await?;"##,
            ),
        ],
        "obs.deletedinuse" => vec![
            f(
                "python",
                r##"# the set before stays for whoever is reading it: delete what has been out of use for a day
from datetime import datetime, timedelta, timezone
before = datetime.now(timezone.utc) - timedelta(days=1)
pages = s3.get_paginator("list_objects_v2").paginate(Bucket=b, Prefix=p)
old = [o["Key"] for page in pages for o in page.get("Contents", []) if o["LastModified"] < before and o["Key"] not in keys]
for i in range(0, len(old), 1000):
    out = s3.delete_objects(Bucket=b, Delete={"Objects": [{"Key": k} for k in old[i:i + 1000]], "Quiet": True})
    if out.get("Errors"):
        raise RuntimeError(f"not deleted: {out['Errors']}")"##,
            ),
            f(
                ASYNCIO,
                r##"# the set before stays for whoever is reading it: delete what has been out of use for a day
from datetime import datetime, timedelta, timezone
before = datetime.now(timezone.utc) - timedelta(days=1)
pages = s3.get_paginator("list_objects_v2").paginate(Bucket=b, Prefix=p)
old = [o["Key"] async for page in pages for o in page.get("Contents", []) if o["Key"] not in keys and o["LastModified"] < before]
for i in range(0, len(old), 1000):
    out = await s3.delete_objects(Bucket=b, Delete={"Objects": [{"Key": k} for k in old[i:i + 1000]], "Quiet": True})
    if out.get("Errors"):
        raise RuntimeError(f"not deleted: {out['Errors']}")"##,
            ),
            f(
                "java",
                r##"// the set before stays for whoever is reading it: delete what has been out of use for a day
Instant before = Instant.now().minus(Duration.ofDays(1));
List<ObjectIdentifier> old = s3.listObjectsV2Paginator(r -> r.bucket(b).prefix(p)).contents().stream()
    .filter(o -> o.lastModified().isBefore(before) && !keys.contains(o.key())).map(o -> ObjectIdentifier.builder().key(o.key()).build()).toList();
for (int i = 0; i < old.size(); i += 1000) {
    List<ObjectIdentifier> ids = old.subList(i, Math.min(i + 1000, old.size()));
    DeleteObjectsResponse out = s3.deleteObjects(r -> r.bucket(b).delete(d -> d.objects(ids).quiet(true)));
    if (!out.errors().isEmpty()) throw new IllegalStateException("not deleted: " + out.errors());
}"##,
            ),
            f(
                "go",
                r##"// the set before stays for whoever is reading it: delete what has been out of use for a day
before, used := time.Now().Add(-24*time.Hour), map[string]bool{}
for _, key := range keys {
    used[key] = true
}
for pages := s3.NewListObjectsV2Paginator(s3c, &s3.ListObjectsV2Input{Bucket: &b, Prefix: &prefix}); pages.HasMorePages(); {
    page, err := pages.NextPage(ctx)
    if err != nil {
        return err
    }
    var old []types.ObjectIdentifier
    for _, o := range page.Contents {
        if o.LastModified.Before(before) && !used[*o.Key] {
            old = append(old, types.ObjectIdentifier{Key: o.Key})
        }
    }
    if len(old) == 0 {
        continue
    }
    out, err := s3c.DeleteObjects(ctx, &s3.DeleteObjectsInput{Bucket: &b, Delete: &types.Delete{Objects: old, Quiet: aws.Bool(true)}})
    if err != nil {
        return err
    }
    if len(out.Errors) > 0 {
        return fmt.Errorf("%d not deleted", len(out.Errors))
    }
}"##,
            ),
            f(
                "js",
                r##"// the set before stays for whoever is reading it: delete what has been out of use for a day
const before = Date.now() - 24 * 3600 * 1000;
for await (const page of paginateListObjectsV2({ client: s3 }, { Bucket: b, Prefix: p })) {
  const old = (page.Contents ?? []).filter((o) => o.LastModified.getTime() < before && !keys.includes(o.Key));
  if (!old.length) continue;
  const { Errors } = await s3.send(new DeleteObjectsCommand({ Bucket: b, Delete: { Objects: old.map((o) => ({ Key: o.Key })), Quiet: true } }));
  if (Errors?.length) throw new Error(`${Errors.length} not deleted`);
}"##,
            ),
            f(
                RUST_AWS,
                r##"// the set before stays for whoever is reading it: delete what has been out of use for a day
let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs() as i64;
let mut pages = s3.list_objects_v2().bucket(b).prefix(p).into_paginator().send();
while let Some(page) = pages.next().await {
    for o in page?.contents() {
        let name = o.key().unwrap_or_default().to_string();
        if o.last_modified().is_some_and(|t| t.secs() < now - 86_400) && !keys.contains(&name) {
            s3.delete_object().bucket(b).key(name).send().await?;
        }
    }
}"##,
            ),
        ],
        "obs.tagslost" => vec![
            f(
                "python",
                r##"# a set of tags takes the place of the one before: read them, change the one, put them all
tags = {t["Key"]: t["Value"] for t in s3.get_object_tagging(Bucket=b, Key=k).get("TagSet", [])}
tags["kind"] = "invoice"
s3.put_object_tagging(Bucket=b, Key=k, Tagging={"TagSet": [{"Key": t, "Value": v} for t, v in tags.items()]})"##,
            ),
            f(
                ASYNCIO,
                r##"# a set of tags takes the place of the one before: read them, change the one, put them all
tags = {t["Key"]: t["Value"] for t in (await s3.get_object_tagging(Bucket=b, Key=k)).get("TagSet", [])}
tags["kind"] = "invoice"
await s3.put_object_tagging(Bucket=b, Key=k, Tagging={"TagSet": [{"Key": t, "Value": v} for t, v in tags.items()]})"##,
            ),
            f(
                "java",
                r##"// a set of tags takes the place of the one before: read them, change the one, put them all
Map<String, String> tags = new TreeMap<>();
s3.getObjectTagging(r -> r.bucket(b).key(k)).tagSet().forEach(t -> tags.put(t.key(), t.value()));
tags.put("kind", "invoice");
List<Tag> all = tags.entrySet().stream().map(t -> Tag.builder().key(t.getKey()).value(t.getValue()).build()).toList();
s3.putObjectTagging(r -> r.bucket(b).key(k).tagging(t -> t.tagSet(all)));"##,
            ),
            f(
                "go",
                r##"// a set of tags takes the place of the one before: read them, change the one, put them all
had, err := s3c.GetObjectTagging(ctx, &s3.GetObjectTaggingInput{Bucket: &b, Key: &k})
if err != nil {
    return err
}
tags := []types.Tag{{Key: aws.String("kind"), Value: aws.String("invoice")}}
for _, t := range had.TagSet {
    if *t.Key != "kind" {
        tags = append(tags, t)
    }
}
if _, err := s3c.PutObjectTagging(ctx, &s3.PutObjectTaggingInput{Bucket: &b, Key: &k, Tagging: &types.Tagging{TagSet: tags}}); err != nil {
    return err
}"##,
            ),
            f(
                "js",
                r##"// a set of tags takes the place of the one before: read them, change the one, put them all
import { GetObjectTaggingCommand, PutObjectTaggingCommand } from "@aws-sdk/client-s3";
const { TagSet = [] } = await s3.send(new GetObjectTaggingCommand({ Bucket: b, Key: k }));
const tags = [...TagSet.filter((t) => t.Key !== "kind"), { Key: "kind", Value: "invoice" }];
await s3.send(new PutObjectTaggingCommand({ Bucket: b, Key: k, Tagging: { TagSet: tags } }));"##,
            ),
            f(
                RUST_AWS,
                r##"// a set of tags takes the place of the one before: read them, change the one, put them all
use aws_sdk_s3::types::{Tag, Tagging};
let had = s3.get_object_tagging().bucket(b).key(k).send().await?;
let mut tags: Vec<Tag> = had.tag_set().iter().filter(|t| t.key() != "kind").cloned().collect();
tags.push(Tag::builder().key("kind").value("invoice").build()?);
s3.put_object_tagging().bucket(b).key(k).tagging(Tagging::builder().set_tag_set(Some(tags)).build()?).send().await?;"##,
            ),
        ],
        "obs.renewed" => vec![
            f(
                "python",
                r##"# the newest by the version its name says, its parts compared as numbers; a copy onto itself changes LastModified, not the name
import re
newest = max(keys, key=lambda k: [int(n) for n in re.findall(r"\d+", k)])
r = s3.get_object(Bucket=b, Key=newest)"##,
            ),
            f(
                ASYNCIO,
                r##"# the newest by the version its name says, its parts compared as numbers; a copy onto itself changes LastModified, not the name
import re
newest = max(keys, key=lambda k: [int(n) for n in re.findall(r"\d+", k)])
r = await s3.get_object(Bucket=b, Key=newest)"##,
            ),
            f(
                "java",
                r##"// a pointer that names the one in force, written with each release: a copy onto itself changes LastModified, not that
s3.putObject(r -> r.bucket(b).key(p + "current"), RequestBody.fromString(k));
String current = s3.getObjectAsBytes(r -> r.bucket(b).key(p + "current")).asUtf8String();
byte[] read = s3.getObjectAsBytes(r -> r.bucket(b).key(current)).asByteArray();"##,
            ),
            f(
                "go",
                r##"// a pointer that names the one in force, written with each release: a copy onto itself changes LastModified, not that
pointer := prefix + "current"
if _, err := s3c.PutObject(ctx, &s3.PutObjectInput{Bucket: &b, Key: &pointer, Body: strings.NewReader(k)}); err != nil {
    return err
}
said, err := s3c.GetObject(ctx, &s3.GetObjectInput{Bucket: &b, Key: &pointer})
if err != nil {
    return err
}
defer said.Body.Close()
current, err := io.ReadAll(said.Body)
if err != nil {
    return err
}
read, err := s3c.GetObject(ctx, &s3.GetObjectInput{Bucket: &b, Key: aws.String(string(current))})
if err != nil {
    return err
}
defer read.Body.Close()"##,
            ),
            f(
                "js",
                r##"// the newest by the version its name says, compared as numbers; a copy onto itself changes LastModified, not the name
const newest = [...keys].sort((x, y) => x.localeCompare(y, "en", { numeric: true })).at(-1);
const read = await s3.send(new GetObjectCommand({ Bucket: b, Key: newest }));"##,
            ),
            f(
                RUST_AWS,
                r##"// the newest by the version its name says, its parts compared as numbers; a copy onto itself changes LastModified, not the name
let numbers = |k: &String| -> Vec<u64> { k.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect() };
if let Some(newest) = keys.iter().max_by_key(|k| numbers(k)) {
    let read = s3.get_object().bucket(b).key(newest).send().await?;
}"##,
            ),
        ],
        "obs.notstored" => vec![
            f(
                "python",
                r##"# a 412 says something stands there, not that it is this: read it, put the two together, and write on its ETag
from botocore.exceptions import ClientError
try:
    s3.put_object(Bucket=b, Key=k, Body=body, IfNoneMatch="*")
except ClientError as e:
    if e.response["Error"]["Code"] != "PreconditionFailed":
        raise
    there = s3.get_object(Bucket=b, Key=k)
    s3.put_object(Bucket=b, Key=k, Body=there["Body"].read() + body, IfMatch=there["ETag"])"##,
            ),
            f(
                ASYNCIO,
                r##"# a 412 says something stands there, not that it is this: read it, put the two together, and write on its ETag
from botocore.exceptions import ClientError
try:
    await s3.put_object(Bucket=b, Key=k, Body=body, IfNoneMatch="*")
except ClientError as e:
    if e.response["Error"]["Code"] != "PreconditionFailed":
        raise
    there = await s3.get_object(Bucket=b, Key=k)
    await s3.put_object(Bucket=b, Key=k, Body=await there["Body"].read() + body, IfMatch=there["ETag"])"##,
            ),
            f(
                "java",
                r##"// a 412 says something stands there, not that it is this: read it, put the two together, and write on its ETag
try {
    s3.putObject(r -> r.bucket(b).key(k).ifNoneMatch("*"), RequestBody.fromBytes(body));
} catch (S3Exception e) {
    if (e.statusCode() != 412) throw e;
    var there = s3.getObjectAsBytes(r -> r.bucket(b).key(k));
    byte[] both = Arrays.copyOf(there.asByteArray(), there.asByteArray().length + body.length);
    System.arraycopy(body, 0, both, both.length - body.length, body.length);
    s3.putObject(r -> r.bucket(b).key(k).ifMatch(there.response().eTag()), RequestBody.fromBytes(both));
}"##,
            ),
            f(
                "go",
                r##"// a 412 says something stands there, not that it is this: read it, put the two together, and write on its ETag
_, err := s3c.PutObject(ctx, &s3.PutObjectInput{Bucket: &b, Key: &k, Body: bytes.NewReader(body), IfNoneMatch: aws.String("*")})
var answer *awshttp.ResponseError
if err != nil && !(errors.As(err, &answer) && answer.HTTPStatusCode() == 412) {
    return err
}
if err != nil {
    there, err := s3c.GetObject(ctx, &s3.GetObjectInput{Bucket: &b, Key: &k})
    if err != nil {
        return err
    }
    defer there.Body.Close()
    had, err := io.ReadAll(there.Body)
    if err != nil {
        return err
    }
    if _, err := s3c.PutObject(ctx, &s3.PutObjectInput{Bucket: &b, Key: &k, Body: bytes.NewReader(append(had, body...)), IfMatch: there.ETag}); err != nil {
        return err
    }
}"##,
            ),
            f(
                "js",
                r##"// a 412 says something stands there, not that it is this: read it, put the two together, and write on its ETag
try {
  await s3.send(new PutObjectCommand({ Bucket: b, Key: k, Body: body, IfNoneMatch: "*" }));
} catch (e) {
  if (e.$metadata?.httpStatusCode !== 412) throw e;
  const there = await s3.send(new GetObjectCommand({ Bucket: b, Key: k }));
  const both = Buffer.concat([await there.Body.transformToByteArray(), body]);
  await s3.send(new PutObjectCommand({ Bucket: b, Key: k, Body: both, IfMatch: there.ETag }));
}"##,
            ),
            f(
                RUST_AWS,
                r##"// a 412 says something stands there, not that it is this: read it, put the two together, and write on its ETag
match s3.put_object().bucket(b).key(k).if_none_match("*").body(body.clone().into()).send().await {
    Err(e) if e.raw_response().is_some_and(|r| r.status().as_u16() == 412) => {
        let there = s3.get_object().bucket(b).key(k).send().await?;
        let etag = there.e_tag().unwrap_or_default().to_string();
        let both = [there.body.collect().await?.into_bytes(), body].concat();
        s3.put_object().bucket(b).key(k).if_match(etag).body(both.into()).send().await?;
    }
    other => {
        other?;
    }
}"##,
            ),
        ],
        _ => Vec::new(),
    }
}
