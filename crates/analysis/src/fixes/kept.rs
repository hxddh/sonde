//! The fixes for what a program leaves behind or never comes back to
//! ([`crate::detect`]'s `kept`, 47.0): each in boto3, aiobotocore, Java, Go,
//! JavaScript and the AWS SDK for Rust.

use super::{ASYNCIO, Fix, RUST_AWS, f};

pub(super) fn for_key(key: &str) -> Vec<Fix> {
    match key {
        "obs.latekeys" => vec![
            f(
                "python",
                r##"# go on from what was done, not from where the last listing stopped: a key that comes late sorts anywhere
done = set(keys)  # those the runs before finished, kept with their results
pages = s3.get_paginator("list_objects_v2").paginate(Bucket=b, Prefix=p)
new = [o["Key"] for page in pages for o in page.get("Contents", []) if o["Key"] not in done]"##,
            ),
            f(
                ASYNCIO,
                r##"# go on from what was done, not from where the last listing stopped: a key that comes late sorts anywhere
done = set(keys)  # those the runs before finished, kept with their results
pages = s3.get_paginator("list_objects_v2").paginate(Bucket=b, Prefix=p)
new = [o["Key"] async for page in pages for o in page.get("Contents", []) if o["Key"] not in done]"##,
            ),
            f(
                "java",
                r##"// go on from what was done, not from where the last listing stopped: a key that comes late sorts anywhere
Set<String> done = new HashSet<>(keys); // those the runs before finished, kept with their results
List<String> fresh = s3.listObjectsV2Paginator(r -> r.bucket(b).prefix(p)).contents().stream().map(S3Object::key).filter(found -> !done.contains(found)).toList();"##,
            ),
            f(
                "go",
                r##"// go on from what was done, not from where the last listing stopped: a key that comes late sorts anywhere
done := map[string]bool{} // those the runs before finished, kept with their results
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
                r##"// go on from what was done, not from where the last listing stopped: a key that comes late sorts anywhere
const done = new Set(keys); // those the runs before finished, kept with their results
const fresh = [];
for await (const page of paginateListObjectsV2({ client: s3 }, { Bucket: b, Prefix: p })) {
  fresh.push(...(page.Contents ?? []).map((o) => o.Key).filter((found) => !done.has(found)));
}"##,
            ),
            f(
                RUST_AWS,
                r##"// go on from what was done, not from where the last listing stopped: a key that comes late sorts anywhere
let done: HashSet<&str> = keys.iter().map(String::as_str).collect(); // those the runs before finished, kept with their results
let mut fresh = Vec::new();
let mut pages = s3.list_objects_v2().bucket(b).prefix(p).into_paginator().send();
while let Some(page) = pages.try_next().await? {
    fresh.extend(page.contents().iter().filter_map(|o| o.key()).filter(|k| !done.contains(k)).map(str::to_owned));
}"##,
            ),
        ],
        "obs.leftover" => vec![
            f(
                "python",
                r##"# once the new parts are written, delete what a longer write before left beside them
for key, body in bodies.items():
    s3.put_object(Bucket=b, Key=key, Body=body)
pages = s3.get_paginator("list_objects_v2").paginate(Bucket=b, Prefix=prefix)
left = [o["Key"] for page in pages for o in page.get("Contents", []) if o["Key"] not in bodies]
for i in range(0, len(left), 1000):
    out = s3.delete_objects(Bucket=b, Delete={"Objects": [{"Key": k} for k in left[i:i + 1000]], "Quiet": True})
    if out.get("Errors"):
        raise RuntimeError(f"not deleted: {out['Errors']}")"##,
            ),
            f(
                ASYNCIO,
                r##"# once the new parts are written, delete what a longer write before left beside them
import asyncio
await asyncio.gather(*(s3.put_object(Bucket=b, Key=key, Body=body) for key, body in bodies.items()))
pages = s3.get_paginator("list_objects_v2").paginate(Bucket=b, Prefix=prefix)
left = [o["Key"] async for page in pages for o in page.get("Contents", []) if o["Key"] not in bodies]
for i in range(0, len(left), 1000):
    out = await s3.delete_objects(Bucket=b, Delete={"Objects": [{"Key": k} for k in left[i:i + 1000]], "Quiet": True})
    if out.get("Errors"):
        raise RuntimeError(f"not deleted: {out['Errors']}")"##,
            ),
            f(
                "java",
                r##"// once the new parts are written, delete what a longer write before left beside them
bodies.forEach((to, body) -> s3.putObject(r -> r.bucket(b).key(to), RequestBody.fromBytes(body)));
List<ObjectIdentifier> left = s3.listObjectsV2Paginator(r -> r.bucket(b).prefix(prefix)).contents().stream().map(S3Object::key).filter(old -> !bodies.containsKey(old)).map(old -> ObjectIdentifier.builder().key(old).build()).toList();
for (int i = 0; i < left.size(); i += 1000) {
    List<ObjectIdentifier> ids = left.subList(i, Math.min(i + 1000, left.size()));
    DeleteObjectsResponse out = s3.deleteObjects(r -> r.bucket(b).delete(d -> d.objects(ids).quiet(true)));
    if (!out.errors().isEmpty()) throw new IllegalStateException("not deleted: " + out.errors());
}"##,
            ),
            f(
                "go",
                r##"// once the new parts are written, delete what a longer write before left beside them
for to, body := range bodies {
    if _, err := s3c.PutObject(ctx, &s3.PutObjectInput{Bucket: &b, Key: aws.String(to), Body: bytes.NewReader(body)}); err != nil {
        return err
    }
}
var left []types.ObjectIdentifier
for pages := s3.NewListObjectsV2Paginator(s3c, &s3.ListObjectsV2Input{Bucket: &b, Prefix: &prefix}); pages.HasMorePages(); {
    page, err := pages.NextPage(ctx)
    if err != nil {
        return err
    }
    for _, o := range page.Contents {
        if _, kept := bodies[*o.Key]; !kept {
            left = append(left, types.ObjectIdentifier{Key: o.Key})
        }
    }
}
for i := 0; i < len(left); i += 1000 {
    out, err := s3c.DeleteObjects(ctx, &s3.DeleteObjectsInput{Bucket: &b, Delete: &types.Delete{Objects: left[i:min(i+1000, len(left))], Quiet: aws.Bool(true)}})
    if err != nil {
        return err
    }
    if len(out.Errors) > 0 {
        return fmt.Errorf("%d not deleted, the first %s: %s", len(out.Errors), aws.ToString(out.Errors[0].Key), aws.ToString(out.Errors[0].Message))
    }
}"##,
            ),
            f(
                "js",
                r##"// once the new parts are written, delete what a longer write before left beside them
await Promise.all(Object.entries(bodies).map(([Key, Body]) => s3.send(new PutObjectCommand({ Bucket: b, Key, Body }))));
const left = [];
for await (const page of paginateListObjectsV2({ client: s3 }, { Bucket: b, Prefix: prefix })) {
  left.push(...(page.Contents ?? []).map((o) => o.Key).filter((old) => !(old in bodies)));
}
for (let i = 0; i < left.length; i += 1000) {
  const out = await s3.send(new DeleteObjectsCommand({ Bucket: b, Delete: { Objects: left.slice(i, i + 1000).map((Key) => ({ Key })), Quiet: true } }));
  if (out.Errors?.length) throw new Error(`not deleted: ${JSON.stringify(out.Errors)}`);
}"##,
            ),
            f(
                RUST_AWS,
                r##"// once the new parts are written, delete what a longer write before left beside them
for (to, body) in bodies {
    s3.put_object().bucket(b).key(to).body(body.clone().into()).send().await?;
}
let mut left = Vec::new();
let mut pages = s3.list_objects_v2().bucket(b).prefix(prefix).into_paginator().send();
while let Some(page) = pages.try_next().await? {
    left.extend(page.contents().iter().filter_map(|o| o.key()).filter(|k| !bodies.contains_key(*k)).map(str::to_owned));
}
for chunk in left.chunks(1000) {
    let ids = chunk.iter().map(|k| ObjectIdentifier::builder().key(k).build()).collect::<Result<Vec<_>, _>>()?;
    let out = s3.delete_objects().bucket(b).delete(Delete::builder().set_objects(Some(ids)).quiet(true).build()?).send().await?;
    if let Some(e) = out.errors().first() {
        return Err(format!("{} not deleted, the first {:?}: {:?}", out.errors().len(), e.key(), e.message()).into());
    }
}"##,
            ),
        ],
        "obs.metalost" => vec![
            f(
                "python",
                r##"# REPLACE keeps nothing of what the object had: say it again beside what changes (or say it all when it is first put)
had = s3.head_object(Bucket=b, Key=k)
said = ("ContentType", "ContentEncoding", "ContentDisposition", "ContentLanguage", "CacheControl", "Metadata")
kept = {name: had[name] for name in said if name in had}
s3.copy_object(Bucket=b, Key=k, CopySource={"Bucket": b, "Key": k}, MetadataDirective="REPLACE", **{**kept, "CacheControl": "max-age=31536000"})"##,
            ),
            f(
                ASYNCIO,
                r##"# REPLACE keeps nothing of what the object had: say it again beside what changes (or say it all when it is first put)
had = await s3.head_object(Bucket=b, Key=k)
said = ("ContentType", "ContentEncoding", "ContentDisposition", "ContentLanguage", "CacheControl", "Metadata")
kept = {name: had[name] for name in said if name in had}
await s3.copy_object(Bucket=b, Key=k, CopySource={"Bucket": b, "Key": k}, MetadataDirective="REPLACE", **{**kept, "CacheControl": "max-age=31536000"})"##,
            ),
            f(
                "java",
                r##"// REPLACE keeps nothing of what the object had: say it again beside what changes (or say it all when it is first put)
HeadObjectResponse had = s3.headObject(r -> r.bucket(b).key(k));
s3.copyObject(r -> r.sourceBucket(b).sourceKey(k).destinationBucket(b).destinationKey(k)
        .metadataDirective(MetadataDirective.REPLACE)
        .contentType(had.contentType()).contentEncoding(had.contentEncoding())
        .contentDisposition(had.contentDisposition()).contentLanguage(had.contentLanguage())
        .metadata(had.metadata()).cacheControl("max-age=31536000"));"##,
            ),
            f(
                "go",
                r##"// REPLACE keeps nothing of what the object had: say it again beside what changes (or say it all when it is first put)
had, err := s3c.HeadObject(ctx, &s3.HeadObjectInput{Bucket: &b, Key: &k})
if err != nil {
    return err
}
if _, err := s3c.CopyObject(ctx, &s3.CopyObjectInput{
    Bucket: &b, Key: &k, CopySource: aws.String(b + "/" + url.PathEscape(k)),
    MetadataDirective: types.MetadataDirectiveReplace,
    ContentType: had.ContentType, ContentEncoding: had.ContentEncoding,
    ContentDisposition: had.ContentDisposition, ContentLanguage: had.ContentLanguage,
    Metadata: had.Metadata, CacheControl: aws.String("max-age=31536000"),
}); err != nil {
    return err
}"##,
            ),
            f(
                "js",
                r##"// REPLACE keeps nothing of what the object had: say it again beside what changes (or say it all when it is first put)
const { ContentType, ContentEncoding, ContentDisposition, ContentLanguage, Metadata } = await s3.send(new HeadObjectCommand({ Bucket: b, Key: k }));
await s3.send(new CopyObjectCommand({
  Bucket: b, Key: k, CopySource: `${b}/${encodeURIComponent(k)}`, MetadataDirective: "REPLACE",
  ContentType, ContentEncoding, ContentDisposition, ContentLanguage, Metadata, CacheControl: "max-age=31536000",
}));"##,
            ),
            f(
                RUST_AWS,
                r##"// REPLACE keeps nothing of what the object had: say it again beside what changes (or say it all when it is first put)
let had = s3.head_object().bucket(b).key(k).send().await?;
s3.copy_object().bucket(b).key(k).copy_source(format!("{b}/{k}")) // (percent-encoded, where the key needs it)
    .metadata_directive(aws_sdk_s3::types::MetadataDirective::Replace)
    .set_content_type(had.content_type().map(str::to_owned))
    .set_content_encoding(had.content_encoding().map(str::to_owned))
    .set_content_disposition(had.content_disposition().map(str::to_owned))
    .set_content_language(had.content_language().map(str::to_owned))
    .set_metadata(had.metadata().cloned())
    .cache_control("max-age=31536000")
    .send().await?;"##,
            ),
        ],
        "obs.coldsmall" | "obs.coldsmall.gone" => vec![
            f(
                "python",
                r##"# a cold class only for what is large and stays: the rest in STANDARD (a lifecycle rule moves what is still there in a month)
for key, body in bodies.items():
    s3.put_object(Bucket=b, Key=key, Body=body, StorageClass="STANDARD_IA" if len(body) >= 128 << 10 else "STANDARD")"##,
            ),
            f(
                ASYNCIO,
                r##"# a cold class only for what is large and stays: the rest in STANDARD (a lifecycle rule moves what is still there in a month)
import asyncio
await asyncio.gather(*(s3.put_object(Bucket=b, Key=key, Body=body, StorageClass="STANDARD_IA" if len(body) >= 128 << 10 else "STANDARD") for key, body in bodies.items()))"##,
            ),
            f(
                "java",
                r##"// a cold class only for what is large and stays: the rest in STANDARD (a lifecycle rule moves what is still there in a month)
bodies.forEach((to, body) -> s3.putObject(r -> r.bucket(b).key(to).storageClass(body.length >= 128 << 10 ? StorageClass.STANDARD_IA : StorageClass.STANDARD), RequestBody.fromBytes(body)));"##,
            ),
            f(
                "go",
                r##"// a cold class only for what is large and stays: the rest in STANDARD (a lifecycle rule moves what is still there in a month)
for to, body := range bodies {
    class := types.StorageClassStandard
    if len(body) >= 128<<10 {
        class = types.StorageClassStandardIa
    }
    if _, err := s3c.PutObject(ctx, &s3.PutObjectInput{Bucket: &b, Key: aws.String(to), Body: bytes.NewReader(body), StorageClass: class}); err != nil {
        return err
    }
}"##,
            ),
            f(
                "js",
                r##"// a cold class only for what is large and stays: the rest in STANDARD (a lifecycle rule moves what is still there in a month)
await Promise.all(Object.entries(bodies).map(([Key, Body]) => s3.send(new PutObjectCommand({
  Bucket: b, Key, Body, StorageClass: Body.length >= 128 << 10 ? "STANDARD_IA" : "STANDARD",
}))));"##,
            ),
            f(
                RUST_AWS,
                r##"// a cold class only for what is large and stays: the rest in STANDARD (a lifecycle rule moves what is still there in a month)
use aws_sdk_s3::types::StorageClass;
for (to, body) in bodies {
    let class = if body.len() >= 128 << 10 { StorageClass::StandardIa } else { StorageClass::Standard };
    s3.put_object().bucket(b).key(to).body(body.clone().into()).storage_class(class).send().await?;
}"##,
            ),
        ],
        "obs.piecemeal" => vec![
            f(
                "python",
                r##"# each object read once and written once, every change to it made between the two (a chunk of an array: write as many steps as it holds)
for key in keys:
    data = s3.get_object(Bucket=b, Key=key)["Body"].read()
    s3.put_object(Bucket=b, Key=key, Body=changed(data))  # changed: all of this run's changes to it, not one"##,
            ),
            f(
                ASYNCIO,
                r##"# each object read once and written once, every change to it made between the two (a chunk of an array: write as many steps as it holds)
for key in keys:
    out = await s3.get_object(Bucket=b, Key=key)
    async with out["Body"] as body:
        data = await body.read()
    await s3.put_object(Bucket=b, Key=key, Body=changed(data))  # changed: all of this run's changes to it, not one"##,
            ),
            f(
                "java",
                r##"// each object read once and written once, every change to it made between the two (a chunk of an array: write as many steps as it holds)
for (String one : keys) {
    byte[] data = s3.getObjectAsBytes(r -> r.bucket(b).key(one)).asByteArray();
    s3.putObject(r -> r.bucket(b).key(one), RequestBody.fromBytes(changed(data))); // changed: all of this run's changes to it, not one
}"##,
            ),
            f(
                "go",
                r##"// each object read once and written once, every change to it made between the two (a chunk of an array: write as many steps as it holds)
for _, k := range keys {
    out, err := s3c.GetObject(ctx, &s3.GetObjectInput{Bucket: &b, Key: &k})
    if err != nil {
        return err
    }
    data, err := io.ReadAll(changed(out.Body)) // changed: all of this run's changes to it, not one
    out.Body.Close()
    if err != nil {
        return err
    }
    if _, err := s3c.PutObject(ctx, &s3.PutObjectInput{Bucket: &b, Key: &k, Body: bytes.NewReader(data)}); err != nil {
        return err
    }
}"##,
            ),
            f(
                "js",
                r##"// each object read once and written once, every change to it made between the two (a chunk of an array: write as many steps as it holds)
for (const Key of keys) {
  const { Body } = await s3.send(new GetObjectCommand({ Bucket: b, Key }));
  const data = await Body.transformToString();
  await s3.send(new PutObjectCommand({ Bucket: b, Key, Body: changed(data) })); // changed: all of this run's changes to it, not one
}"##,
            ),
            f(
                RUST_AWS,
                r##"// each object read once and written once, every change to it made between the two (a chunk of an array: write as many steps as it holds)
for k in &keys {
    let data = s3.get_object().bucket(b).key(k).send().await?.body.collect().await?.into_bytes();
    s3.put_object().bucket(b).key(k).body(changed(data).into()).send().await?; // changed: all of this run's changes to it, not one
}"##,
            ),
        ],
        _ => Vec::new(),
    }
}
