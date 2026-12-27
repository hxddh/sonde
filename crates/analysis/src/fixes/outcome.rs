//! The fixes for what a run came to ([`crate::detect`]'s `outcome`, 49.0):
//! each in boto3, aiobotocore, Java, Go, JavaScript and the AWS SDK for
//! Rust.

use super::{ASYNCIO, Fix, RUST_AWS, f};

pub(super) fn for_key(key: &str) -> Vec<Fix> {
    match key {
        "obs.neverread" => vec![
            f(
                "python",
                r##"# go by the names done, not by a place or a time to go on from: list all of them, read those not among the done
done = {o["Key"].removeprefix(out) for page in s3.get_paginator("list_objects_v2").paginate(Bucket=b, Prefix=out) for o in page.get("Contents", [])}
names = [o["Key"].removeprefix(p) for page in s3.get_paginator("list_objects_v2").paginate(Bucket=b, Prefix=p) for o in page.get("Contents", [])]
todo = [name for name in names if name not in done]"##,
            ),
            f(
                ASYNCIO,
                r##"# go by the names done, not by a place or a time to go on from: list all of them, read those not among the done
done = {o["Key"].removeprefix(out) async for page in s3.get_paginator("list_objects_v2").paginate(Bucket=b, Prefix=out) for o in page.get("Contents", [])}
names = [o["Key"].removeprefix(p) async for page in s3.get_paginator("list_objects_v2").paginate(Bucket=b, Prefix=p) for o in page.get("Contents", [])]
todo = [name for name in names if name not in done]"##,
            ),
            f(
                "java",
                r##"// go by the names done, not by a place or a time to go on from: list all of them, read those not among the done
Set<String> done = s3.listObjectsV2Paginator(r -> r.bucket(b).prefix(out)).contents().stream().map(o -> o.key().substring(out.length())).collect(Collectors.toSet());
List<String> todo = s3.listObjectsV2Paginator(r -> r.bucket(b).prefix(p)).contents().stream().map(o -> o.key().substring(p.length())).filter(name -> !done.contains(name)).toList();"##,
            ),
            f(
                "go",
                r##"// go by the names done, not by a place or a time to go on from: of all there are (keys), read those not among the done
read := map[string]bool{} // the names already dealt with, kept between rounds
var todo []string
for _, k := range keys {
    if !read[strings.TrimPrefix(k, prefix)] {
        todo = append(todo, k)
    }
}"##,
            ),
            f(
                "js",
                r##"// go by the names done, not by a place or a time to go on from: list all of them, read those not among the done
const names = async (at) => {
  const all = [];
  for await (const page of paginateListObjectsV2({ client: s3 }, { Bucket: b, Prefix: at })) all.push(...(page.Contents ?? []).map((o) => o.Key.slice(at.length)));
  return all;
};
const done = new Set(await names(out));
const todo = (await names(p)).filter((name) => !done.has(name));"##,
            ),
            f(
                RUST_AWS,
                r##"// go by the names done, not by a place or a time to go on from: list all of them, read those not among the done
let mut todo = Vec::new();
let mut pages = s3.list_objects_v2().bucket(b).prefix(p).into_paginator().send();
while let Some(page) = pages.try_next().await? {
    todo.extend(page.contents().iter().filter_map(|o| o.key()).filter(|k| !done.contains(*k)).map(str::to_string));
}"##,
            ),
        ],
        "obs.unusednames" => vec![
            f(
                "python",
                r##"# is this one there? ask for it by its name (or list the folder once, before the loop, and look in the set)
from botocore.exceptions import ClientError
try:
    s3.head_object(Bucket=b, Key=k)
    there = True
except ClientError as e:
    if e.response["Error"]["Code"] != "404":
        raise
    there = False"##,
            ),
            f(
                ASYNCIO,
                r##"# is this one there? ask for it by its name (or list the folder once, before the loop, and look in the set)
from botocore.exceptions import ClientError
try:
    await s3.head_object(Bucket=b, Key=k)
    there = True
except ClientError as e:
    if e.response["Error"]["Code"] != "404":
        raise
    there = False"##,
            ),
            f(
                "java",
                r##"// is this one there? ask for it by its name (or list the folder once, before the loop, and look in the set)
boolean there;
try {
    s3.headObject(r -> r.bucket(b).key(k));
    there = true;
} catch (NoSuchKeyException e) {
    there = false;
}"##,
            ),
            f(
                "go",
                r##"// is this one there? ask for it by its name (or list the folder once, before the loop, and look in the map)
there := true
if _, err := s3c.HeadObject(ctx, &s3.HeadObjectInput{Bucket: &b, Key: &k}); err != nil {
    var none *types.NotFound
    if !errors.As(err, &none) {
        return err
    }
    there = false
}"##,
            ),
            f(
                "js",
                r##"// is this one there? ask for it by its name (or list the folder once, before the loop, and look in the set)
const there = await s3.send(new HeadObjectCommand({ Bucket: b, Key: k })).then(() => true, (e) => {
  if (e.name === "NotFound") return false;
  throw e;
});"##,
            ),
            f(
                RUST_AWS,
                r##"// is this one there? ask for it by its name (or list the folder once, before the loop, and look in the set)
let there = match s3.head_object().bucket(b).key(k).send().await {
    Ok(_) => true,
    Err(e) if e.as_service_error().is_some_and(|e| e.is_not_found()) => false,
    Err(e) => return Err(e.into()),
};"##,
            ),
        ],
        "obs.readagain" => vec![
            f(
                "python",
                r##"# ask for the bytes used, no more: a file object reads ahead at each open and seek, and throws it away
part = s3.get_object(Bucket=b, Key=k, Range=f"bytes={start}-{end}")["Body"].read()
# (s3fs: fs.cat_file(path, start=start, end=end + 1), or fs.open(path, cache_type="none"); or open once, outside the loop)"##,
            ),
            f(
                ASYNCIO,
                r##"# ask for the bytes used, no more: a file object reads ahead at each open and seek, and throws it away
part = await (await s3.get_object(Bucket=b, Key=k, Range=f"bytes={start}-{end}"))["Body"].read()"##,
            ),
            f(
                "java",
                r##"// ask for the bytes used, no more: a stream opened at an offset reads on to the object's end
byte[] part = s3.getObjectAsBytes(r -> r.bucket(b).key(k).range("bytes=" + start + "-" + end)).asByteArray();"##,
            ),
            f(
                "go",
                r##"// ask for the bytes used, no more: a reader opened at an offset reads on to the object's end
out, err := s3c.GetObject(ctx, &s3.GetObjectInput{Bucket: &b, Key: &k, Range: aws.String(fmt.Sprintf("bytes=%d-%d", start, end))})
if err != nil {
    return err
}
defer out.Body.Close()"##,
            ),
            f(
                "js",
                r##"// ask for the bytes used, no more: a stream opened at an offset reads on to the object's end
const part = await (await s3.send(new GetObjectCommand({ Bucket: b, Key: k, Range: `bytes=${start}-${end}` }))).Body.transformToByteArray();"##,
            ),
            f(
                RUST_AWS,
                r##"// ask for the bytes used, no more: a reader opened at an offset reads on to the object's end
let part = s3.get_object().bucket(b).key(k).range(format!("bytes={start}-{end}")).send().await?.body.collect().await?.into_bytes();"##,
            ),
        ],
        _ => Vec::new(),
    }
}
