//! The fixes for what a request says wrong ([`crate::detect`]'s `said`,
//! 48.0): each in boto3, aiobotocore, Java, Go, JavaScript and the AWS SDK
//! for Rust.

use super::{ASYNCIO, Fix, RUST_AWS, f};

pub(super) fn for_key(key: &str) -> Vec<Fix> {
    match key {
        "obs.overlap" => vec![
            f(
                "python",
                r##"# a range's end is its last byte: the next piece begins one after it
piece = 8 << 20
size = s3.head_object(Bucket=b, Key=k)["ContentLength"]
ranges = [f"bytes={start}-{min(start + piece, size) - 1}" for start in range(0, size, piece)]
parts = [s3.get_object(Bucket=b, Key=k, Range=r)["Body"].read() for r in ranges]
assert sum(map(len, parts)) == size"##,
            ),
            f(
                ASYNCIO,
                r##"# a range's end is its last byte: the next piece begins one after it
piece = 8 << 20
size = (await s3.head_object(Bucket=b, Key=k))["ContentLength"]
ranges = [f"bytes={start}-{min(start + piece, size) - 1}" for start in range(0, size, piece)]
answers = [await s3.get_object(Bucket=b, Key=k, Range=r) for r in ranges]
parts = [await answer["Body"].read() for answer in answers]
assert sum(map(len, parts)) == size"##,
            ),
            f(
                "java",
                r##"// a range's end is its last byte: the next piece begins one after it
long piece = 8 << 20;
long size = s3.headObject(r -> r.bucket(b).key(k)).contentLength();
for (long start = 0; start < size; start += piece) {
    String range = "bytes=" + start + "-" + (Math.min(start + piece, size) - 1);
    byte[] part = s3.getObjectAsBytes(r -> r.bucket(b).key(k).range(range)).asByteArray();
}"##,
            ),
            f(
                "go",
                r##"// a range's end is its last byte: the next piece begins one after it
head, err := s3c.HeadObject(ctx, &s3.HeadObjectInput{Bucket: &b, Key: &k})
if err != nil {
    return err
}
piece, size := int64(8<<20), *head.ContentLength
for start := int64(0); start < size; start += piece {
    last := min(start+piece, size) - 1
    out, err := s3c.GetObject(ctx, &s3.GetObjectInput{Bucket: &b, Key: &k, Range: aws.String(fmt.Sprintf("bytes=%d-%d", start, last))})
    if err != nil {
        return err
    }
    defer out.Body.Close()
}"##,
            ),
            f(
                "js",
                r##"// a range's end is its last byte: the next piece begins one after it
const [piece, parts] = [8 << 20, []];
const { ContentLength: size } = await s3.send(new HeadObjectCommand({ Bucket: b, Key: k }));
for (let start = 0; start < size; start += piece) {
  const last = Math.min(start + piece, size) - 1;
  const { Body } = await s3.send(new GetObjectCommand({ Bucket: b, Key: k, Range: `bytes=${start}-${last}` }));
  parts.push(await Body.transformToByteArray());
}"##,
            ),
            f(
                RUST_AWS,
                r##"// a range's end is its last byte: the next piece begins one after it
let piece = 8 << 20;
let size = s3.head_object().bucket(b).key(k).send().await?.content_length().unwrap_or(0);
let mut start = 0;
while start < size {
    let last = (start + piece).min(size) - 1;
    let part = s3.get_object().bucket(b).key(k).range(format!("bytes={start}-{last}")).send().await?.body.collect().await?.into_bytes();
    start = last + 1;
}"##,
            ),
        ],
        "obs.laterlook" => vec![
            f(
                "python",
                r##"# hold the write to the ETag of the read it comes from, not of a later look; on a 412, read again
r = s3.get_object(Bucket=b, Key=k)
body = r["Body"].read().replace(b"draft", b"final")  # the change
s3.put_object(Bucket=b, Key=k, Body=body, IfMatch=r["ETag"])"##,
            ),
            f(
                ASYNCIO,
                r##"# hold the write to the ETag of the read it comes from, not of a later look; on a 412, read again
r = await s3.get_object(Bucket=b, Key=k)
body = (await r["Body"].read()).replace(b"draft", b"final")  # the change
await s3.put_object(Bucket=b, Key=k, Body=body, IfMatch=r["ETag"])"##,
            ),
            f(
                "java",
                r##"// hold the write to the ETag of the read it comes from, not of a later look; on a 412, read again
ResponseBytes<GetObjectResponse> read = s3.getObjectAsBytes(r -> r.bucket(b).key(k));
String etag = read.response().eTag();
s3.putObject(r -> r.bucket(b).key(k).ifMatch(etag), RequestBody.fromBytes(body));"##,
            ),
            f(
                "go",
                r##"// hold the write to the ETag of the read it comes from, not of a later look; on a 412, read again
old, err := s3c.GetObject(ctx, &s3.GetObjectInput{Bucket: &b, Key: &k})
if err != nil {
    return err
}
defer old.Body.Close()
_, err = s3c.PutObject(ctx, &s3.PutObjectInput{Bucket: &b, Key: &k, Body: bytes.NewReader(body), IfMatch: old.ETag})
if err != nil {
    return err
}"##,
            ),
            f(
                "js",
                r##"// hold the write to the ETag of the read it comes from, not of a later look; on a 412, read again
const old = await s3.send(new GetObjectCommand({ Bucket: b, Key: k }));
const doc = JSON.parse(await old.Body.transformToString());
await s3.send(new PutObjectCommand({ Bucket: b, Key: k, Body: JSON.stringify({ ...doc, seen: true }), IfMatch: old.ETag }));"##,
            ),
            f(
                RUST_AWS,
                r##"// hold the write to the ETag of the read it comes from, not of a later look; on a 412, read again
let old = s3.get_object().bucket(b).key(k).send().await?;
let etag = old.e_tag().unwrap_or_default().to_string();
s3.put_object().bucket(b).key(k).if_match(etag).body(body.into()).send().await?;"##,
            ),
        ],
        "obs.deletednewer" => vec![
            f(
                "python",
                r##"# delete what was read, not whatever has its name by now: a 412 says a newer one came, for the next round
from botocore.exceptions import ClientError
r = s3.get_object(Bucket=b, Key=k)
body = r["Body"].read()
try:
    s3.delete_object(Bucket=b, Key=k, IfMatch=r["ETag"])
except ClientError as e:
    if e.response["Error"]["Code"] != "PreconditionFailed":
        raise"##,
            ),
            f(
                ASYNCIO,
                r##"# delete what was read, not whatever has its name by now: a 412 says a newer one came, for the next round
from botocore.exceptions import ClientError
r = await s3.get_object(Bucket=b, Key=k)
body = await r["Body"].read()
try:
    await s3.delete_object(Bucket=b, Key=k, IfMatch=r["ETag"])
except ClientError as e:
    if e.response["Error"]["Code"] != "PreconditionFailed":
        raise"##,
            ),
            f(
                "java",
                r##"// delete what was read, not whatever has its name by now: a 412 says a newer one came, for the next round
String etag = s3.getObjectAsBytes(r -> r.bucket(b).key(k)).response().eTag();
try {
    s3.deleteObject(r -> r.bucket(b).key(k).ifMatch(etag));
} catch (S3Exception e) {
    if (e.statusCode() != 412) throw e;
}"##,
            ),
            f(
                "go",
                r##"// delete what was read, not whatever has its name by now: a 412 says a newer one came, for the next round
in, err := s3c.GetObject(ctx, &s3.GetObjectInput{Bucket: &b, Key: &k})
if err != nil {
    return err
}
defer in.Body.Close()
_, err = s3c.DeleteObject(ctx, &s3.DeleteObjectInput{Bucket: &b, Key: &k, IfMatch: in.ETag})
var answer *awshttp.ResponseError
if err != nil && !(errors.As(err, &answer) && answer.HTTPStatusCode() == 412) {
    return err
}"##,
            ),
            f(
                "js",
                r##"// delete what was read, not whatever has its name by now: a 412 says a newer one came, for the next round
const read = await s3.send(new GetObjectCommand({ Bucket: b, Key: k }));
const body = await read.Body.transformToByteArray();
try {
  await s3.send(new DeleteObjectCommand({ Bucket: b, Key: k, IfMatch: read.ETag }));
} catch (e) {
  if (e.$metadata?.httpStatusCode !== 412) throw e;
}"##,
            ),
            f(
                RUST_AWS,
                r##"// delete what was read, not whatever has its name by now: a 412 says a newer one came, for the next round
let read = s3.get_object().bucket(b).key(k).send().await?;
let etag = read.e_tag().unwrap_or_default().to_string();
match s3.delete_object().bucket(b).key(k).if_match(etag).send().await {
    Err(e) if e.raw_response().is_some_and(|r| r.status().as_u16() == 412) => {}
    other => {
        other?;
    }
}"##,
            ),
        ],
        "obs.untyped" => vec![
            f(
                "python",
                r##"# say each file's type: S3 guesses none, and a browser downloads what has none
import mimetypes
kind = mimetypes.guess_type(k)[0] or "application/octet-stream"
s3.put_object(Bucket=b, Key=k, Body=body, ContentType=kind)  # upload_file: ExtraArgs={"ContentType": kind}"##,
            ),
            f(
                ASYNCIO,
                r##"# say each file's type: S3 guesses none, and a browser downloads what has none
import mimetypes
kind = mimetypes.guess_type(k)[0] or "application/octet-stream"
await s3.put_object(Bucket=b, Key=k, Body=body, ContentType=kind)"##,
            ),
            f(
                "java",
                r##"// say each file's type: S3 guesses none, and a browser downloads what has none
String kind = URLConnection.guessContentTypeFromName(k);
s3.putObject(r -> r.bucket(b).key(k).contentType(kind == null ? "application/octet-stream" : kind), RequestBody.fromBytes(body));"##,
            ),
            f(
                "go",
                r##"// say each file's type: S3 guesses none, and a browser downloads what has none
kind := mime.TypeByExtension(path.Ext(k))
_, err := s3c.PutObject(ctx, &s3.PutObjectInput{Bucket: &b, Key: &k, Body: bytes.NewReader(body), ContentType: &kind})
if err != nil {
    return err
}"##,
            ),
            f(
                "js",
                r##"// say each file's type: S3 guesses none, and a browser downloads what has none
const types = { html: "text/html; charset=utf-8", css: "text/css", js: "text/javascript", svg: "image/svg+xml" };
const kind = types[k.split(".").at(-1)] ?? "application/octet-stream";
await s3.send(new PutObjectCommand({ Bucket: b, Key: k, Body: body, ContentType: kind }));"##,
            ),
            f(
                RUST_AWS,
                r##"// say each file's type: S3 guesses none, and a browser downloads what has none
let kind = match k.rsplit('.').next() {
    Some("html") => "text/html; charset=utf-8",
    Some("css") => "text/css",
    Some("js") => "text/javascript",
    Some("svg") => "image/svg+xml",
    _ => "application/octet-stream",
};
s3.put_object().bucket(b).key(k).content_type(kind).body(body.into()).send().await?;"##,
            ),
        ],
        "obs.cachedlong" => vec![
            f(
                "python",
                r##"# a year for a name never written again (a hash or a number in it); one written again is asked for anew each time
s3.put_object(Bucket=b, Key=k, Body=body, CacheControl="no-cache")"##,
            ),
            f(
                ASYNCIO,
                r##"# a year for a name never written again (a hash or a number in it); one written again is asked for anew each time
await s3.put_object(Bucket=b, Key=k, Body=body, CacheControl="no-cache")"##,
            ),
            f(
                "java",
                r##"// a year for a name never written again (a hash or a number in it); one written again is asked for anew each time
s3.putObject(r -> r.bucket(b).key(k).cacheControl("no-cache"), RequestBody.fromBytes(body));"##,
            ),
            f(
                "go",
                r##"// a year for a name never written again (a hash or a number in it); one written again is asked for anew each time
_, err := s3c.PutObject(ctx, &s3.PutObjectInput{Bucket: &b, Key: &k, Body: bytes.NewReader(body), CacheControl: aws.String("no-cache")})
if err != nil {
    return err
}"##,
            ),
            f(
                "js",
                r##"// a year for a name never written again (a hash or a number in it); one written again is asked for anew each time
await s3.send(new PutObjectCommand({ Bucket: b, Key: k, Body: body, CacheControl: "no-cache" }));"##,
            ),
            f(
                RUST_AWS,
                r##"// a year for a name never written again (a hash or a number in it); one written again is asked for anew each time
s3.put_object().bucket(b).key(k).cache_control("no-cache").body(body.into()).send().await?;"##,
            ),
        ],
        "obs.tagged" => vec![
            f(
                "python",
                r##"# the tags go with the object: one request, and no moment without them
from urllib.parse import urlencode
s3.put_object(Bucket=b, Key=k, Body=body, Tagging=urlencode({"kind": "invoice"}))"##,
            ),
            f(
                ASYNCIO,
                r##"# the tags go with the object: one request, and no moment without them
from urllib.parse import urlencode
await s3.put_object(Bucket=b, Key=k, Body=body, Tagging=urlencode({"kind": "invoice"}))"##,
            ),
            f(
                "java",
                r##"// the tags go with the object: one request, and no moment without them
s3.putObject(r -> r.bucket(b).key(k).tagging("kind=invoice"), RequestBody.fromBytes(body));"##,
            ),
            f(
                "go",
                r##"// the tags go with the object: one request, and no moment without them
_, err := s3c.PutObject(ctx, &s3.PutObjectInput{Bucket: &b, Key: &k, Body: bytes.NewReader(body), Tagging: aws.String("kind=invoice")})
if err != nil {
    return err
}"##,
            ),
            f(
                "js",
                r##"// the tags go with the object: one request, and no moment without them
await s3.send(new PutObjectCommand({ Bucket: b, Key: k, Body: body, Tagging: "kind=invoice" }));"##,
            ),
            f(
                RUST_AWS,
                r##"// the tags go with the object: one request, and no moment without them
s3.put_object().bucket(b).key(k).tagging("kind=invoice").body(body.into()).send().await?;"##,
            ),
        ],
        _ => vec![],
    }
}
