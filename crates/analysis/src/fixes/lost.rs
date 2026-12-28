//! The fixes for data a run lost without a word ([`crate::detect`]'s `lost`,
//! 50.0): each in boto3, aiobotocore, Java, Go, JavaScript and the AWS SDK
//! for Rust.

use super::{ASYNCIO, Fix, RUST_AWS, f};

pub(super) fn for_key(key: &str) -> Vec<Fix> {
    match key {
        "obs.partlost" => vec![
            f(
                "python",
                r##"# a name of its own for each call's files (pyarrow: basename_template=f"{batch}-{{i}}.parquet"), refused where one stands
import uuid
batch = uuid.uuid4().hex
s3.put_object(Bucket=b, Key=f"{p}{batch}-0.parquet", Body=body, IfNoneMatch="*")"##,
            ),
            f(
                ASYNCIO,
                r##"# a name of its own for each call's files (pyarrow: basename_template=f"{batch}-{{i}}.parquet"), refused where one stands
import uuid
batch = uuid.uuid4().hex
await s3.put_object(Bucket=b, Key=f"{p}{batch}-0.parquet", Body=body, IfNoneMatch="*")"##,
            ),
            f(
                "java",
                r##"// a name of its own for each batch's files, refused where one stands
String batch = UUID.randomUUID().toString();
s3.putObject(r -> r.bucket(b).key(p + batch + "-0.parquet").ifNoneMatch("*"), RequestBody.fromBytes(body));"##,
            ),
            f(
                "go",
                r##"// a name of its own for each batch's files (its time to the nanosecond), refused where one stands
name := fmt.Sprintf("%s%d-0.parquet", prefix, time.Now().UnixNano())
if _, err := s3c.PutObject(ctx, &s3.PutObjectInput{Bucket: &b, Key: &name, Body: bytes.NewReader(body), IfNoneMatch: aws.String("*")}); err != nil {
    return err
}"##,
            ),
            f(
                "js",
                r##"// a name of its own for each batch's files, refused where one stands
import { randomUUID } from "node:crypto";
import { PutObjectCommand } from "@aws-sdk/client-s3";
await s3.send(new PutObjectCommand({ Bucket: b, Key: `${p}${randomUUID()}-0.parquet`, Body: body, IfNoneMatch: "*" }));"##,
            ),
            f(
                RUST_AWS,
                r##"// a name of its own for each batch's files (its time to the nanosecond), refused where one stands
let batch = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
s3.put_object().bucket(b).key(format!("{p}{batch}-0.parquet")).body(body.into()).if_none_match("*").send().await?;"##,
            ),
        ],
        "obs.emptied" => vec![
            f(
                "python",
                r##"# the bytes, not the stream: a stream is at its end once read (or closed too late); the same bytes go to each key
import io
body = stream.getvalue() if isinstance(stream, io.BytesIO) else stream.read()
if not body:
    raise ValueError(f"nothing to store under {k}")
s3.put_object(Bucket=b, Key=k, Body=body)"##,
            ),
            f(
                ASYNCIO,
                r##"# the bytes, not the stream: a stream is at its end once read (or closed too late); the same bytes go to each key
import io
body = stream.getvalue() if isinstance(stream, io.BytesIO) else stream.read()
if not body:
    raise ValueError(f"nothing to store under {k}")
await s3.put_object(Bucket=b, Key=k, Body=body)"##,
            ),
            f(
                "java",
                r##"// the bytes, not the stream: a stream is at its end once read; the same bytes go to each key
if (body.length == 0) throw new IllegalStateException("nothing to store under " + k);
s3.putObject(r -> r.bucket(b).key(k), RequestBody.fromBytes(body));"##,
            ),
            f(
                "go",
                r##"// a reader of its own for each request: one is at its end once read
if len(body) == 0 {
    return fmt.Errorf("nothing to store under %s", k)
}
if _, err := s3c.PutObject(ctx, &s3.PutObjectInput{Bucket: &b, Key: &k, Body: bytes.NewReader(body)}); err != nil {
    return err
}"##,
            ),
            f(
                "js",
                r##"// the bytes, not the stream: a stream is at its end once read; the same bytes go to each key
import { PutObjectCommand } from "@aws-sdk/client-s3";
if (!body.length) throw new Error(`nothing to store under ${k}`);
await s3.send(new PutObjectCommand({ Bucket: b, Key: k, Body: body }));"##,
            ),
            f(
                RUST_AWS,
                r##"// the bytes, not the stream: a stream is at its end once read; the same bytes go to each key
assert!(!body.is_empty(), "nothing to store under {k}");
s3.put_object().bucket(b).key(k).body(body.into()).send().await?;"##,
            ),
        ],
        "obs.sweptunread" => vec![
            f(
                "python",
                r##"# delete the names that were read, not what stands there now
for i in range(0, len(keys), 1000):
    r = s3.delete_objects(Bucket=b, Delete={"Objects": [{"Key": k} for k in keys[i:i + 1000]], "Quiet": True})
    if r.get("Errors"):
        raise RuntimeError(r["Errors"])"##,
            ),
            f(
                ASYNCIO,
                r##"# delete the names that were read, not what stands there now
for i in range(0, len(keys), 1000):
    r = await s3.delete_objects(Bucket=b, Delete={"Objects": [{"Key": k} for k in keys[i:i + 1000]], "Quiet": True})
    if r.get("Errors"):
        raise RuntimeError(r["Errors"])"##,
            ),
            f(
                "java",
                r##"// delete the names that were read, not what stands there now (1,000 a request)
List<ObjectIdentifier> read = keys.stream().map(k -> ObjectIdentifier.builder().key(k).build()).toList();
var gone = s3.deleteObjects(r -> r.bucket(b).delete(d -> d.objects(read).quiet(true)));
if (gone.hasErrors()) throw new IllegalStateException(gone.errors().toString());"##,
            ),
            f(
                "go",
                r##"// delete the names that were read, not what stands there now (1,000 a request)
read := make([]types.ObjectIdentifier, len(keys))
for i := range keys {
    read[i].Key = &keys[i]
}
gone, err := s3c.DeleteObjects(ctx, &s3.DeleteObjectsInput{Bucket: &b, Delete: &types.Delete{Objects: read, Quiet: aws.Bool(true)}})
if err != nil {
    return err
}
if len(gone.Errors) > 0 {
    return fmt.Errorf("%d not deleted", len(gone.Errors))
}"##,
            ),
            f(
                "js",
                r##"// delete the names that were read, not what stands there now (1,000 a request)
import { DeleteObjectsCommand } from "@aws-sdk/client-s3";
const { Errors } = await s3.send(new DeleteObjectsCommand({ Bucket: b, Delete: { Objects: keys.map((k) => ({ Key: k })), Quiet: true } }));
if (Errors?.length) throw new Error(`${Errors.length} not deleted`);"##,
            ),
            f(
                RUST_AWS,
                r##"// delete the names that were read, not what stands there now
for name in &keys {
    s3.delete_object().bucket(b).key(name).send().await?;
}"##,
            ),
        ],
        "obs.offsetlost" => vec![
            f(
                "python",
                r##"# hold the read to the file it was begun on; shorter than the offset, it was begun anew: read it from its start
from botocore.exceptions import ClientError
size = s3.head_object(Bucket=b, Key=k)["ContentLength"]
if size < start:
    start = 0
if size > start:
    part = s3.get_object(Bucket=b, Key=k, Range=f"bytes={start}-")["Body"].read()
    start += len(part)"##,
            ),
            f(
                ASYNCIO,
                r##"# shorter than the offset, the file was begun anew: read it from its start
size = (await s3.head_object(Bucket=b, Key=k))["ContentLength"]
if size < start:
    start = 0
if size > start:
    part = await (await s3.get_object(Bucket=b, Key=k, Range=f"bytes={start}-"))["Body"].read()
    start += len(part)"##,
            ),
            f(
                "java",
                r##"// shorter than the offset, the file was begun anew: read it from its start
long size = s3.headObject(r -> r.bucket(b).key(k)).contentLength();
long from = size < start ? 0 : start;
if (size > from) {
    byte[] part = s3.getObjectAsBytes(r -> r.bucket(b).key(k).range("bytes=" + from + "-")).asByteArray();
}"##,
            ),
            f(
                "go",
                r##"// shorter than the offset, the file was begun anew: read it from its start
head, err := s3c.HeadObject(ctx, &s3.HeadObjectInput{Bucket: &b, Key: &k})
if err != nil {
    return err
}
from := int64(start)
if *head.ContentLength < from {
    from = 0
}
if *head.ContentLength > from {
    part, err := s3c.GetObject(ctx, &s3.GetObjectInput{Bucket: &b, Key: &k, Range: aws.String(fmt.Sprintf("bytes=%d-", from))})
    if err != nil {
        return err
    }
    defer part.Body.Close()
}"##,
            ),
            f(
                "js",
                r##"// shorter than the offset, the file was begun anew: read it from its start
import { GetObjectCommand, HeadObjectCommand } from "@aws-sdk/client-s3";
const { ContentLength: size } = await s3.send(new HeadObjectCommand({ Bucket: b, Key: k }));
const from = size < start ? 0 : start;
if (size > from) {
  const part = await (await s3.send(new GetObjectCommand({ Bucket: b, Key: k, Range: `bytes=${from}-` }))).Body.transformToByteArray();
}"##,
            ),
            f(
                RUST_AWS,
                r##"// shorter than the offset, the file was begun anew: read it from its start
let size = s3.head_object().bucket(b).key(k).send().await?.content_length().unwrap_or(0) as u64;
let from = if size < start as u64 { 0 } else { start as u64 };
if size > from {
    let _part = s3.get_object().bucket(b).key(k).range(format!("bytes={from}-")).send().await?.body.collect().await?.into_bytes();
}"##,
            ),
        ],
        "obs.abortedinuse" => vec![
            f(
                "python",
                r##"# only what was begun long ago: a younger one may still be sent (a lifecycle rule, AbortIncompleteMultipartUpload, does this unasked)
from datetime import datetime, timedelta, timezone
old = datetime.now(timezone.utc) - timedelta(days=2)
for page in s3.get_paginator("list_multipart_uploads").paginate(Bucket=b, Prefix=p):
    for u in page.get("Uploads", []):
        if u["Initiated"] < old:
            s3.abort_multipart_upload(Bucket=b, Key=u["Key"], UploadId=u["UploadId"])"##,
            ),
            f(
                ASYNCIO,
                r##"# only what was begun long ago: a younger one may still be sent (a lifecycle rule, AbortIncompleteMultipartUpload, does this unasked)
from datetime import datetime, timedelta, timezone
old = datetime.now(timezone.utc) - timedelta(days=2)
async for page in s3.get_paginator("list_multipart_uploads").paginate(Bucket=b, Prefix=p):
    for u in page.get("Uploads", []):
        if u["Initiated"] < old:
            await s3.abort_multipart_upload(Bucket=b, Key=u["Key"], UploadId=u["UploadId"])"##,
            ),
            f(
                "java",
                r##"// only what was begun long ago: a younger one may still be sent (a lifecycle rule, AbortIncompleteMultipartUpload, does this unasked)
Instant old = Instant.now().minus(Duration.ofDays(2));
s3.listMultipartUploadsPaginator(r -> r.bucket(b).prefix(p)).uploads().stream().filter(u -> u.initiated().isBefore(old))
    .forEach(u -> s3.abortMultipartUpload(r -> r.bucket(b).key(u.key()).uploadId(u.uploadId())));"##,
            ),
            f(
                "go",
                r##"// only what was begun long ago: a younger one may still be sent (a lifecycle rule, AbortIncompleteMultipartUpload, does this unasked)
old := time.Now().Add(-48 * time.Hour)
open, err := s3c.ListMultipartUploads(ctx, &s3.ListMultipartUploadsInput{Bucket: &b, Prefix: &prefix})
if err != nil {
    return err
}
for _, u := range open.Uploads {
    if u.Initiated.Before(old) {
        if _, err := s3c.AbortMultipartUpload(ctx, &s3.AbortMultipartUploadInput{Bucket: &b, Key: u.Key, UploadId: u.UploadId}); err != nil {
            return err
        }
    }
}"##,
            ),
            f(
                "js",
                r##"// only what was begun long ago: a younger one may still be sent (a lifecycle rule, AbortIncompleteMultipartUpload, does this unasked)
import { AbortMultipartUploadCommand, ListMultipartUploadsCommand } from "@aws-sdk/client-s3";
const old = Date.now() - 48 * 3600 * 1000;
const { Uploads = [] } = await s3.send(new ListMultipartUploadsCommand({ Bucket: b, Prefix: p }));
for (const u of Uploads.filter((u) => u.Initiated.getTime() < old)) {
  await s3.send(new AbortMultipartUploadCommand({ Bucket: b, Key: u.Key, UploadId: u.UploadId }));
}"##,
            ),
            f(
                RUST_AWS,
                r##"// only what was begun long ago: a younger one may still be sent (a lifecycle rule, AbortIncompleteMultipartUpload, does this unasked)
let old = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs() as i64 - 2 * 86_400;
for u in s3.list_multipart_uploads().bucket(b).prefix(p).send().await?.uploads() {
    if u.initiated().is_some_and(|t| t.secs() < old) {
        s3.abort_multipart_upload().bucket(b).key(u.key().unwrap_or_default()).upload_id(u.upload_id().unwrap_or_default()).send().await?;
    }
}"##,
            ),
        ],
        "obs.classlost" => vec![
            f(
                "python",
                r##"# a copy takes the metadata along, not the storage class: say it again
src = {"Bucket": b, "Key": k}
kind = s3.head_object(**src).get("StorageClass", "STANDARD")
s3.copy_object(Bucket=b, Key=p + k, CopySource=src, StorageClass=kind)"##,
            ),
            f(
                ASYNCIO,
                r##"# a copy takes the metadata along, not the storage class: say it again
src = {"Bucket": b, "Key": k}
kind = (await s3.head_object(**src)).get("StorageClass", "STANDARD")
await s3.copy_object(Bucket=b, Key=p + k, CopySource=src, StorageClass=kind)"##,
            ),
            f(
                "java",
                r##"// a copy takes the metadata along, not the storage class: say it again
String had = s3.headObject(r -> r.bucket(b).key(k)).storageClassAsString();
s3.copyObject(r -> r.sourceBucket(b).sourceKey(k).destinationBucket(b).destinationKey(p + k).storageClass(had == null ? "STANDARD" : had));"##,
            ),
            f(
                "go",
                r##"// a copy takes the metadata along, not the storage class: say it again
had, err := s3c.HeadObject(ctx, &s3.HeadObjectInput{Bucket: &b, Key: &k})
if err != nil {
    return err
}
to, from := prefix+k, b+"/"+url.PathEscape(k)
if _, err := s3c.CopyObject(ctx, &s3.CopyObjectInput{Bucket: &b, Key: &to, CopySource: &from, StorageClass: had.StorageClass}); err != nil {
    return err
}"##,
            ),
            f(
                "js",
                r##"// a copy takes the metadata along, not the storage class: say it again
import { CopyObjectCommand, HeadObjectCommand } from "@aws-sdk/client-s3";
const { StorageClass = "STANDARD" } = await s3.send(new HeadObjectCommand({ Bucket: b, Key: k }));
await s3.send(new CopyObjectCommand({ Bucket: b, Key: p + k, CopySource: `${b}/${encodeURIComponent(k)}`, StorageClass }));"##,
            ),
            f(
                RUST_AWS,
                r##"// a copy takes the metadata along, not the storage class: say it again
let had = s3.head_object().bucket(b).key(k).send().await?.storage_class().cloned();
s3.copy_object().bucket(b).key(format!("{p}{k}")).copy_source(format!("{b}/{k}")).set_storage_class(had).send().await?;"##,
            ),
        ],
        _ => vec![],
    }
}
