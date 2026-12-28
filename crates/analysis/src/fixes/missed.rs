//! The fixes for what a run asked for and did not get, or got and did not
//! see ([`crate::detect`]'s `missed`, 50.0).

use super::{ASYNCIO, Fix, RUST_AWS, f};

pub(super) fn for_key(key: &str) -> Vec<Fix> {
    match key {
        "obs.metaignored" => vec![
            f(
                "python",
                r##"# REPLACE takes what is sent, and none of the source's: send all of it
src = {"Bucket": b, "Key": k}
kept = s3.head_object(**src).get("Metadata", {})
s3.copy_object(Bucket=b, Key=p + k, CopySource=src, Metadata={**kept, "status": "released"}, MetadataDirective="REPLACE")"##,
            ),
            f(
                ASYNCIO,
                r##"# REPLACE takes what is sent, and none of the source's: send all of it
src = {"Bucket": b, "Key": k}
kept = (await s3.head_object(**src)).get("Metadata", {})
await s3.copy_object(Bucket=b, Key=p + k, CopySource=src, Metadata={**kept, "status": "released"}, MetadataDirective="REPLACE")"##,
            ),
            f(
                "java",
                r##"// REPLACE takes what is sent, and none of the source's: send all of it
Map<String, String> meta = new HashMap<>(s3.headObject(r -> r.bucket(b).key(k)).metadata());
meta.put("status", "released");
s3.copyObject(r -> r.sourceBucket(b).sourceKey(k).destinationBucket(b).destinationKey(p + k).metadata(meta).metadataDirective(MetadataDirective.REPLACE));"##,
            ),
            f(
                "go",
                r##"// REPLACE takes what is sent, and none of the source's: send all of it
had, err := s3c.HeadObject(ctx, &s3.HeadObjectInput{Bucket: &b, Key: &k})
if err != nil {
    return err
}
meta := map[string]string{"status": "released"}
for name, value := range had.Metadata {
    if _, ok := meta[name]; !ok {
        meta[name] = value
    }
}
to, from := prefix+k, b+"/"+url.PathEscape(k)
if _, err := s3c.CopyObject(ctx, &s3.CopyObjectInput{Bucket: &b, Key: &to, CopySource: &from, Metadata: meta, MetadataDirective: types.MetadataDirectiveReplace}); err != nil {
    return err
}"##,
            ),
            f(
                "js",
                r##"// REPLACE takes what is sent, and none of the source's: send all of it
import { CopyObjectCommand, HeadObjectCommand } from "@aws-sdk/client-s3";
const { Metadata: kept } = await s3.send(new HeadObjectCommand({ Bucket: b, Key: k }));
await s3.send(new CopyObjectCommand({ Bucket: b, Key: p + k, CopySource: `${b}/${encodeURIComponent(k)}`, Metadata: { ...kept, status: "released" }, MetadataDirective: "REPLACE" }));"##,
            ),
            f(
                RUST_AWS,
                r##"// REPLACE takes what is sent, and none of the source's: send all of it
let kept = s3.head_object().bucket(b).key(k).send().await?.metadata().cloned();
s3.copy_object().bucket(b).key(format!("{p}{k}")).copy_source(format!("{b}/{k}")).set_metadata(kept).metadata("status", "released").metadata_directive(aws_sdk_s3::types::MetadataDirective::Replace).send().await?;"##,
            ),
        ],
        "obs.storedasked" => vec![
            f(
                "python",
                r##"# no waiter, no exists: once it is answered, the object is there for every reader
etag = s3.put_object(Bucket=b, Key=k, Body=body)["ETag"]"##,
            ),
            f(
                ASYNCIO,
                r##"# no waiter, no exists: once it is answered, the object is there for every reader
etag = (await s3.put_object(Bucket=b, Key=k, Body=body))["ETag"]"##,
            ),
            f(
                "java",
                r##"// no waiter, no headObject: once it is answered, the object is there for every reader
String etag = s3.putObject(r -> r.bucket(b).key(k), RequestBody.fromBytes(body)).eTag();"##,
            ),
            f(
                "go",
                r##"// no waiter, no HeadObject: once it is answered, the object is there for every reader
if _, err := s3c.PutObject(ctx, &s3.PutObjectInput{Bucket: &b, Key: &k, Body: bytes.NewReader(body)}); err != nil {
    return err
}"##,
            ),
            f(
                "js",
                r##"// no waiter, no HeadObject: once it is answered, the object is there for every reader
import { PutObjectCommand } from "@aws-sdk/client-s3";
const { ETag } = await s3.send(new PutObjectCommand({ Bucket: b, Key: k, Body: body }));"##,
            ),
            f(
                RUST_AWS,
                r##"// no waiter, no head_object: once it is answered, the object is there for every reader
s3.put_object().bucket(b).key(k).body(body.into()).send().await?;"##,
            ),
        ],
        "obs.mirrored" => vec![
            f(
                "python",
                r##"# what should stand there is worked out from every source, then the rest is deleted once
def names(prefix):
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=b, Prefix=prefix)
    return {o["Key"].removeprefix(prefix) for page in pages for o in page.get("Contents", [])}
wanted = set().union(*(names(source) for source in prefixes))
gone = names(p) - wanted"##,
            ),
            f(
                ASYNCIO,
                r##"# what should stand there is worked out from every source, then the rest is deleted once
async def names(prefix):
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=b, Prefix=prefix)
    return {o["Key"].removeprefix(prefix) async for page in pages for o in page.get("Contents", [])}
wanted = set()
for source in prefixes:
    wanted |= await names(source)
gone = await names(p) - wanted"##,
            ),
        ],
        "obs.stoppedatgap" => vec![
            f(
                "python",
                r##"# read what is there: a number missing is no end
for page in s3.get_paginator("list_objects_v2").paginate(Bucket=b, Prefix=p):
    for o in page.get("Contents", []):
        body = s3.get_object(Bucket=b, Key=o["Key"])["Body"].read()"##,
            ),
            f(
                ASYNCIO,
                r##"# read what is there: a number missing is no end
async for page in s3.get_paginator("list_objects_v2").paginate(Bucket=b, Prefix=p):
    for o in page.get("Contents", []):
        body = await (await s3.get_object(Bucket=b, Key=o["Key"]))["Body"].read()"##,
            ),
            f(
                "java",
                r##"// read what is there: a number missing is no end
s3.listObjectsV2Paginator(r -> r.bucket(b).prefix(p)).contents()
    .forEach(o -> s3.getObjectAsBytes(r -> r.bucket(b).key(o.key())));"##,
            ),
            f(
                "js",
                r##"// read what is there: a number missing is no end
import { GetObjectCommand, paginateListObjectsV2 } from "@aws-sdk/client-s3";
for await (const page of paginateListObjectsV2({ client: s3 }, { Bucket: b, Prefix: p })) {
  for (const o of page.Contents ?? []) {
    const body = await (await s3.send(new GetObjectCommand({ Bucket: b, Key: o.Key }))).Body.transformToByteArray();
  }
}"##,
            ),
        ],
        "obs.elsewhere" => vec![f(
            "python",
            r##"# the same in every process and on every day: a digest, never hash(), worked out in one place
import hashlib
def folder(name, shards=16):
    return f"{int(hashlib.sha256(name.encode()).hexdigest(), 16) % shards:02}/"
key = f"{p}{folder(name)}{name}"
put = s3.put_object(Bucket=b, Key=key, Body=body)"##,
        )],
        _ => vec![],
    }
}
