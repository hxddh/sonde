//! The fixes for what makes a program's data wrong ([`crate::detect`]'s
//! `wrong`), and for an object that grows and a listing asked again key by
//! key: each in boto3, aiobotocore, Java, Go, JavaScript and the AWS SDK for
//! Rust; object_store where its call is another.

use super::{ASYNCIO, Fix, RUST_AWS, f};

pub(super) fn for_key(key: &str) -> Vec<Fix> {
    match key {
        "obs.deletedfirst" => vec![
            f(
                "python",
                r##"# write what replaces them under new keys, and delete the old ones once every write is answered
for key, body in bodies.items():
    s3.put_object(Bucket=b, Key=key, Body=body)
old = [k for k in keys if k not in bodies]
for i in range(0, len(old), 1000):
    out = s3.delete_objects(Bucket=b, Delete={"Objects": [{"Key": k} for k in old[i:i + 1000]], "Quiet": True})
    if out.get("Errors"):
        raise RuntimeError(f"not deleted: {out['Errors']}")"##,
            ),
            f(
                ASYNCIO,
                r##"# write what replaces them under new keys, and delete the old ones once every write is answered
import asyncio
await asyncio.gather(*(s3.put_object(Bucket=b, Key=key, Body=body) for key, body in bodies.items()))
old = [k for k in keys if k not in bodies]
for i in range(0, len(old), 1000):
    out = await s3.delete_objects(Bucket=b, Delete={"Objects": [{"Key": k} for k in old[i:i + 1000]], "Quiet": True})
    if out.get("Errors"):
        raise RuntimeError(f"not deleted: {out['Errors']}")"##,
            ),
            f(
                "java",
                r##"// write what replaces them under new keys, and delete the old ones once every write is answered
bodies.forEach((to, body) -> s3.putObject(r -> r.bucket(b).key(to), RequestBody.fromBytes(body)));
List<ObjectIdentifier> old = keys.stream().filter(from -> !bodies.containsKey(from)).map(from -> ObjectIdentifier.builder().key(from).build()).toList();
for (int i = 0; i < old.size(); i += 1000) {
    List<ObjectIdentifier> ids = old.subList(i, Math.min(i + 1000, old.size()));
    DeleteObjectsResponse out = s3.deleteObjects(r -> r.bucket(b).delete(d -> d.objects(ids).quiet(true)));
    if (!out.errors().isEmpty()) throw new IllegalStateException("not deleted: " + out.errors());
}"##,
            ),
            f(
                "go",
                r##"// write what replaces them under new keys, and delete the old ones once every write is answered
for to, body := range bodies {
    if _, err := s3c.PutObject(ctx, &s3.PutObjectInput{Bucket: &b, Key: aws.String(to), Body: bytes.NewReader(body)}); err != nil {
        return err
    }
}
var old []types.ObjectIdentifier
for _, from := range keys {
    if _, kept := bodies[from]; !kept {
        old = append(old, types.ObjectIdentifier{Key: aws.String(from)})
    }
}
for i := 0; i < len(old); i += 1000 {
    out, err := s3c.DeleteObjects(ctx, &s3.DeleteObjectsInput{Bucket: &b, Delete: &types.Delete{Objects: old[i:min(i+1000, len(old))], Quiet: aws.Bool(true)}})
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
                r##"// write what replaces them under new keys, and delete the old ones once every write is answered
await Promise.all(Object.entries(bodies).map(([Key, Body]) => s3.send(new PutObjectCommand({ Bucket: b, Key, Body }))));
const old = keys.filter((from) => !(from in bodies));
for (let i = 0; i < old.length; i += 1000) {
  const out = await s3.send(new DeleteObjectsCommand({ Bucket: b, Delete: { Objects: old.slice(i, i + 1000).map((Key) => ({ Key })), Quiet: true } }));
  if (out.Errors?.length) throw new Error(`not deleted: ${JSON.stringify(out.Errors)}`);
}"##,
            ),
            f(
                RUST_AWS,
                r##"// write what replaces them under new keys, and delete the old ones once every write is answered
for (to, body) in bodies {
    s3.put_object().bucket(b).key(to).body(body.clone().into()).send().await?;
}
let old: Vec<&String> = keys.iter().filter(|k| !bodies.contains_key(*k)).collect();
for chunk in old.chunks(1000) {
    let ids = chunk.iter().map(|k| ObjectIdentifier::builder().key(*k).build()).collect::<Result<Vec<_>, _>>()?;
    let out = s3.delete_objects().bucket(b).delete(Delete::builder().set_objects(Some(ids)).quiet(true).build()?).send().await?;
    if let Some(e) = out.errors().first() {
        return Err(format!("{} not deleted, the first {:?}: {:?}", out.errors().len(), e.key(), e.message()).into());
    }
}"##,
            ),
        ],
        "obs.earlymarker" => vec![
            f(
                "python",
                r##"# the marker last: once every write of its folder is answered (result() raises what one of them did)
from concurrent.futures import ThreadPoolExecutor
with ThreadPoolExecutor(8) as pool:
    writes = [pool.submit(s3.put_object, Bucket=b, Key=key, Body=body) for key, body in bodies.items()]
for w in writes:
    w.result()
s3.put_object(Bucket=b, Key=f"{prefix}_SUCCESS", Body=b"")"##,
            ),
            f(
                ASYNCIO,
                r##"# the marker last: once every write of its folder is answered (gather raises what one of them did)
import asyncio
await asyncio.gather(*(s3.put_object(Bucket=b, Key=key, Body=body) for key, body in bodies.items()))
await s3.put_object(Bucket=b, Key=f"{prefix}_SUCCESS", Body=b"")"##,
            ),
            f(
                "java",
                r##"// the marker last: once every write of its folder is answered (join throws what one of them did)
CompletableFuture.allOf(bodies.entrySet().stream()
    .map(e -> s3Async.putObject(r -> r.bucket(b).key(e.getKey()), AsyncRequestBody.fromBytes(e.getValue())))
    .toArray(CompletableFuture[]::new)).join();
s3Async.putObject(r -> r.bucket(b).key(prefix + "_SUCCESS"), AsyncRequestBody.empty()).join();"##,
            ),
            f(
                "go",
                r##"// the marker last: once every write of its folder is answered (Wait gives the error of one that failed)
g, each := errgroup.WithContext(ctx)
g.SetLimit(8)
for to, body := range bodies {
    g.Go(func() error {
        _, err := s3c.PutObject(each, &s3.PutObjectInput{Bucket: &b, Key: aws.String(to), Body: bytes.NewReader(body)})
        return err
    })
}
if err := g.Wait(); err != nil {
    return err
}
if _, err := s3c.PutObject(ctx, &s3.PutObjectInput{Bucket: &b, Key: aws.String(prefix + "_SUCCESS"), Body: bytes.NewReader(nil)}); err != nil {
    return err
}"##,
            ),
            f(
                "js",
                r##"// the marker last: once every write of its folder is answered (Promise.all throws what one of them did)
await Promise.all(Object.entries(bodies).map(([Key, Body]) => s3.send(new PutObjectCommand({ Bucket: b, Key, Body }))));
await s3.send(new PutObjectCommand({ Bucket: b, Key: `${prefix}_SUCCESS`, Body: "" }));"##,
            ),
            f(
                "rust",
                r##"// the marker last: once every write of its folder is answered (object_store)
futures::stream::iter(payloads).map(|(to, body)| store.put(to, body.clone().into())).buffer_unordered(8).try_collect::<Vec<_>>().await?;
store.put(&prefix.clone().join("_SUCCESS"), Bytes::new().into()).await?;"##,
            ),
            f(
                RUST_AWS,
                r##"// the marker last: once every write of its folder is answered
futures::stream::iter(bodies).map(|(to, body)| s3.put_object().bucket(b).key(to).body(body.clone().into()).send()).buffer_unordered(8).try_collect::<Vec<_>>().await?;
s3.put_object().bucket(b).key(format!("{prefix}_SUCCESS")).body(Bytes::new().into()).send().await?;"##,
            ),
        ],
        "obs.mixedread" => vec![
            f(
                "python",
                r##"# hold every range to the version the first look saw: 412 when it was replaced meanwhile, and all of it is read again
from botocore.exceptions import ClientError
def read_whole(key, chunk=8 << 20):
    while True:
        head = s3.head_object(Bucket=b, Key=key)
        try:
            return b"".join(
                s3.get_object(Bucket=b, Key=key, IfMatch=head["ETag"], Range=f"bytes={at}-{at + chunk - 1}")["Body"].read()
                for at in range(0, head["ContentLength"], chunk))
        except ClientError as e:
            if e.response["ResponseMetadata"]["HTTPStatusCode"] != 412:
                raise"##,
            ),
            f(
                ASYNCIO,
                r##"# hold every range to the version the first look saw: 412 when it was replaced meanwhile, and all of it is read again
import asyncio
from botocore.exceptions import ClientError
async def read_whole(key, chunk=8 << 20):
    async def part(at, etag):
        obj = await s3.get_object(Bucket=b, Key=key, IfMatch=etag, Range=f"bytes={at}-{at + chunk - 1}")
        return await obj["Body"].read()
    while True:
        head = await s3.head_object(Bucket=b, Key=key)
        try:
            return b"".join(await asyncio.gather(*(part(at, head["ETag"]) for at in range(0, head["ContentLength"], chunk))))
        except ClientError as e:
            if e.response["ResponseMetadata"]["HTTPStatusCode"] != 412:
                raise"##,
            ),
            f(
                "java",
                r##"// hold every range to the version the first look saw: 412 when it was replaced meanwhile, and all of it is read again
byte[] readWhole(String key) throws IOException {
    int chunk = 8 << 20;
    while (true) {
        HeadObjectResponse head = s3.headObject(r -> r.bucket(b).key(key));
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        try {
            for (long at = 0; at < head.contentLength(); at += chunk) {
                String range = "bytes=" + at + "-" + (at + chunk - 1);
                out.write(s3.getObjectAsBytes(r -> r.bucket(b).key(key).ifMatch(head.eTag()).range(range)).asByteArray());
            }
            return out.toByteArray();
        } catch (S3Exception e) {
            if (e.statusCode() != 412) throw e;
        }
    }
}"##,
            ),
            f(
                "go",
                r##"// hold every range to the version the first look saw: a 412 says it was replaced meanwhile: call it again, all of it
func readWhole(ctx context.Context, key string) ([]byte, error) {
    const chunk = 8 << 20
    head, err := s3c.HeadObject(ctx, &s3.HeadObjectInput{Bucket: &b, Key: &key})
    if err != nil {
        return nil, err
    }
    var whole []byte
    for at := int64(0); at < aws.ToInt64(head.ContentLength); at += chunk {
        out, err := s3c.GetObject(ctx, &s3.GetObjectInput{Bucket: &b, Key: &key, IfMatch: head.ETag, Range: aws.String(fmt.Sprintf("bytes=%d-%d", at, at+chunk-1))})
        if err != nil {
            return nil, err
        }
        part, err := io.ReadAll(out.Body)
        out.Body.Close()
        if err != nil {
            return nil, err
        }
        whole = append(whole, part...)
    }
    return whole, nil
}"##,
            ),
            f(
                "js",
                r##"// hold every range to the version the first look saw: 412 when it was replaced meanwhile, and all of it is read again
async function readWhole(Key, chunk = 8 << 20) {
  for (;;) {
    const { ETag, ContentLength } = await s3.send(new HeadObjectCommand({ Bucket: b, Key }));
    try {
      const parts = [];
      for (let at = 0; at < ContentLength; at += chunk) {
        const part = await s3.send(new GetObjectCommand({ Bucket: b, Key, IfMatch: ETag, Range: `bytes=${at}-${at + chunk - 1}` }));
        parts.push(await part.Body.transformToByteArray());
      }
      return Buffer.concat(parts);
    } catch (e) {
      if (e.$metadata?.httpStatusCode !== 412) throw e;
    }
  }
}"##,
            ),
            f(
                RUST_AWS,
                r##"// hold every range to the version the first look saw: a 412 says it was replaced meanwhile: call it again, all of it
async fn read_whole(s3: &Client, b: &str, k: &str) -> Result<Vec<u8>, Box<dyn Error + Send + Sync>> {
    let head = s3.head_object().bucket(b).key(k).send().await?;
    let (size, etag) = (head.content_length().unwrap_or(0), head.e_tag().unwrap_or("*"));
    let mut whole = Vec::new();
    for at in (0..size).step_by(8 << 20) {
        let range = format!("bytes={at}-{}", at + (8 << 20) - 1);
        let part = s3.get_object().bucket(b).key(k).if_match(etag).range(range).send().await?;
        whole.extend_from_slice(&part.body.collect().await?.into_bytes());
    }
    Ok(whole)
}"##,
            ),
        ],
        "obs.siblings" | "obs.siblings.read" => vec![
            f(
                "python",
                "# end the prefix with its slash: job-1/ is one folder, job-1 is job-10/ too\np = p.rstrip(\"/\") + \"/\"\nkeys = [o[\"Key\"] for page in s3.get_paginator(\"list_objects_v2\").paginate(Bucket=b, Prefix=p) for o in page.get(\"Contents\", [])]",
            ),
            f(
                ASYNCIO,
                "# end the prefix with its slash: job-1/ is one folder, job-1 is job-10/ too\np = p.rstrip(\"/\") + \"/\"\nkeys = [o[\"Key\"] async for page in s3.get_paginator(\"list_objects_v2\").paginate(Bucket=b, Prefix=p) for o in page.get(\"Contents\", [])]",
            ),
            f(
                "java",
                "// end the prefix with its slash: job-1/ is one folder, job-1 is job-10/ too\nString folder = p.endsWith(\"/\") ? p : p + \"/\";\nList<String> all = s3.listObjectsV2Paginator(r -> r.bucket(b).prefix(folder)).contents().stream().map(S3Object::key).toList();",
            ),
            f(
                "go",
                "// end the prefix with its slash: job-1/ is one folder, job-1 is job-10/ too\nfolder := strings.TrimSuffix(prefix, \"/\") + \"/\"\nvar all []string\nfor pages := s3.NewListObjectsV2Paginator(s3c, &s3.ListObjectsV2Input{Bucket: &b, Prefix: &folder}); pages.HasMorePages(); {\n    page, err := pages.NextPage(ctx)\n    if err != nil {\n        return err\n    }\n    for _, o := range page.Contents {\n        all = append(all, *o.Key)\n    }\n}",
            ),
            f(
                "js",
                "// end the prefix with its slash: job-1/ is one folder, job-1 is job-10/ too\nconst folder = p.endsWith(\"/\") ? p : `${p}/`;\nconst all = [];\nfor await (const page of paginateListObjectsV2({ client: s3 }, { Bucket: b, Prefix: folder })) all.push(...(page.Contents ?? []).map((o) => o.Key));",
            ),
            f(
                RUST_AWS,
                r##"// end the prefix with its slash: job-1/ is one folder, job-1 is job-10/ too
let folder = format!("{}/", p.trim_end_matches('/'));
let mut all = Vec::new();
let mut pages = s3.list_objects_v2().bucket(b).prefix(folder).into_paginator().send();
while let Some(page) = pages.try_next().await? {
    all.extend(page.contents().iter().filter_map(|o| o.key().map(str::to_owned)));
}"##,
            ),
        ],
        "obs.firstpage" | "obs.firstpage.asked" => vec![
            f(
                "python",
                "# every page: a listing gives 1,000 keys at most, and says so in IsTruncated alone\nkeys = [o[\"Key\"] for page in s3.get_paginator(\"list_objects_v2\").paginate(Bucket=b, Prefix=p) for o in page.get(\"Contents\", [])]",
            ),
            f(
                ASYNCIO,
                "# every page: a listing gives 1,000 keys at most, and says so in IsTruncated alone\nkeys = [o[\"Key\"] async for page in s3.get_paginator(\"list_objects_v2\").paginate(Bucket=b, Prefix=p) for o in page.get(\"Contents\", [])]",
            ),
            f(
                "java",
                "// every page: a listing gives 1,000 keys at most, and says so in isTruncated() alone\nList<String> all = s3.listObjectsV2Paginator(r -> r.bucket(b).prefix(p)).contents().stream().map(S3Object::key).toList();",
            ),
            f(
                "go",
                "// every page: a listing gives 1,000 keys at most, and says so in IsTruncated alone\nvar all []string\nfor pages := s3.NewListObjectsV2Paginator(s3c, &s3.ListObjectsV2Input{Bucket: &b, Prefix: &prefix}); pages.HasMorePages(); {\n    page, err := pages.NextPage(ctx)\n    if err != nil {\n        return err\n    }\n    for _, o := range page.Contents {\n        all = append(all, *o.Key)\n    }\n}",
            ),
            f(
                "js",
                "// every page: a listing gives 1,000 keys at most, and says so in IsTruncated alone\nconst all = [];\nfor await (const page of paginateListObjectsV2({ client: s3 }, { Bucket: b, Prefix: p })) all.push(...(page.Contents ?? []).map((o) => o.Key));",
            ),
            f(
                RUST_AWS,
                r##"// every page: a listing gives 1,000 keys at most, and says so in is_truncated alone
let mut all = Vec::new();
let mut pages = s3.list_objects_v2().bucket(b).prefix(p).into_paginator().send();
while let Some(page) = pages.try_next().await? {
    all.extend(page.contents().iter().filter_map(|o| o.key().map(str::to_owned)));
}"##,
            ),
        ],
        "obs.headlisted" => vec![
            f(
                "python",
                "# the listing has each object's size, time, ETag and class: no HEAD\nfound = {o[\"Key\"]: (o[\"Size\"], o[\"LastModified\"], o[\"ETag\"]) for page in s3.get_paginator(\"list_objects_v2\").paginate(Bucket=b, Prefix=p) for o in page.get(\"Contents\", [])}",
            ),
            f(
                ASYNCIO,
                "# the listing has each object's size, time, ETag and class: no HEAD\nfound = {o[\"Key\"]: (o[\"Size\"], o[\"LastModified\"], o[\"ETag\"]) async for page in s3.get_paginator(\"list_objects_v2\").paginate(Bucket=b, Prefix=p) for o in page.get(\"Contents\", [])}",
            ),
            f(
                "java",
                "// the listing has each object's size, time, ETag and class: no HEAD\nfor (S3Object o : s3.listObjectsV2Paginator(r -> r.bucket(b).prefix(p)).contents()) {\n    System.out.println(o.key() + \" \" + o.size() + \" \" + o.lastModified() + \" \" + o.eTag());\n}",
            ),
            f(
                "go",
                "// the listing has each object's size, time, ETag and class: no HEAD\nfound := map[string]types.Object{}\nfor pages := s3.NewListObjectsV2Paginator(s3c, &s3.ListObjectsV2Input{Bucket: &b, Prefix: &prefix}); pages.HasMorePages(); {\n    page, err := pages.NextPage(ctx)\n    if err != nil {\n        return err\n    }\n    for _, o := range page.Contents {\n        found[*o.Key] = o // o.Size, o.LastModified, o.ETag, o.StorageClass\n    }\n}",
            ),
            f(
                "js",
                "// the listing has each object's size, time, ETag and class: no HEAD\nconst found = new Map();\nfor await (const page of paginateListObjectsV2({ client: s3 }, { Bucket: b, Prefix: p })) {\n  for (const { Key, Size, LastModified, ETag } of page.Contents ?? []) found.set(Key, { Size, LastModified, ETag });\n}",
            ),
            f(
                "rust",
                "// the listing has each object's size, time and ETag: no HEAD (object_store)\nlet found: Vec<_> = store.list(Some(&prefix)).map_ok(|o| (o.location, o.size, o.last_modified, o.e_tag)).try_collect().await?;",
            ),
            f(
                RUST_AWS,
                r##"// the listing has each object's size, time, ETag and class: no HEAD
let mut found = Vec::new();
let mut pages = s3.list_objects_v2().bucket(b).prefix(p).into_paginator().send();
while let Some(page) = pages.try_next().await? {
    for o in page.contents() {
        found.push((o.key().map(str::to_owned), o.size(), o.last_modified().copied(), o.e_tag().map(str::to_owned)));
    }
}"##,
            ),
        ],
        "obs.growing" => vec![
            f(
                "python",
                r##"# an object for each addition, its name in the order they came: nothing written goes up again
import time, uuid
def append(prefix, lines):
    s3.put_object(Bucket=b, Key=f"{prefix}{time.time_ns()}-{uuid.uuid4().hex[:8]}.jsonl", Body=lines)
def read_all(prefix):
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=b, Prefix=prefix)
    keys = [o["Key"] for page in pages for o in page.get("Contents", [])]
    return b"".join(s3.get_object(Bucket=b, Key=k)["Body"].read() for k in keys)"##,
            ),
            f(
                ASYNCIO,
                r##"# an object for each addition, its name in the order they came: nothing written goes up again
import time, uuid
async def append(prefix, lines):
    await s3.put_object(Bucket=b, Key=f"{prefix}{time.time_ns()}-{uuid.uuid4().hex[:8]}.jsonl", Body=lines)"##,
            ),
            f(
                "java",
                r##"// an object for each addition, its name in the order they came: nothing written goes up again
void append(String prefix, byte[] lines) {
    String name = prefix + System.currentTimeMillis() + "-" + UUID.randomUUID() + ".jsonl";
    s3.putObject(r -> r.bucket(b).key(name), RequestBody.fromBytes(lines));
}"##,
            ),
            f(
                "go",
                r##"// an object for each addition, its name in the order they came: nothing written goes up again
func appendTo(ctx context.Context, prefix string, writer string, lines []byte) error {
    name := fmt.Sprintf("%s%d-%s.jsonl", prefix, time.Now().UnixNano(), writer)
    _, err := s3c.PutObject(ctx, &s3.PutObjectInput{Bucket: &b, Key: &name, Body: bytes.NewReader(lines)})
    return err
}"##,
            ),
            f(
                "js",
                r##"// an object for each addition, its name in the order they came: nothing written goes up again
async function append(prefix, lines) {
  const Key = `${prefix}${Date.now()}-${crypto.randomUUID()}.jsonl`;
  await s3.send(new PutObjectCommand({ Bucket: b, Key, Body: lines }));
}"##,
            ),
            f(
                RUST_AWS,
                r##"// an object for each addition, its name in the order they came: nothing written goes up again
async fn append(s3: &Client, b: &str, prefix: &str, writer: &str, lines: Bytes) -> Result<(), Box<dyn Error + Send + Sync>> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
    s3.put_object().bucket(b).key(format!("{prefix}{now}-{writer}.jsonl")).body(lines.into()).send().await?;
    Ok(())
}"##,
            ),
        ],
        _ => Vec::new(),
    }
}
