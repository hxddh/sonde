//! What to change in the program, by SDK: each finding a few lines of code
//! that act on it (the change, not a whole program), and what acting on
//! every finding would leave of a run (`what_if`). An engine's own setting
//! comes first where its requests are an engine's ([`crate::engines`]).

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use reqlog::Record;
use serde::Serialize;

use crate::episode::Observation;
use crate::profile::Profile;

pub(crate) mod asyncio;
mod consequence;
mod failed;
mod kept;
mod lost;
mod missed;
mod outcome;
mod passed;
mod said;
mod wrong;
pub use asyncio::ASYNCIO;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Fix {
    /// `python` (boto3), `python-asyncio` (aiobotocore), `java`, `go`, `js`, `rust` (object_store), `rust-aws` (the
    /// AWS SDK for Rust), or `config` for a store's or an engine's setting.
    pub sdk: &'static str,
    /// The change, its first line a comment that says it.
    pub code: Cow<'static, str>,
    /// The engine's setting it changes, when it is one: what an agent edits.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub setting: Option<crate::engines::Setting>,
}

fn f(sdk: &'static str, code: &'static str) -> Fix {
    imported(Fix {
        sdk,
        code: Cow::Borrowed(code),
        setting: None,
    })
}

/// A JavaScript fix with the imports it needs, after its first comment
/// lines: each command, paginator and waiter of `@aws-sdk/client-s3` it
/// names, `Upload` of `@aws-sdk/lib-storage`, `NodeHttpHandler`, node's
/// `createHash` (36.0: a fix pasted as it is did not run). Others as they are.
pub fn imported(fix: Fix) -> Fix {
    if fix.sdk != "js" || fix.code.lines().any(|l| l.starts_with("import ")) {
        return fix;
    }
    let code = fix.code.as_ref();
    let words: std::collections::BTreeSet<&str> = code
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|w| {
            (w.ends_with("Command") && w.starts_with(|c: char| c.is_ascii_uppercase()))
                || w.starts_with("paginate")
                || w.starts_with("waitUntil")
                || *w == "S3Client"
        })
        .collect();
    let mut imports = Vec::new();
    if !words.is_empty() {
        let names: Vec<&str> = words.into_iter().collect();
        imports.push(format!(
            "import {{ {} }} from \"@aws-sdk/client-s3\";",
            names.join(", ")
        ));
    }
    for (name, from) in [
        ("Upload", "@aws-sdk/lib-storage"),
        ("NodeHttpHandler", "@smithy/node-http-handler"),
        ("createHash", "node:crypto"),
    ] {
        let used = code
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .any(|w| w == name);
        if used {
            imports.push(format!("import {{ {name} }} from \"{from}\";"));
        }
    }
    if imports.is_empty() {
        return fix;
    }
    let lines: Vec<&str> = code.lines().collect();
    let head = lines.iter().take_while(|l| l.starts_with("//")).count();
    let mut out: Vec<String> = lines[..head].iter().map(|l| l.to_string()).collect();
    out.extend(imports);
    out.extend(lines[head..].iter().map(|l| l.to_string()));
    Fix {
        code: Cow::Owned(out.join("\n")),
        ..fix
    }
}

/// A finding's fixes once it is said another way (`key`): its engine's
/// kept, and the SDKs' only where it had them (its engine's requests had
/// none).
pub fn rekeyed(old: Vec<Fix>, key: &str) -> Vec<Fix> {
    let sdks = old.iter().any(|f| f.sdk != "config");
    let own: Vec<Fix> = old.into_iter().filter(|f| f.setting.is_some()).collect();
    let engine = !own.is_empty();
    let general = for_key(key)
        .into_iter()
        .filter(|f| (sdks || f.sdk == "config") && !(f.sdk == "config" && engine));
    own.into_iter().chain(general).collect()
}

/// The SDK's own setting that turns its retries on, by language (`python`,
/// `java`, `go`, `js`, `rust-aws`): what a trial advises when no failed request was
/// sent again. The mode named, standard: every AWS SDK's default since
/// 2026-11-10 (botocore 1.44.0, Java 2.58, Go v2 1.48), 3 attempts and a
/// retry quota; the attempts left at that default, which is not what turned
/// them off. Retries and nothing else: no pool, no adaptive mode.
pub fn retries_on(sdk: &str) -> Option<&'static str> {
    Some(match sdk {
        "python" => "boto3.client(\"s3\", config=Config(retries={\"mode\": \"standard\"}))",
        ASYNCIO => {
            "get_session().create_client(\"s3\", config=AioConfig(retries={\"mode\": \"standard\"}))"
        }
        "java" => {
            "S3Client.builder().overrideConfiguration(o -> o.retryStrategy(RetryMode.STANDARD)).build()"
        }
        "go" => "config.LoadDefaultConfig(ctx, config.WithRetryMode(aws.RetryModeStandard))",
        "js" => "new S3Client({ retryMode: \"standard\" })",
        RUST_AWS => {
            "aws_config::defaults(BehaviorVersion::latest()).retry_config(RetryConfig::standard()).load().await"
        }
        _ => return None,
    })
}

/// The SDK's own setting that allows `n` attempts in standard mode, by
/// language: what a trial advises when each failed request was given up
/// after the same number of attempts (`slowdown:3` against the default),
/// `n` more than it saw. The one place the attempts are what to change.
/// botocore's `max_attempts` counts retries alone: `total_max_attempts` is
/// the attempts.
pub fn more_attempts(sdk: &str, n: u32) -> Option<String> {
    Some(match sdk {
        "python" => format!(
            "boto3.client(\"s3\", config=Config(retries={{\"mode\": \"standard\", \"total_max_attempts\": {n}}}))"
        ),
        ASYNCIO => format!(
            "get_session().create_client(\"s3\", config=AioConfig(retries={{\"mode\": \"standard\", \"total_max_attempts\": {n}}}))"
        ),
        "java" => format!(
            "S3Client.builder().overrideConfiguration(o -> o.retryStrategy(AwsRetryStrategy.standardRetryStrategy().toBuilder().maxAttempts({n}).build())).build()"
        ),
        "go" => format!(
            "config.LoadDefaultConfig(ctx, config.WithRetryMode(aws.RetryModeStandard), config.WithRetryMaxAttempts({n}))"
        ),
        "js" => format!("new S3Client({{ retryMode: \"standard\", maxAttempts: {n} }})"),
        RUST_AWS => format!(
            "aws_config::defaults(BehaviorVersion::latest()).retry_config(RetryConfig::standard().with_max_attempts({n})).load().await"
        ),
        _ => return None,
    })
}

/// The changes that act on a finding, by its phrase key.
pub fn for_key(key: &str) -> Vec<Fix> {
    let mut all = by_key(key);
    if let Some(fix) = asyncio::for_key(key) {
        let after = all.iter().position(|f| f.sdk == "python");
        all.insert(after.map_or(0, |i| i + 1), fix);
    }
    all
}

fn by_key(key: &str) -> Vec<Fix> {
    match key {
        "obs.hot" | "obs.hot.mixed" | "obs.hot.many" => cached(false, false),
        "obs.rangeagain" => cached(true, false),
        "obs.small" => packed(true, false),
        "obs.smallreads" => packed(false, true),
        "obs.serial" => at_once("GET", false, false),
        "obs.headget" | "obs.headget.one" => vec![
            f(
                "python",
                "# GET alone: its response carries what HEAD would\nobj = s3.get_object(Bucket=b, Key=k)\nsize, etag = obj[\"ContentLength\"], obj[\"ETag\"]",
            ),
            f(
                "java",
                "// GET alone: its response carries what HEAD would\nResponseInputStream<GetObjectResponse> obj = s3.getObject(r -> r.bucket(b).key(k));\nlong size = obj.response().contentLength();",
            ),
            f(
                "go",
                "// GET alone: its response carries what HEAD would\nout, err := s3c.GetObject(ctx, &s3.GetObjectInput{Bucket: &b, Key: &k})\nif err != nil {\n    return err\n}\ndefer out.Body.Close()\nsize := aws.ToInt64(out.ContentLength)",
            ),
            f(
                "js",
                "// GET alone: its response carries what HEAD would\nconst obj = await s3.send(new GetObjectCommand({ Bucket: b, Key: k }));\nconst size = obj.ContentLength;",
            ),
            f(
                "rust",
                "// GET alone: its result carries what HEAD would (object_store)\nlet obj = store.get(&path).await?;\nlet (size, etag) = (obj.meta.size, obj.meta.e_tag.clone());",
            ),
            f(
                RUST_AWS,
                r##"// GET alone: its response carries what HEAD would
let obj = s3.get_object().bucket(b).key(k).send().await?;
let (size, etag) = (obj.content_length(), obj.e_tag().map(str::to_owned));"##,
            ),
        ],
        "obs.hot.head" => vec![
            f(
                "python",
                r##"# ask HEAD once and keep what it said (size, ETag) until the program writes the object
said = {}
def head(key):
    if key not in said:
        h = s3.head_object(Bucket=b, Key=key)
        said[key] = (h["ContentLength"], h["ETag"])
    return said[key]
def write(key, body):
    s3.put_object(Bucket=b, Key=key, Body=body)
    said.pop(key, None)  # after a delete or a copy onto it too"##,
            ),
            f(
                "rust",
                r##"// ask HEAD once and keep what it said (size, ETag) until the program writes the object (object_store)
async fn head(store: &dyn ObjectStore, said: &mut HashMap<Path, object_store::ObjectMeta>, path: &Path) -> Result<object_store::ObjectMeta, Box<dyn Error + Send + Sync>> {
    if let Some(meta) = said.get(path) {
        return Ok(meta.clone());
    }
    let meta = store.head(path).await?;
    said.insert(path.clone(), meta.clone());
    Ok(meta)
}
// (said.remove(path) after the program writes, deletes or copies onto it)"##,
            ),
            f(
                RUST_AWS,
                r##"// ask HEAD once and keep what it said (size, ETag) until the program writes the object
async fn head(s3: &Client, said: &mut HashMap<String, (Option<i64>, Option<String>)>, b: &str, k: &str) -> Result<(Option<i64>, Option<String>), Box<dyn Error + Send + Sync>> {
    if let Some(meta) = said.get(k) {
        return Ok(meta.clone());
    }
    let h = s3.head_object().bucket(b).key(k).send().await?;
    let meta = (h.content_length(), h.e_tag().map(str::to_owned));
    said.insert(k.to_owned(), meta.clone());
    Ok(meta)
}
// (said.remove(k) after the program writes, deletes or copies onto it)"##,
            ),
        ],
        "obs.nearranges" => vec![
            f(
                "python",
                r##"# read neighbouring ranges in one request: ask from the first byte to the last, then slice
ranges = [(0, 65535), (81920, 163839), (200000, 262143)]
start, end = ranges[0][0], ranges[-1][1]
span = s3.get_object(Bucket=b, Key=k, Range=f"bytes={start}-{end}")["Body"].read()
parts = [span[a - start:z - start + 1] for a, z in ranges]"##,
            ),
            f(
                "rust",
                "// read neighbouring ranges in one call: get_ranges reads those less than 1 MiB apart in one request (object_store)\nlet ranges = [0..65_536, 81_920..163_840, 200_000..262_144];\nlet parts: Vec<Bytes> = store.get_ranges(&path, &ranges).await?;",
            ),
            f(
                RUST_AWS,
                r##"// read neighbouring ranges in one request: ask from the first byte to the last, then slice
let ranges = [(0u64, 65_535u64), (81_920, 163_839), (200_000, 262_143)];
let (start, end) = (ranges[0].0, ranges[ranges.len() - 1].1);
let span = s3.get_object().bucket(b).key(k).range(format!("bytes={start}-{end}")).send().await?.body.collect().await?.into_bytes();
let parts: Vec<Bytes> = ranges.iter().map(|&(a, z)| span.slice((a - start) as usize..=(z - start) as usize)).collect();"##,
            ),
        ],
        "obs.connections" | "obs.connections.line" => vec![
            f(
                "python",
                "# one client for the whole program, made once: each new client opens connections of its own\ns3 = boto3.client(\"s3\")\n\ndef fetch(key):\n    return s3.get_object(Bucket=b, Key=key)[\"Body\"].read()",
            ),
            f(
                "java",
                "// one client for the whole program, made once and passed around: each new client opens connections of its own\nS3Client shared = S3Client.create();\nbyte[] body = shared.getObjectAsBytes(r -> r.bucket(b).key(k)).asByteArray();",
            ),
            f(
                "go",
                "// one client for the whole program, made once and passed around: each new client opens connections of its own\ncfg, err := config.LoadDefaultConfig(ctx)\nif err != nil {\n    return err\n}\nshared := s3.NewFromConfig(cfg)\nout, err := shared.GetObject(ctx, &s3.GetObjectInput{Bucket: &b, Key: &k})\nif err != nil {\n    return err\n}\ndefer out.Body.Close()",
            ),
            f(
                "js",
                "// one client for the whole program, made once and passed around: each new client opens connections of its own\nconst shared = new S3Client({});\nconst body = await (await shared.send(new GetObjectCommand({ Bucket: b, Key: k }))).Body.transformToByteArray();",
            ),
            f(
                RUST_AWS,
                "// one client for the whole program, made once and passed around (it is cheap to clone): each new client opens connections of its own\nlet shared = Client::new(&aws_config::load_defaults(BehaviorVersion::latest()).await);\nlet body = shared.get_object().bucket(b).key(k).send().await?.body.collect().await?.into_bytes();",
            ),
        ],
        "obs.checksum" => vec![
            f(
                "python",
                "# send a checksum only where the operation needs one: the store is not AWS and refuses the one newer SDKs add unasked\n# (or AWS_REQUEST_CHECKSUM_CALCULATION=when_required in the environment)\nfrom botocore.config import Config\ns3 = boto3.client(\"s3\", config=Config(request_checksum_calculation=\"when_required\", response_checksum_validation=\"when_required\"))",
            ),
            f(
                "java",
                "// send a checksum only where the operation needs one: the store is not AWS and refuses the one newer SDKs add unasked\n// (or AWS_REQUEST_CHECKSUM_CALCULATION=when_required in the environment)\nS3Client s3 = S3Client.builder()\n    .requestChecksumCalculation(RequestChecksumCalculation.WHEN_REQUIRED)\n    .responseChecksumValidation(ResponseChecksumValidation.WHEN_REQUIRED)\n    .build();",
            ),
            f(
                "go",
                "// send a checksum only where the operation needs one: the store is not AWS and refuses the one newer SDKs add unasked\n// (or AWS_REQUEST_CHECKSUM_CALCULATION=when_required in the environment)\ncfg, err := config.LoadDefaultConfig(ctx,\n    config.WithRequestChecksumCalculation(aws.RequestChecksumCalculationWhenRequired),\n    config.WithResponseChecksumValidation(aws.ResponseChecksumValidationWhenRequired),\n)\nif err != nil {\n    return err\n}\ns3c = s3.NewFromConfig(cfg)",
            ),
            f(
                "js",
                "// send a checksum only where the operation needs one: the store is not AWS and refuses the one newer SDKs add unasked\n// (or AWS_REQUEST_CHECKSUM_CALCULATION=when_required in the environment)\nconst s3 = new S3Client({ requestChecksumCalculation: \"WHEN_REQUIRED\", responseChecksumValidation: \"WHEN_REQUIRED\" });",
            ),
            f(
                RUST_AWS,
                "// send a checksum only where the operation needs one: the store is not AWS and refuses the one newer SDKs add unasked\n// (or AWS_REQUEST_CHECKSUM_CALCULATION=when_required in the environment)\nlet conf = aws_sdk_s3::config::Builder::from(&aws_config::load_defaults(BehaviorVersion::latest()).await)\n    .request_checksum_calculation(aws_sdk_s3::config::RequestChecksumCalculation::WhenRequired)\n    .response_checksum_validation(aws_sdk_s3::config::ResponseChecksumValidation::WhenRequired)\n    .build();\nlet s3 = Client::from_conf(conf);",
            ),
        ],
        "obs.rename" => vec![f(
            "config",
            "# Spark: the S3A magic committer (Hadoop 3.3+), no rename\nspark.hadoop.fs.s3a.committer.name=magic\nspark.sql.sources.commitProtocolClass=org.apache.spark.internal.io.cloud.PathOutputCommitProtocol\nspark.sql.parquet.output.committer.class=org.apache.spark.internal.io.cloud.BindingParquetOutputCommitter",
        )],
        "obs.markers" => vec![
            f(
                "config",
                "# keep markers: no delete after each file written beneath one (the default from Hadoop 3.4.0;\n# every client of the bucket marker-aware: Hadoop 3.2.2+ or 3.3.1+)\nspark.hadoop.fs.s3a.directory.marker.retention=keep",
            ),
            f(
                "python",
                "# Arrow writes one for each folder unless told not to: S3 needs none\nimport pyarrow.dataset as ds\nds.write_dataset(table, p, format=\"parquet\", filesystem=fs, create_dir=False)",
            ),
        ],
        "obs.listed" => vec![
            f(
                "python",
                "# list the prefix once; look keys up in the result\nkeys = {o[\"Key\"] for page in s3.get_paginator(\"list_objects_v2\").paginate(Bucket=b, Prefix=p) for o in page.get(\"Contents\", [])}",
            ),
            f(
                "java",
                "// list the prefix once; look keys up in the result\nSet<String> keys = s3.listObjectsV2Paginator(r -> r.bucket(b).prefix(p)).contents().stream().map(S3Object::key).collect(Collectors.toSet());",
            ),
            f(
                "go",
                "// list the prefix once; look keys up in the result\nkeys := map[string]bool{}\nfor p := s3.NewListObjectsV2Paginator(s3c, &s3.ListObjectsV2Input{Bucket: &b, Prefix: &prefix}); p.HasMorePages(); {\n    page, err := p.NextPage(ctx)\n    if err != nil { return err }\n    for _, o := range page.Contents { keys[*o.Key] = true }\n}",
            ),
            f(
                "js",
                "// list the prefix once; look keys up in the result\nconst keys = new Set();\nfor await (const page of paginateListObjectsV2({ client: s3 }, { Bucket: b, Prefix: p })) for (const o of page.Contents ?? []) keys.add(o.Key);",
            ),
            f(
                "rust",
                "// list the prefix once; look keys up in the result (object_store)\nlet keys: HashSet<Path> = store.list(Some(&prefix)).map_ok(|m| m.location).try_collect().await?;",
            ),
            f(
                RUST_AWS,
                r##"// list the prefix once; look keys up in the result
let mut keys = HashSet::new();
let mut pages = s3.list_objects_v2().bucket(b).prefix(p).into_paginator().send();
while let Some(page) = pages.next().await {
    keys.extend(page?.contents().iter().filter_map(|o| o.key().map(str::to_owned)));
}"##,
            ),
        ],
        "obs.deletes" => vec![
            f(
                "python",
                "# up to 1,000 keys a request; a key not deleted is in Errors, not raised\nfor i in range(0, len(keys), 1000):\n    out = s3.delete_objects(Bucket=b, Delete={\"Objects\": [{\"Key\": k} for k in keys[i:i + 1000]], \"Quiet\": True})\n    if out.get(\"Errors\"):\n        raise RuntimeError(f\"not deleted: {out['Errors']}\")",
            ),
            f(
                "java",
                "// up to 1,000 keys a request; a key not deleted is in errors(), not thrown\nfor (int i = 0; i < keys.size(); i += 1000) {\n    List<ObjectIdentifier> ids = keys.subList(i, Math.min(i + 1000, keys.size())).stream().map(k -> ObjectIdentifier.builder().key(k).build()).toList();\n    DeleteObjectsResponse out = s3.deleteObjects(r -> r.bucket(b).delete(d -> d.objects(ids).quiet(true)));\n    if (!out.errors().isEmpty()) throw new IllegalStateException(\"not deleted: \" + out.errors());\n}",
            ),
            f(
                "go",
                "// up to 1,000 keys a request; a key not deleted is in out.Errors, not err\nfor i := 0; i < len(keys); i += 1000 {\n    var ids []types.ObjectIdentifier\n    for _, k := range keys[i:min(i+1000, len(keys))] { ids = append(ids, types.ObjectIdentifier{Key: aws.String(k)}) }\n    out, err := s3c.DeleteObjects(ctx, &s3.DeleteObjectsInput{Bucket: &b, Delete: &types.Delete{Objects: ids, Quiet: aws.Bool(true)}})\n    if err != nil { return err }\n    if len(out.Errors) > 0 { return fmt.Errorf(\"%d not deleted, the first %s: %s\", len(out.Errors), aws.ToString(out.Errors[0].Key), aws.ToString(out.Errors[0].Message)) }\n}",
            ),
            f(
                "js",
                "// up to 1,000 keys a request; a key not deleted is in Errors, not thrown\nfor (let i = 0; i < keys.length; i += 1000) {\n  const out = await s3.send(new DeleteObjectsCommand({ Bucket: b, Delete: { Objects: keys.slice(i, i + 1000).map((Key) => ({ Key })), Quiet: true } }));\n  if (out.Errors?.length) throw new Error(`not deleted: ${JSON.stringify(out.Errors)}`);\n}",
            ),
            f(
                "rust",
                "// up to 1,000 keys a request: object_store's S3 sends delete_stream as DeleteObjects\nlet paths = futures::stream::iter(paths.into_iter().map(Ok)).boxed();\nstore.delete_stream(paths).try_collect::<Vec<_>>().await?;",
            ),
            f(
                RUST_AWS,
                r##"// up to 1,000 keys a request; a key not deleted is in errors(), not an Err
for chunk in keys.chunks(1000) {
    let ids = chunk.iter().map(|k| ObjectIdentifier::builder().key(k).build()).collect::<Result<Vec<_>, _>>()?;
    let out = s3.delete_objects().bucket(b).delete(Delete::builder().set_objects(Some(ids)).quiet(true).build()?).send().await?;
    if let Some(e) = out.errors().first() {
        return Err(format!("{} not deleted, the first {:?}: {:?}", out.errors().len(), e.key(), e.message()).into());
    }
}"##,
            ),
        ],
        "obs.rmw" | "obs.rmw.log" | "obs.rmw.one" => vec![
            f(
                "python",
                "# write back only over what was read: another writer's change fails it (412), not lost\nobj = s3.get_object(Bucket=b, Key=k)\ns3.put_object(Bucket=b, Key=k, Body=changed(obj[\"Body\"].read()), IfMatch=obj[\"ETag\"])  # on 412, read again",
            ),
            f(
                "java",
                "// write back only over what was read: another writer's change fails it (412), not lost\nResponseBytes<GetObjectResponse> obj = s3.getObjectAsBytes(r -> r.bucket(b).key(k));\ns3.putObject(r -> r.bucket(b).key(k).ifMatch(obj.response().eTag()), RequestBody.fromBytes(changed(obj.asByteArray())));",
            ),
            f(
                "go",
                "// write back only over what was read: another writer's change fails it (412), not lost\nobj, err := s3c.GetObject(ctx, &s3.GetObjectInput{Bucket: &b, Key: &k})\nif err != nil {\n    return err\n}\ndefer obj.Body.Close()\n_, err = s3c.PutObject(ctx, &s3.PutObjectInput{Bucket: &b, Key: &k, Body: changed(obj.Body), IfMatch: obj.ETag})",
            ),
            f(
                "js",
                "// write back only over what was read: another writer's change fails it (412), not lost\nconst obj = await s3.send(new GetObjectCommand({ Bucket: b, Key: k }));\nawait s3.send(new PutObjectCommand({ Bucket: b, Key: k, Body: changed(await obj.Body.transformToString()), IfMatch: obj.ETag }));",
            ),
            f(
                RUST_AWS,
                r##"// write back only over what was read: another writer's change fails it (412), not lost
let obj = s3.get_object().bucket(b).key(k).send().await?;
let etag = obj.e_tag().map(str::to_owned);
let body = changed(obj.body.collect().await?.into_bytes());
s3.put_object().bucket(b).key(k).body(body.into()).set_if_match(etag).send().await?; // on 412, read again"##,
            ),
        ],
        "obs.polled" => vec![
            f(
                "python",
                "# back off between tries (1 s, doubling, up to a minute) until your loop's own deadline\n# (`deadline`, in seconds: its tries times its wait): fewer requests, not less time (it may\n# see the key a wait late); better, an event from its writer\nimport time\nfrom botocore.exceptions import ClientError\nwait, until = 1, time.monotonic() + deadline\nwhile True:\n    try:\n        s3.head_object(Bucket=b, Key=k)\n        break\n    except ClientError as e:\n        if e.response[\"Error\"][\"Code\"] != \"404\" or time.monotonic() > until:\n            raise\n        time.sleep(wait)\n        wait = min(wait * 2, 60)",
            ),
            f(
                "java",
                "// a waiter backs off between tries until your loop's own deadline (`deadline`, in seconds: its\n// tries times its wait): fewer requests, not less time (it may see the key a wait late)\ns3.waiter().waitUntilObjectExists(r -> r.bucket(b).key(k), c -> c.waitTimeout(Duration.ofSeconds(deadline)));",
            ),
            f(
                "go",
                "// a waiter backs off between tries until your loop's own deadline (`deadline`, in seconds: its\n// tries times its wait): fewer requests, not less time (it may see the key a wait late)\nerr := s3.NewObjectExistsWaiter(s3c, func(o *s3.ObjectExistsWaiterOptions) { o.MinDelay = time.Second }).Wait(ctx, &s3.HeadObjectInput{Bucket: &b, Key: &k}, time.Duration(deadline)*time.Second)",
            ),
            f(
                "js",
                "// a waiter backs off between tries until your loop's own deadline (`deadline`, in seconds: its\n// tries times its wait): fewer requests, not less time (it may see the key a wait late)\nawait waitUntilObjectExists({ client: s3, maxWaitTime: deadline, minDelay: 1 }, { Bucket: b, Key: k });",
            ),
            f(
                RUST_AWS,
                r##"// a waiter backs off between tries until your loop's own deadline (`deadline`, in seconds: its
// tries times its wait): fewer requests, not less time (it may see the key a wait late)
s3.wait_until_object_exists().bucket(b).key(k).wait(Duration::from_secs(deadline)).await?;"##,
            ),
        ],
        "obs.small.parts" => vec![
            f(
                "python",
                "# one PUT under the threshold\nfrom boto3.s3.transfer import TransferConfig\ns3.upload_file(path, b, k, Config=TransferConfig(multipart_threshold=64 * 1024 * 1024))",
            ),
            f(
                "java",
                "// one PUT under the threshold\nS3TransferManager.builder().s3Client(S3AsyncClient.crtBuilder().thresholdInBytes(64L << 20).build()).build();",
            ),
            f(
                "go",
                "// one PUT under the threshold\nup := manager.NewUploader(s3c, func(u *manager.Uploader) { u.PartSize = 64 << 20 })",
            ),
            f(
                "js",
                "// one PUT under the threshold\nnew Upload({ client: s3, params, partSize: 64 * 1024 * 1024 })",
            ),
        ],
        "obs.throttled" | "obs.throttled.rate" => vec![
            f(
                "python",
                "# adaptive retries back off on 503 SlowDown\nfrom botocore.config import Config\ns3 = boto3.client(\"s3\", config=Config(retries={\"mode\": \"adaptive\", \"max_attempts\": 10}))",
            ),
            f(
                "java",
                "// adaptive retries back off on 503 SlowDown\nS3Client.builder().overrideConfiguration(o -> o.retryStrategy(AwsRetryStrategy.adaptiveRetryStrategy())).build();",
            ),
            f(
                "go",
                "// adaptive retries back off on 503 SlowDown\ncfg, err := config.LoadDefaultConfig(ctx, config.WithRetryMode(aws.RetryModeAdaptive))",
            ),
            f(
                "js",
                "// adaptive retries back off on 503 SlowDown\nnew S3Client({ retryMode: \"adaptive\", maxAttempts: 10 })",
            ),
            f(
                RUST_AWS,
                r##"// adaptive retries back off on 503 SlowDown
let config = aws_config::defaults(BehaviorVersion::latest()).retry_config(RetryConfig::adaptive().with_max_attempts(10)).load().await;"##,
            ),
        ],
        "obs.prefixrate.reads" | "obs.prefixrate.writes" => vec![
            f(
                "python",
                "# spread keys over prefixes: a hash before the name (every reader names keys so)\nimport hashlib\nkey = f\"{hashlib.md5(name.encode()).hexdigest()[:2]}/{name}\"",
            ),
            f(
                "java",
                "// spread keys over prefixes: a hash before the name (every reader names keys so)\nString key = String.format(\"%02x/%s\", name.hashCode() & 0xff, name);",
            ),
            f(
                "go",
                "// spread keys over prefixes: a hash before the name (every reader names keys so)\nkey := fmt.Sprintf(\"%02x/%s\", crc32.ChecksumIEEE([]byte(name))&0xff, name)",
            ),
            f(
                "js",
                "// spread keys over prefixes: a hash before the name (every reader names keys so)\nconst key = `${createHash(\"md5\").update(name).digest(\"hex\").slice(0, 2)}/${name}`;",
            ),
            f(
                RUST_AWS,
                r##"// spread keys over prefixes: a hash before the name (every reader names keys so)
let key = format!("{:02x}/{name}", name.bytes().fold(0u8, |h, c| h.wrapping_mul(31).wrapping_add(c)));"##,
            ),
        ],
        "obs.unfinished" => vec![f(
            "config",
            "# a lifecycle rule that aborts them, added to the bucket's own rules (a put of\n# the rules replaces them all; this keeps them): a dry run, then --yes\nsonde bucket lifecycle --bucket BUCKET --days 7",
        )],
        "obs.orphans" => vec![
            f(
                "python",
                "# files no commit names: the table's own cleanup removes them\nfrom deltalake import DeltaTable\nDeltaTable(uri).vacuum(retention_hours=168, dry_run=False)",
            ),
            f(
                "java",
                "// files no commit names: the table's own cleanup removes them\nspark.sql(\"CALL catalog.system.remove_orphan_files(table => 'db.events', older_than => TIMESTAMP '2026-01-01 00:00:00')\");",
            ),
        ],
        "obs.wholeread" => vec![
            f(
                "python",
                "# read the ranges used, not the whole object (pyarrow reads a Parquet file's footer, then its columns)
import pyarrow.parquet as pq, pyarrow.fs as pafs
table = pq.read_table(f\"{b}/{k}\", columns=[\"id\", \"ts\"], filesystem=pafs.S3FileSystem())",
            ),
            f(
                "java",
                "// read the ranges used, not the whole object
byte[] part = s3.getObjectAsBytes(r -> r.bucket(b).key(k).range(\"bytes=\" + start + \"-\" + end)).asByteArray();",
            ),
            f(
                "go",
                "// read the ranges used, not the whole object
out, err := s3c.GetObject(ctx, &s3.GetObjectInput{Bucket: &b, Key: &k, Range: aws.String(fmt.Sprintf(\"bytes=%d-%d\", start, end))})
if err != nil {
    return err
}
defer out.Body.Close()",
            ),
            f(
                "js",
                "// read the ranges used, not the whole object
const part = await s3.send(new GetObjectCommand({ Bucket: b, Key: k, Range: `bytes=${start}-${end}` }));",
            ),
            f(
                RUST_AWS,
                r##"// read the ranges used, not the whole object
let part = s3.get_object().bucket(b).key(k).range(format!("bytes={start}-{end}")).send().await?;"##,
            ),
        ],
        "obs.crawl" => vec![
            f(
                "python",
                "# one manifest names the files: read it, not every prefix (or the table's metadata: Iceberg, Delta)
import json
files = json.loads(s3.get_object(Bucket=b, Key=f\"{prefix}_manifest.json\")[\"Body\"].read())",
            ),
            f(
                "java",
                "// one manifest names the files: read it, not every prefix (or the table's metadata: Iceberg, Delta)
String manifest = s3.getObjectAsBytes(r -> r.bucket(b).key(prefix + \"_manifest.json\")).asUtf8String();",
            ),
            f(
                "go",
                "// one manifest names the files: read it, not every prefix (or the table's metadata: Iceberg, Delta)
out, err := s3c.GetObject(ctx, &s3.GetObjectInput{Bucket: &b, Key: aws.String(prefix + \"_manifest.json\")})
if err != nil {
    return err
}
defer out.Body.Close()",
            ),
            f(
                "js",
                "// one manifest names the files: read it, not every prefix (or the table's metadata: Iceberg, Delta)
const manifest = JSON.parse(await (await s3.send(new GetObjectCommand({ Bucket: b, Key: `${prefix}_manifest.json` }))).Body.transformToString());",
            ),
            f(
                RUST_AWS,
                r##"// one manifest names the files: read it, not every prefix (or the table's metadata: Iceberg, Delta)
let manifest = s3.get_object().bucket(b).key(format!("{prefix}_manifest.json")).send().await?.body.collect().await?.into_bytes();"##,
            ),
        ],
        "obs.pages" => vec![
            f(
                "python",
                "# pages of 1,000 keys, S3's most: no MaxKeys, no PageSize\nkeys = [o[\"Key\"] for page in s3.get_paginator(\"list_objects_v2\").paginate(Bucket=b, Prefix=p) for o in page.get(\"Contents\", [])]",
            ),
            f(
                "java",
                "// pages of 1,000 keys, S3's most: no maxKeys\nList<String> all = s3.listObjectsV2Paginator(r -> r.bucket(b).prefix(p)).contents().stream().map(S3Object::key).toList();",
            ),
            f(
                "go",
                "// pages of 1,000 keys, S3's most: no MaxKeys\nvar all []string\nfor pages := s3.NewListObjectsV2Paginator(s3c, &s3.ListObjectsV2Input{Bucket: &b, Prefix: &prefix}); pages.HasMorePages(); {\n    page, err := pages.NextPage(ctx)\n    if err != nil {\n        return err\n    }\n    for _, o := range page.Contents {\n        all = append(all, *o.Key)\n    }\n}",
            ),
            f(
                "js",
                "// pages of 1,000 keys, S3's most: no MaxKeys, no pageSize\nconst all = [];\nfor await (const page of paginateListObjectsV2({ client: s3 }, { Bucket: b, Prefix: p })) all.push(...(page.Contents ?? []).map((o) => o.Key));",
            ),
            f(
                RUST_AWS,
                r##"// pages of 1,000 keys, S3's most: no max_keys
let mut all = Vec::new();
let mut pages = s3.list_objects_v2().bucket(b).prefix(p).into_paginator().send();
while let Some(page) = pages.try_next().await? {
    all.extend(page.contents().iter().filter_map(|o| o.key().map(str::to_owned)));
}"##,
            ),
        ],
        "obs.copied" => vec![
            f(
                "python",
                "# the store copies it: its bytes never leave it (up to 5 GB; s3.copy(...) for any size, with a HEAD first)\ns3.copy_object(CopySource={\"Bucket\": b, \"Key\": k}, Bucket=b, Key=key)",
            ),
            f(
                "java",
                "// the store copies it: its bytes never leave it (up to 5 GB; S3TransferManager.copy for any size)\ns3.copyObject(r -> r.sourceBucket(b).sourceKey(k).destinationBucket(b).destinationKey(key));",
            ),
            f(
                "go",
                "// the store copies it: its bytes never leave it (up to 5 GB; larger, UploadPartCopy)\n_, err := s3c.CopyObject(ctx, &s3.CopyObjectInput{CopySource: aws.String(b + \"/\" + url.PathEscape(k)), Bucket: &b, Key: &key})\nif err != nil {\n    return err\n}",
            ),
            f(
                "js",
                "// the store copies it: its bytes never leave it (up to 5 GB; larger, UploadPartCopyCommand)\nawait s3.send(new CopyObjectCommand({ CopySource: `${b}/${encodeURIComponent(k)}`, Bucket: b, Key: key }));",
            ),
            f(
                "rust",
                "// the store copies it: its bytes never leave it (object_store; up to 5 GB)\nstore.copy(&from, &to).await?;",
            ),
            f(
                RUST_AWS,
                r##"// the store copies it: its bytes never leave it (up to 5 GB; the source URL-encoded)
s3.copy_object().copy_source(format!("{b}/{k}")).bucket(b).key(key).send().await?;"##,
            ),
        ],
        "obs.rewritten" => vec![
            f(
                "python",
                r##"# keep a hash of what was last written of each key, and write only what differs
import hashlib
wrote = {}
def write(key, body):
    was = hashlib.sha256(body).digest()
    if wrote.get(key) != was:
        s3.put_object(Bucket=b, Key=key, Body=body)
        wrote[key] = was"##,
            ),
            f(
                "java",
                r##"// keep what was last written of each key, and write only what differs
Map<String, byte[]> wrote = new ConcurrentHashMap<>();
void write(String key, byte[] body) {
    if (Arrays.equals(wrote.get(key), body)) return; // (large bodies: keep a hash)
    s3.putObject(r -> r.bucket(b).key(key), RequestBody.fromBytes(body));
    wrote.put(key, body);
}"##,
            ),
            f(
                "go",
                r##"// keep a hash of what was last written of each key, and write only what differs
var wrote sync.Map // of the package: kept from one call to the next

func write(ctx context.Context, k string, body []byte) error {
    was := sha256.Sum256(body)
    if last, ok := wrote.Load(k); ok && last == was {
        return nil
    }
    if _, err := s3c.PutObject(ctx, &s3.PutObjectInput{Bucket: &b, Key: &k, Body: bytes.NewReader(body)}); err != nil {
        return err
    }
    wrote.Store(k, was)
    return nil
}"##,
            ),
            f(
                "js",
                r##"// keep a hash of what was last written of each key, and write only what differs
const wrote = new Map();
async function write(k, Body) {
  const was = createHash("sha256").update(Body).digest("hex");
  if (wrote.get(k) === was) return;
  await s3.send(new PutObjectCommand({ Bucket: b, Key: k, Body }));
  wrote.set(k, was);
}"##,
            ),
            f(
                RUST_AWS,
                r##"// keep what was last written of each key, and write only what differs
async fn write(s3: &Client, wrote: &mut HashMap<String, Bytes>, b: &str, k: &str, body: Bytes) -> Result<(), Box<dyn Error + Send + Sync>> {
    if wrote.get(k) == Some(&body) {
        return Ok(()); // (large bodies: keep a hash)
    }
    s3.put_object().bucket(b).key(k).body(body.clone().into()).send().await?;
    wrote.insert(k.to_owned(), body);
    Ok(())
}"##,
            ),
        ],
        "obs.unread" => vec![
            f(
                "python",
                r##"# HEAD for what the object is; for a part of it, a GET of those bytes alone
size = s3.head_object(Bucket=b, Key=k)["ContentLength"]
part = s3.get_object(Bucket=b, Key=k, Range=f"bytes={start}-{end}")["Body"].read()"##,
            ),
            f(
                "java",
                "// HEAD for what the object is; for a part of it, a GET of those bytes alone\nlong size = s3.headObject(r -> r.bucket(b).key(k)).contentLength();\nbyte[] part = s3.getObjectAsBytes(r -> r.bucket(b).key(k).range(\"bytes=\" + start + \"-\" + end)).asByteArray();",
            ),
            f(
                "go",
                "// HEAD for what the object is; for a part of it, a GET of those bytes alone\nhead, err := s3c.HeadObject(ctx, &s3.HeadObjectInput{Bucket: &b, Key: &k}) // head.ContentLength, head.ETag\nif err != nil {\n    return err\n}\nout, err := s3c.GetObject(ctx, &s3.GetObjectInput{Bucket: &b, Key: &k, Range: aws.String(fmt.Sprintf(\"bytes=%d-%d\", start, min(end, *head.ContentLength-1)))})\nif err != nil {\n    return err\n}\ndefer out.Body.Close()",
            ),
            f(
                "js",
                "// HEAD for what the object is; for a part of it, a GET of those bytes alone\nconst { ContentLength } = await s3.send(new HeadObjectCommand({ Bucket: b, Key: k }));\nconst part = await (await s3.send(new GetObjectCommand({ Bucket: b, Key: k, Range: `bytes=${start}-${end}` }))).Body.transformToByteArray();",
            ),
            f(
                "rust",
                "// HEAD for what the object is; for a part of it, a GET of those bytes alone (object_store)\nlet size = store.head(&path).await?.size;\nlet part = store.get_range(&path, 0..size.min(1024)).await?;",
            ),
            f(
                RUST_AWS,
                r##"// HEAD for what the object is; for a part of it, a GET of those bytes alone
let size = s3.head_object().bucket(b).key(k).send().await?.content_length();
let part = s3.get_object().bucket(b).key(k).range(format!("bytes={start}-{end}")).send().await?.body.collect().await?.into_bytes();"##,
            ),
        ],
        "obs.clockkeys" | "obs.nameorder" | "obs.raced" | "obs.passedover" | "obs.movedfirst" => {
            passed::for_key(key)
        }
        "obs.nameinuse" | "obs.staleround" | "obs.ownoutput" | "obs.misspelt" | "obs.deletedinuse" | "obs.tagslost" | "obs.renewed" | "obs.notstored" => {
            consequence::for_key(key)
        }
        "obs.failed" | "obs.failed.read" => failed::for_key(key),
        "obs.partlost" | "obs.emptied" | "obs.sweptunread" | "obs.offsetlost" | "obs.abortedinuse" | "obs.classlost" => {
            lost::for_key(key)
        }
        "obs.metaignored" | "obs.storedasked" | "obs.mirrored" | "obs.stoppedatgap" | "obs.elsewhere" => {
            missed::for_key(key)
        }
        "obs.neverread" | "obs.unusednames" | "obs.readagain" => outcome::for_key(key),
        "obs.overlap" | "obs.laterlook" | "obs.deletednewer" | "obs.untyped" | "obs.cachedlong" | "obs.tagged" => said::for_key(key),
        "obs.latekeys" | "obs.leftover" | "obs.metalost" | "obs.coldsmall" | "obs.coldsmall.gone"
        | "obs.piecemeal" => kept::for_key(key),
        _ => wrong::for_key(key),
    }
}

/// The changes that act on a finding, from its requests (`rs`): small
/// objects packed as what they are (records as JSONL, media as tar shards),
/// requests sent at once by the operation they are, what is read again kept
/// until the program writes it when it does between its reads (`rewritten`),
/// kept a minute at a time where the program lives longer (`aged`),
/// a loop that comes back to its keys sent a round at a time (`rounds`).
/// [`for_key`] for the rest.
pub fn for_finding(
    key: &str,
    rs: &[&Record],
    rewritten: bool,
    aged: bool,
    rounds: bool,
) -> Vec<Fix> {
    match key {
        "obs.hot" | "obs.hot.mixed" | "obs.hot.many" if aged && !rewritten => kept_a_minute(),
        "obs.hot" | "obs.hot.mixed" | "obs.hot.many" => cached(false, rewritten),
        "obs.rangeagain" => cached(true, rewritten),
        "obs.small" => packed(true, media(rs)),
        "obs.smallreads" => packed(false, media(rs)),
        "obs.serial" => at_once(operation(rs), transferred(rs), rounds),
        _ => for_key(key),
    }
}

/// Whether most of `rs` are media or other binary files, by their keys'
/// extension: what is packed in tar shards, where records are packed as
/// lines.
fn media(rs: &[&Record]) -> bool {
    const MEDIA: &[&str] = &[
        "jpg", "jpeg", "png", "gif", "webp", "bmp", "tif", "tiff", "heic", "mp3", "wav", "flac",
        "ogg", "mp4", "mov", "avi", "mkv", "webm", "npy", "npz", "pt", "bin", "pdf",
    ];
    let is_media = |r: &&&Record| {
        r.key
            .as_deref()
            .and_then(|k| k.rsplit_once('.'))
            .is_some_and(|(_, x)| MEDIA.contains(&x.to_ascii_lowercase().as_str()))
    };
    rs.iter().filter(is_media).count() * 2 > rs.len()
}

/// The operation most of `rs` are: `GET`, `PUT`, `HEAD`, `DELETE`, a
/// listing (`LIST`) or an upload's parts (`PART`).
fn operation(rs: &[&Record]) -> &'static str {
    let mut n = [0usize; 6];
    for r in rs {
        let op = if r.kind.starts_with("ListObjects") {
            "LIST"
        } else if r.kind == "UploadPart" {
            "PART"
        } else {
            r.method.as_str()
        };
        if let Some(i) = OPS.iter().position(|o| *o == op) {
            n[i] += 1;
        }
    }
    let most = (0..OPS.len())
        .max_by_key(|i| (n[*i], OPS.len() - i))
        .unwrap_or(0);
    OPS[most]
}

/// Whether most of `rs` were sent by boto3's own transfers (`upload_file`,
/// `download_file`), as their user agent says (`m/…,G`, botocore's
/// `S3_TRANSFER`): what is at once there is the transfer's to say.
fn transferred(rs: &[&Record]) -> bool {
    let by_transfer = |r: &&&Record| {
        crate::episode::header(r, "user-agent").is_some_and(|ua| {
            ua.split_whitespace()
                .filter_map(|w| w.strip_prefix("m/"))
                .any(|m| m.split(',').any(|f| f == "G"))
        })
    };
    rs.iter().filter(by_transfer).count() * 2 > rs.len()
}

fn owned(sdk: &'static str, code: String) -> Fix {
    imported(Fix {
        sdk,
        code: Cow::Owned(code),
        setting: None,
    })
}

/// Read once and kept: a key (`range` false) or a range of one. For the
/// run, when the program only reads it; when it also writes it between its
/// reads (`rewritten`), until it writes it: the copy is dropped on each
/// write, as the finding counts it (each stretch between writes read once).
/// A copy kept past the program's own write would answer what it replaced.
fn cached(range: bool, rewritten: bool) -> Vec<Fix> {
    let what = match (range, rewritten) {
        (false, false) => "read it once, keep it for the run",
        (true, false) => "read each range once and keep it (a Parquet footer, an index)",
        (false, true) => {
            "read it once and keep it until the program writes it: its copy is dropped on each write"
        }
        (true, true) => {
            "read each range once and keep it until the program writes the object: its ranges are dropped on each write"
        }
    };
    // python: a function kept by its arguments while nothing writes; a
    // dictionary the write empties of the key when something does
    let py = match (range, rewritten) {
        (false, false) => {
            "from functools import lru_cache\n@lru_cache(maxsize=1024)\ndef read(key):\n    return s3.get_object(Bucket=b, Key=key)[\"Body\"].read()"
        }
        (true, false) => {
            "from functools import lru_cache\n@lru_cache(maxsize=1024)\ndef read_range(key, start, end):\n    return s3.get_object(Bucket=b, Key=key, Range=f\"bytes={start}-{end}\")[\"Body\"].read()"
        }
        (false, true) => {
            r##"kept = {}
def read(key):
    if key not in kept:
        kept[key] = s3.get_object(Bucket=b, Key=key)["Body"].read()
    return kept[key]
def write(key, body):
    s3.put_object(Bucket=b, Key=key, Body=body)
    kept.pop(key, None)  # after a delete or a copy onto it too"##
        }
        (true, true) => {
            r##"kept = {}
def read_range(key, start, end):
    if (key, start, end) not in kept:
        kept[key, start, end] = s3.get_object(Bucket=b, Key=key, Range=f"bytes={start}-{end}")["Body"].read()
    return kept[key, start, end]
def write(key, body):
    s3.put_object(Bucket=b, Key=key, Body=body)
    for at in [at for at in kept if at[0] == key]:  # after a delete or a copy onto it too
        del kept[at]"##
        }
    };
    // (java, go, js, the AWS SDK for Rust): the read, and the write that
    // drops what was kept of the key
    let (java, go, js, rust) = if range {
        (
            r##"Map<String, byte[]> cache = new ConcurrentHashMap<>();
byte[] read(String key, String range) {
    return cache.computeIfAbsent(key + "\n" + range, x -> s3.getObjectAsBytes(r -> r.bucket(b).key(key).range(range)).asByteArray());
}"##,
            r##"var cache sync.Map // of the package: kept from one call to the next

func readRange(ctx context.Context, k, rng string) ([]byte, error) {
    if v, ok := cache.Load(k + "\n" + rng); ok {
        return v.([]byte), nil
    }
    out, err := s3c.GetObject(ctx, &s3.GetObjectInput{Bucket: &b, Key: &k, Range: &rng})
    if err != nil {
        return nil, err
    }
    defer out.Body.Close()
    body, err := io.ReadAll(out.Body)
    if err != nil {
        return nil, err
    }
    cache.Store(k+"\n"+rng, body)
    return body, nil
}"##,
            r##"const cache = new Map();
async function readRange(k, Range) {
  const at = `${k}\n${Range}`;
  if (!cache.has(at)) {
    const obj = await s3.send(new GetObjectCommand({ Bucket: b, Key: k, Range }));
    cache.set(at, await obj.Body.transformToByteArray());
  }
  return cache.get(at);
}"##,
            r##"async fn read_range(s3: &Client, cache: &mut HashMap<(String, String), Bytes>, b: &str, k: &str, range: &str) -> Result<Bytes, Box<dyn Error + Send + Sync>> {
    let at = (k.to_owned(), range.to_owned());
    if let Some(body) = cache.get(&at) {
        return Ok(body.clone());
    }
    let body = s3.get_object().bucket(b).key(k).range(range).send().await?.body.collect().await?.into_bytes();
    cache.insert(at, body.clone());
    Ok(body)
}"##,
        )
    } else {
        (
            r##"Map<String, byte[]> cache = new ConcurrentHashMap<>();
byte[] read(String key) {
    return cache.computeIfAbsent(key, x -> s3.getObjectAsBytes(r -> r.bucket(b).key(key)).asByteArray());
}"##,
            r##"var cache sync.Map // of the package: kept from one call to the next

func read(ctx context.Context, k string) ([]byte, error) {
    if v, ok := cache.Load(k); ok {
        return v.([]byte), nil
    }
    out, err := s3c.GetObject(ctx, &s3.GetObjectInput{Bucket: &b, Key: &k})
    if err != nil {
        return nil, err
    }
    defer out.Body.Close()
    body, err := io.ReadAll(out.Body)
    if err != nil {
        return nil, err
    }
    cache.Store(k, body)
    return body, nil
}"##,
            r##"const cache = new Map();
async function read(k) {
  if (!cache.has(k)) {
    const obj = await s3.send(new GetObjectCommand({ Bucket: b, Key: k }));
    cache.set(k, await obj.Body.transformToByteArray());
  }
  return cache.get(k);
}"##,
            r##"async fn read(s3: &Client, cache: &mut HashMap<String, Bytes>, b: &str, k: &str) -> Result<Bytes, Box<dyn Error + Send + Sync>> {
    if let Some(body) = cache.get(k) {
        return Ok(body.clone());
    }
    let body = s3.get_object().bucket(b).key(k).send().await?.body.collect().await?.into_bytes();
    cache.insert(k.to_owned(), body.clone());
    Ok(body)
}"##,
        )
    };
    let (java_w, go_w, js_w, rust_w) = match (rewritten, range) {
        (false, _) => ("", "", "", ""),
        (true, false) => (
            r##"
void write(String key, byte[] body) {
    s3.putObject(r -> r.bucket(b).key(key), RequestBody.fromBytes(body));
    cache.remove(key); // after a delete or a copy onto it too
}"##,
            r##"

func write(ctx context.Context, k string, body []byte) error {
    _, err := s3c.PutObject(ctx, &s3.PutObjectInput{Bucket: &b, Key: &k, Body: bytes.NewReader(body)})
    cache.Delete(k) // after a delete or a copy onto it too
    return err
}"##,
            r##"
async function write(k, Body) {
  await s3.send(new PutObjectCommand({ Bucket: b, Key: k, Body }));
  cache.delete(k); // after a delete or a copy onto it too
}"##,
            r##"
async fn write(s3: &Client, cache: &mut HashMap<String, Bytes>, b: &str, k: &str, body: Bytes) -> Result<(), Box<dyn Error + Send + Sync>> {
    s3.put_object().bucket(b).key(k).body(body.into()).send().await?;
    cache.remove(k); // after a delete or a copy onto it too
    Ok(())
}"##,
        ),
        (true, true) => (
            r##"
void write(String key, byte[] body) {
    s3.putObject(r -> r.bucket(b).key(key), RequestBody.fromBytes(body));
    cache.keySet().removeIf(at -> at.startsWith(key + "\n")); // after a delete or a copy onto it too
}"##,
            r##"

func write(ctx context.Context, k string, body []byte) error {
    _, err := s3c.PutObject(ctx, &s3.PutObjectInput{Bucket: &b, Key: &k, Body: bytes.NewReader(body)})
    cache.Range(func(at, _ any) bool { // after a delete or a copy onto it too
        if strings.HasPrefix(at.(string), k+"\n") {
            cache.Delete(at)
        }
        return true
    })
    return err
}"##,
            r##"
async function write(k, Body) {
  await s3.send(new PutObjectCommand({ Bucket: b, Key: k, Body }));
  for (const at of [...cache.keys()]) if (at.startsWith(`${k}\n`)) cache.delete(at); // after a delete or a copy onto it too
}"##,
            r##"
async fn write(s3: &Client, cache: &mut HashMap<(String, String), Bytes>, b: &str, k: &str, body: Bytes) -> Result<(), Box<dyn Error + Send + Sync>> {
    s3.put_object().bucket(b).key(k).body(body.into()).send().await?;
    cache.retain(|at, _| at.0 != k); // after a delete or a copy onto it too
    Ok(())
}"##,
        ),
    };
    vec![
        owned("python", format!("# {what}\n{py}")),
        asyncio::cached(what, range, rewritten),
        owned("java", format!("// {what}\n{java}{java_w}")),
        owned("go", format!("// {what}\n{go}{go_w}")),
        owned("js", format!("// {what}\n{js}{js_w}")),
        owned(RUST_AWS, format!("// {what}\n{rust}{rust_w}")),
    ]
}

/// A key read once and kept for a minute, by a program that lives longer
/// than what it reads may stay the same (a service's configuration, 56.0):
/// kept for good, a change would never be seen.
fn kept_a_minute() -> Vec<Fix> {
    let what = "keep it for a minute, then read it again: a change is seen within one, and each process keeps its own";
    vec![
        owned(
            "python",
            format!(
                r##"# {what}
import time
kept = {{}}
def read(key, seconds=60):
    until, body = kept.get(key, (0, None))
    if body is None or time.monotonic() >= until:
        body = s3.get_object(Bucket=b, Key=key)["Body"].read()
        kept[key] = (time.monotonic() + seconds, body)
    return body"##
            ),
        ),
        asyncio::kept_a_minute(what),
        owned(
            "java",
            format!(
                r##"// {what}
record Kept(long until, byte[] body) {{}}
Map<String, Kept> cache = new ConcurrentHashMap<>();
byte[] read(String key) {{
    return cache.compute(key, (k, was) -> was != null && System.nanoTime() - was.until() < 0 ? was
        : new Kept(System.nanoTime() + 60_000_000_000L, s3.getObjectAsBytes(r -> r.bucket(b).key(key)).asByteArray())).body();
}}"##
            ),
        ),
        owned(
            "go",
            format!(
                r##"// {what}
type kept struct {{
    until time.Time
    body  []byte
}}

var cache sync.Map // of the package: kept from one call to the next

func read(ctx context.Context, k string) ([]byte, error) {{
    if v, ok := cache.Load(k); ok && time.Now().Before(v.(kept).until) {{
        return v.(kept).body, nil
    }}
    out, err := s3c.GetObject(ctx, &s3.GetObjectInput{{Bucket: &b, Key: &k}})
    if err != nil {{
        return nil, err
    }}
    defer out.Body.Close()
    body, err := io.ReadAll(out.Body)
    if err != nil {{
        return nil, err
    }}
    cache.Store(k, kept{{time.Now().Add(time.Minute), body}})
    return body, nil
}}"##
            ),
        ),
        owned(
            "js",
            format!(
                r##"// {what}
const cache = new Map();
async function read(k, ms = 60_000) {{
  const was = cache.get(k);
  if (was && performance.now() < was.until) return was.body;
  const obj = await s3.send(new GetObjectCommand({{ Bucket: b, Key: k }}));
  const body = await obj.Body.transformToByteArray();
  cache.set(k, {{ until: performance.now() + ms, body }});
  return body;
}}"##
            ),
        ),
        owned(
            RUST_AWS,
            format!(
                r##"// {what}
async fn read(s3: &Client, cache: &mut HashMap<String, (std::time::Instant, Bytes)>, b: &str, k: &str) -> Result<Bytes, Box<dyn Error + Send + Sync>> {{
    if let Some((_, body)) = cache.get(k).filter(|(at, _)| at.elapsed() < Duration::from_secs(60)) {{
        return Ok(body.clone());
    }}
    let body = s3.get_object().bucket(b).key(k).send().await?.body.collect().await?.into_bytes();
    cache.insert(k.to_owned(), (std::time::Instant::now(), body.clone()));
    Ok(body)
}}"##
            ),
        ),
    ]
}

/// Small objects packed many to one: written so (`write`), or read so; as
/// lines of records (JSONL; Parquet for columns), or as tar shards for media.
fn packed(write: bool, media: bool) -> Vec<Fix> {
    let head = match (write, media) {
        (true, false) => {
            "many records in one object (JSONL, or Parquet for columns), not one object each"
        }
        (true, true) => "many files in one tar shard, not one object each",
        (false, false) => "read a batch of records at a time (JSONL), not one object each",
        (false, true) => "read a tar shard of files at a time, not one object each",
    };
    // (python, java, go, js, the AWS SDK for Rust): the whole of each, its
    // key's extension filled in below
    let (py, java, go, js, rust): (&str, &str, &str, &str, &str) = match (write, media) {
        (true, false) => (
            r##"import json
body = "\n".join(json.dumps(e) for e in batch).encode()
s3.put_object(Bucket=b, Key=f"{prefix}{batch_id}.jsonl", Body=body)"##,
            r##"String body = batch.stream().map(Object::toString).collect(Collectors.joining("\n"));
s3.putObject(r -> r.bucket(b).key(prefix + batchId + ".jsonl"), RequestBody.fromString(body));"##,
            r##"body := bytes.Join(batch, []byte("\n"))
_, err := s3c.PutObject(ctx, &s3.PutObjectInput{Bucket: &b, Key: aws.String(prefix + batchID + ".jsonl"), Body: bytes.NewReader(body)})"##,
            r##"const Body = batch.map((e) => JSON.stringify(e)).join("\n");
await s3.send(new PutObjectCommand({ Bucket: b, Key: `${prefix}${batchId}.jsonl`, Body }));"##,
            r##"let body = batch.join("\n");
s3.put_object().bucket(b).key(format!("{prefix}{batch_id}.jsonl")).body(body.into_bytes().into()).send().await?;"##,
        ),
        (true, true) => (
            r##"import io, tarfile
body = io.BytesIO()
with tarfile.open(fileobj=body, mode="w") as tar:
    for name, path in files:
        tar.add(path, arcname=name)
s3.put_object(Bucket=b, Key=f"{prefix}{batch_id}.tar", Body=body.getvalue())"##,
            r##"byte[] body = tarOf(files); // TarArchiveOutputStream over a ByteArrayOutputStream
s3.putObject(r -> r.bucket(b).key(prefix + batchId + ".tar"), RequestBody.fromBytes(body));"##,
            r##"var body bytes.Buffer
tw := tar.NewWriter(&body)
for name, data := range files { // a header and the bytes of each file
    if err := tw.WriteHeader(&tar.Header{Name: name, Mode: 0o644, Size: int64(len(data))}); err != nil {
        return err
    }
    if _, err := tw.Write(data); err != nil {
        return err
    }
}
if err := tw.Close(); err != nil {
    return err
}
_, err := s3c.PutObject(ctx, &s3.PutObjectInput{Bucket: &b, Key: aws.String(prefix + batchID + ".tar"), Body: bytes.NewReader(body.Bytes())})"##,
            r##"const Body = tarOf(files); // tar-stream: one entry a file
await s3.send(new PutObjectCommand({ Bucket: b, Key: `${prefix}${batchId}.tar`, Body }));"##,
            "",
        ),
        (false, false) => (
            r##"import json
body = s3.get_object(Bucket=b, Key=f"{prefix}{batch_id}.jsonl")["Body"]
records = [json.loads(line) for line in body.iter_lines() if line]"##,
            r##"ResponseInputStream<GetObjectResponse> body = s3.getObject(r -> r.bucket(b).key(prefix + batchId + ".jsonl"));
List<String> records = new String(body.readAllBytes(), StandardCharsets.UTF_8).lines().filter(line -> !line.isEmpty()).toList();"##,
            r##"out, err := s3c.GetObject(ctx, &s3.GetObjectInput{Bucket: &b, Key: aws.String(prefix + batchID + ".jsonl")})
if err != nil {
    return err
}
defer out.Body.Close()
var records [][]byte
sc := bufio.NewScanner(out.Body) // a record a line (one over 64 KiB: sc.Buffer first)
for sc.Scan() {
    if len(sc.Bytes()) > 0 {
        records = append(records, bytes.Clone(sc.Bytes()))
    }
}
if err := sc.Err(); err != nil {
    return err
}"##,
            r##"const { Body } = await s3.send(new GetObjectCommand({ Bucket: b, Key: `${prefix}${batchId}.jsonl` }));
const records = (await Body.transformToString()).split("\n").filter(Boolean).map((line) => JSON.parse(line));"##,
            r##"let body = s3.get_object().bucket(b).key(format!("{prefix}{batch_id}.jsonl")).send().await?.body.collect().await?.into_bytes();
let records: Vec<&[u8]> = body.split(|c| *c == b'\n').filter(|line| !line.is_empty()).collect();"##,
        ),
        (false, true) => (
            r##"import tarfile
body = s3.get_object(Bucket=b, Key=f"{prefix}{batch_id}.tar")["Body"]
tar = tarfile.open(fileobj=body, mode="r|")  # each member a file"##,
            r##"ResponseInputStream<GetObjectResponse> body = s3.getObject(r -> r.bucket(b).key(prefix + batchId + ".tar"));
TarArchiveInputStream tar = new TarArchiveInputStream(body); // each entry a file"##,
            r##"out, err := s3c.GetObject(ctx, &s3.GetObjectInput{Bucket: &b, Key: aws.String(prefix + batchID + ".tar")})
if err != nil {
    return err
}
defer out.Body.Close()
tr := tar.NewReader(out.Body) // each entry a file"##,
            r##"const { Body } = await s3.send(new GetObjectCommand({ Bucket: b, Key: `${prefix}${batchId}.tar` }));
const entries = untar(Body); // tar-stream: each entry a file"##,
            "",
        ),
    };
    let mut all = vec![
        owned("python", format!("# {head}\n{py}")),
        asyncio::packed(head, write, media),
    ];
    let rest = [
        ("java", "//", java),
        ("go", "//", go),
        ("js", "//", js),
        (RUST_AWS, "//", rust),
    ]
    .into_iter()
    .filter(|(_, _, code)| !code.is_empty())
    .map(|(sdk, comment, code)| owned(sdk, format!("{comment} {head}\n{code}")));
    all.extend(rest);
    all
}

/// The operations requests one after another are sent at once as
/// ([`operation`], [`at_once`]).
const OPS: [&str; 6] = ["GET", "PUT", "HEAD", "DELETE", "LIST", "PART"];

/// Requests sent eight at once instead of one after another, as the
/// operation they are ([`operation`]): of each key, each prefix listed (every
/// page of it), each part of an upload (numbered from 1, its ETag kept with
/// its number for the completion, in order). boto3's own transfers
/// (`transfer`) as transfers. A loop that comes back to its keys (`rounds`)
/// sends a round at a time, each key in it once: a write of a key sent
/// beside the one before it may be the one that is kept, whichever is last.
fn at_once(op: &str, transfer: bool, rounds: bool) -> Vec<Fix> {
    let head = match rounds && op != "PART" {
        false => "eight at once instead of one after another",
        true => {
            "eight at once, a round at a time: a key written again waits for the write before it"
        }
    };
    if op == "PART" {
        return parts_at_once(head, transfer);
    }
    // what they go over: a round's keys (a write's, with its bodies)
    let each = if op == "LIST" { "prefixes" } else { "keys" };
    let round = rounds.then_some(match op {
        "PUT" => ("bodies", "written"),
        _ => (each, "rounds"),
    });
    // (python, java's async client, go, js, object_store, the AWS SDK for
    // Rust): one request
    let (py, java, go, js, rust, aws) = match op {
        "LIST" => (
            "[o for page in s3.get_paginator(\"list_objects_v2\").paginate(Bucket=b, Prefix=k) for o in page.get(\"Contents\", [])]",
            "s3Async.listObjectsV2Paginator(r -> r.bucket(b).prefix(k)).contents().subscribe(found::add)",
            "for p := s3.NewListObjectsV2Paginator(s3c, &s3.ListObjectsV2Input{Bucket: &b, Prefix: &k}); p.HasMorePages(); {\n            page, err := p.NextPage(gctx)\n            if err != nil {\n                return err\n            }\n            mu.Lock()\n            found = append(found, page.Contents...)\n            mu.Unlock()\n        }\n        return nil",
            "async () => {\n  const found = [];\n  for await (const page of paginateListObjectsV2({ client: s3 }, { Bucket: b, Prefix: k })) found.push(...(page.Contents ?? []));\n  return found;\n}",
            "store.list_with_delimiter(Some(&p)).await",
            "s3.list_objects_v2().bucket(b).prefix(k).into_paginator().send().try_collect()",
        ),
        "PUT" => (
            match (transfer, rounds) {
                (true, false) => "s3.upload_file(paths[k], b, k)",
                (true, true) => "s3.upload_file(bodies[k], b, k)",
                _ => "s3.put_object(Bucket=b, Key=k, Body=bodies[k])",
            },
            "s3Async.putObject(r -> r.bucket(b).key(k), AsyncRequestBody.fromBytes(bodies.get(k)))",
            "_, err := s3c.PutObject(gctx, &s3.PutObjectInput{Bucket: &b, Key: &k, Body: bytes.NewReader(bodies[k])})\n        return err",
            "() => s3.send(new PutObjectCommand({ Bucket: b, Key: k, Body: bodies[k] }))",
            "store.put(&p, payloads[&p].clone().into()).await",
            "s3.put_object().bucket(b).body(bodies[&k].clone().into()).key(k).send()",
        ),
        "HEAD" => (
            "s3.head_object(Bucket=b, Key=k)",
            "s3Async.headObject(r -> r.bucket(b).key(k))",
            "_, err := s3c.HeadObject(gctx, &s3.HeadObjectInput{Bucket: &b, Key: &k})\n        return err",
            "() => s3.send(new HeadObjectCommand({ Bucket: b, Key: k }))",
            "store.head(&p).await",
            "s3.head_object().bucket(b).key(k).send()",
        ),
        "DELETE" => (
            "s3.delete_object(Bucket=b, Key=k)",
            "s3Async.deleteObject(r -> r.bucket(b).key(k))",
            "_, err := s3c.DeleteObject(gctx, &s3.DeleteObjectInput{Bucket: &b, Key: &k})\n        return err",
            "() => s3.send(new DeleteObjectCommand({ Bucket: b, Key: k }))",
            "store.delete(&p).await",
            "s3.delete_object().bucket(b).key(k).send()",
        ),
        _ => (
            if transfer {
                "s3.download_file(b, k, paths[k])"
            } else {
                "s3.get_object(Bucket=b, Key=k)[\"Body\"].read()"
            },
            "s3Async.getObject(r -> r.bucket(b).key(k), AsyncResponseTransformer.toBytes())",
            "out, err := s3c.GetObject(gctx, &s3.GetObjectInput{Bucket: &b, Key: &k})\n        if err != nil {\n            return err\n        }\n        defer out.Body.Close()\n        _, err = io.ReadAll(out.Body)\n        return err",
            // (a body not read keeps its connection: each is read here)
            "async () => (await s3.send(new GetObjectCommand({ Bucket: b, Key: k }))).Body.transformToByteArray()",
            "store.get(&p).await?.bytes().await",
            "async move { Ok::<_, Box<dyn Error + Send + Sync>>(s3.get_object().bucket(b).key(k).send().await?.body.collect().await?.into_bytes()) }",
        ),
    };
    // what a listing's pages are gathered in, declared before the requests
    let (java_found, go_found) = if op == "LIST" {
        (
            "Queue<S3Object> found = new ConcurrentLinkedQueue<>();\n",
            "var mu sync.Mutex\nvar found []types.Object\n",
        )
    } else {
        ("", "")
    };
    let python = match round {
        None => format!(
            "# {head}\nfrom concurrent.futures import ThreadPoolExecutor\nwith ThreadPoolExecutor(8) as pool:\n    results = list(pool.map(lambda k: {py}, {each}))"
        ),
        Some((each, all)) => format!(
            "# {head}\nfrom concurrent.futures import ThreadPoolExecutor\nwith ThreadPoolExecutor(8) as pool:\n    for {each} in {all}:  # a round: each key in it once\n        results = list(pool.map(lambda k: {py}, {each}))"
        ),
    };
    // (the others': what sends them at once, in a loop over the rounds)
    let keyed = matches!(round, Some(("bodies", _)));
    let turn = |start: &str, code: String, end: &str| match round {
        None => code,
        Some(_) => {
            let code: Vec<String> = code.lines().map(|l| format!("    {l}")).collect();
            format!("{start}\n{}\n{end}", code.join("\n"))
        }
    };
    let over = round.map_or(each, |(each, _)| each);
    let all = round.map_or("", |(_, all)| all);
    let java_each = if keyed { "bodies.keySet()" } else { each };
    let java = turn(
        &format!("for (var {over} : {all}) {{ // a round: each key in it once"),
        format!(
            "var all = {java_each}.stream().map(k -> {java}).toList();\nCompletableFuture.allOf(all.toArray(CompletableFuture[]::new)).join();"
        ),
        "}",
    );
    let ranged = if keyed {
        "k := range bodies"
    } else {
        &format!("_, k := range {each}")
    };
    let go = turn(
        &format!("for _, {over} := range {all} {{ // a round: each key in it once"),
        format!(
            "g, gctx := errgroup.WithContext(ctx)\ng.SetLimit(8)\nfor {ranged} {{\n    g.Go(func() error {{\n        {go}\n    }})\n}}\nif err := g.Wait(); err != nil {{\n    return err\n}}"
        ),
        "}",
    );
    let js_keys = if keyed {
        "const keys = Object.keys(bodies);\n"
    } else {
        ""
    };
    let js = turn(
        &format!("for (const {over} of {all}) {{ // a round: each key in it once"),
        format!(
            "{js_keys}const results = new Array({each}.length);\nlet next = 0;\nawait Promise.all(Array.from({{ length: 8 }}, async () => {{\n  for (let i = next++; i < {each}.length; i = next++) {{\n    const k = {each}[i];\n    results[i] = await ({js})();\n  }}\n}}));"
        ),
        "}",
    );
    let (store_over, store_each) = match keyed {
        true => ("payloads", "payloads.keys().cloned()"),
        false => ("paths", "paths"),
    };
    let by = if keyed { "&" } else { "" };
    let store = turn(
        &format!("for {store_over} in {by}{all} {{ // a round: each key in it once"),
        format!(
            "let results: Vec<_> = futures::stream::iter({store_each}).map(|p| async move {{ {rust} }}).buffered(8).try_collect().await?;"
        ),
        "}",
    );
    let aws_each = if keyed {
        "bodies.keys().cloned()"
    } else {
        each
    };
    let aws = turn(
        &format!("for {over} in {by}{all} {{ // a round: each key in it once"),
        format!(
            "let results: Vec<_> = futures::stream::iter({aws_each}).map(|k| {aws}).buffered(8).try_collect().await?;"
        ),
        "}",
    );
    vec![
        owned("python", python),
        asyncio::at_once(head, op, round),
        owned(
            "java",
            format!(
                "// {} (as many as the async client's maxConcurrency)\n{java_found}{java}",
                head.replacen("eight at once", "at once", 1)
            ),
        ),
        owned(
            "go",
            format!("// {head} (Go 1.22+: k is each turn's own)\n{go_found}{go}"),
        ),
        owned(
            "js",
            format!(
                "// {head}: eight workers, each taking the next of the keys in turn (no dependency)\n{js}"
            ),
        ),
        owned(
            "rust",
            format!("// {head} (object_store)\nlet store = &store;\n{store}"),
        ),
        owned(RUST_AWS, format!("// {head}\n{aws}")),
    ]
}

/// An upload's parts sent eight at once ([`at_once`]): each numbered from 1
/// (S3's part numbers; the chunks from 0), and each one's ETag kept with its
/// number, in the parts' order, for the completion, which names them all.
/// boto3's own transfer (`transfer`) numbers them itself: its setting.
fn parts_at_once(head: &str, transfer: bool) -> Vec<Fix> {
    let with = "each part's ETag kept with its number, in order, for the completion";
    vec![
        match transfer {
            true => f(
                "python",
                "# the parts of a file at once: boto3's transfer sends them, eight threads of its own\nfrom boto3.s3.transfer import TransferConfig\ns3.upload_file(path, b, k, Config=TransferConfig(max_concurrency=8, use_threads=True))",
            ),
            false => owned(
                "python",
                format!(
                    r##"# {head}; {with}
from concurrent.futures import ThreadPoolExecutor
def upload(n):  # part numbers start at 1
    out = s3.upload_part(Bucket=b, Key=key, UploadId=upload_id, PartNumber=n, Body=chunks[n - 1])
    return {{"PartNumber": n, "ETag": out["ETag"]}}
with ThreadPoolExecutor(8) as pool:
    parts = list(pool.map(upload, range(1, len(chunks) + 1)))
s3.complete_multipart_upload(Bucket=b, Key=key, UploadId=upload_id, MultipartUpload={{"Parts": parts}})"##
                ),
            ),
        },
        asyncio::parts_at_once(head, with),
        owned(
            "java",
            format!(
                r##"// at once instead of one after another (as many as the async client's maxConcurrency); {with}
List<CompletableFuture<CompletedPart>> all = new ArrayList<>();
for (int i = 0; i < chunks.size(); i++) {{
    int n = i + 1; // part numbers start at 1
    all.add(s3Async.uploadPart(r -> r.bucket(b).key(key).uploadId(uploadId).partNumber(n), AsyncRequestBody.fromBytes(chunks.get(n - 1)))
        .thenApply(out -> CompletedPart.builder().partNumber(n).eTag(out.eTag()).build()));
}}
List<CompletedPart> parts = all.stream().map(CompletableFuture::join).toList();
s3Async.completeMultipartUpload(r -> r.bucket(b).key(key).uploadId(uploadId).multipartUpload(m -> m.parts(parts))).join();"##
            ),
        ),
        owned(
            "go",
            format!(
                r##"// {head}; {with} (Go 1.22+: i is each turn's own)
parts := make([]types.CompletedPart, len(chunks))
g, gctx := errgroup.WithContext(ctx)
g.SetLimit(8)
for i, chunk := range chunks {{
    g.Go(func() error {{
        n := int32(i + 1) // part numbers start at 1
        out, err := s3c.UploadPart(gctx, &s3.UploadPartInput{{Bucket: &b, Key: &key, UploadId: &uploadID, PartNumber: &n, Body: bytes.NewReader(chunk)}})
        if err != nil {{
            return err
        }}
        parts[i] = types.CompletedPart{{ETag: out.ETag, PartNumber: &n}}
        return nil
    }})
}}
if err := g.Wait(); err != nil {{
    return err
}}
_, err := s3c.CompleteMultipartUpload(ctx, &s3.CompleteMultipartUploadInput{{Bucket: &b, Key: &key, UploadId: &uploadID, MultipartUpload: &types.CompletedMultipartUpload{{Parts: parts}}}})"##
            ),
        ),
        owned(
            "js",
            format!(
                r##"// {head}: eight workers, each taking the next chunk in turn (no dependency); {with}
const parts = new Array(chunks.length);
let next = 0;
await Promise.all(Array.from({{ length: 8 }}, async () => {{
  for (let i = next++; i < chunks.length; i = next++) {{
    const PartNumber = i + 1; // part numbers start at 1
    const {{ ETag }} = await s3.send(new UploadPartCommand({{ Bucket: b, Key: key, UploadId: uploadId, PartNumber, Body: chunks[i] }}));
    parts[i] = {{ PartNumber, ETag }};
  }}
}}));
await s3.send(new CompleteMultipartUploadCommand({{ Bucket: b, Key: key, UploadId: uploadId, MultipartUpload: {{ Parts: parts }} }}));"##
            ),
        ),
        // (object_store numbers an upload's parts and completes it itself)
        owned(
            "rust",
            format!(
                "// {head} (object_store)\nlet mut w = object_store::WriteMultipart::new(store.put_multipart(&path).await?);\nfor chunk in chunks {{\n    w.wait_for_capacity(8).await?;\n    w.write(&chunk);\n}}\nw.finish().await?;"
            ),
        ),
        owned(
            RUST_AWS,
            format!(
                r##"// {head}; {with}
let parts: Vec<CompletedPart> = futures::stream::iter(chunks.into_iter().enumerate())
    .map(|(i, chunk)| async move {{
        let n = i as i32 + 1; // part numbers start at 1
        let out = s3.upload_part().bucket(b).key(key).upload_id(upload_id).part_number(n).body(chunk.into()).send().await?;
        Ok::<_, aws_sdk_s3::Error>(CompletedPart::builder().part_number(n).set_e_tag(out.e_tag).build())
    }})
    .buffered(8)
    .try_collect()
    .await?;
s3.complete_multipart_upload().bucket(b).key(key).upload_id(upload_id).multipart_upload(CompletedMultipartUpload::builder().set_parts(Some(parts)).build()).send().await?;"##
            ),
        ),
    ]
}

/// The AWS SDK for Rust (`aws-sdk-s3`), as [`Fix::sdk`] names it: `rust` is
/// object_store, another API.
pub const RUST_AWS: &str = "rust-aws";

/// The language of an SDK as [`sonde_proxy::callers::sdk`] names it (`boto3
/// 1.44`): what picks the fix shown for it. None for the AWS CLI: botocore
/// underneath, and no code of the user's to change (D-258).
pub fn language(sdk: &str) -> Option<&'static str> {
    let name = sdk.split_whitespace().next().unwrap_or("");
    Some(match name {
        "boto3" | "botocore" | "s3fs" => "python",
        "aiobotocore" => ASYNCIO,
        "aws-sdk-java" | "hadoop-aws" | "hadoop" => "java",
        "aws-sdk-go" | "aws-sdk-go-v2" => "go",
        "aws-sdk-js" => "js",
        "object_store" => "rust",
        "aws-sdk-rust" => RUST_AWS,
        _ => return None,
    })
}

/// One piece of fix code sonde can print, named: what a test of the code
/// itself goes over ([`catalogue`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Snippet {
    /// The finding's key, with what varies it in brackets, and the SDK:
    /// `obs.serial[PART]/go`, `obs.hot[rewritten]/python`.
    pub id: String,
    pub fix: Fix,
}

/// Every piece of fix code this module and a trial's advice can print, for
/// every finding and every SDK: each phrase's fixes ([`for_key`]), in each
/// form its requests give them ([`for_finding`]: what is packed, the
/// operation sent at once, a key the program writes too), and each advice
/// of a trial ([`crate::trial::advice_fixes`]). Made from the phrases
/// themselves, so a fix added to any of them is in it. An engine's setting
/// ([`crate::engines`]) is made from the run's own requests and is not.
pub fn catalogue() -> Vec<Snippet> {
    let mut out = Vec::new();
    let mut add = |name: String, fixes: Vec<Fix>| {
        out.extend(fixes.into_iter().map(|fix| Snippet {
            id: format!("{name}/{}", fix.sdk),
            fix,
        }));
    };
    let mut keys: Vec<&str> = sonde_fmt::words::phrase_keys().collect();
    keys.sort_unstable();
    for key in keys {
        match key {
            "obs.hot" | "obs.hot.mixed" | "obs.hot.many" | "obs.rangeagain" => {
                add(key.into(), cached(key == "obs.rangeagain", false));
                add(
                    format!("{key}[rewritten]"),
                    cached(key == "obs.rangeagain", true),
                );
                if key != "obs.rangeagain" {
                    add(format!("{key}[aged]"), kept_a_minute());
                }
            }
            "obs.small" | "obs.smallreads" => {
                add(format!("{key}[records]"), packed(key == "obs.small", false));
                add(format!("{key}[media]"), packed(key == "obs.small", true));
            }
            "obs.serial" => {
                for op in OPS {
                    add(format!("{key}[{op}]"), at_once(op, false, false));
                    if op != "PART" {
                        add(format!("{key}[{op},rounds]"), at_once(op, false, true));
                    }
                    // (boto3's transfers: its fix alone is another)
                    if matches!(op, "GET" | "PUT" | "PART") {
                        for rounds in [false, true] {
                            let mut fixes = at_once(op, true, rounds);
                            fixes.retain(|f| f.sdk == "python");
                            if op != "PART" || !rounds {
                                let form = if rounds { ",rounds" } else { "" };
                                add(format!("{key}[{op},transfer{form}]"), fixes);
                            }
                        }
                    }
                }
            }
            _ if key.starts_with("trial.advice.") => {
                add(key.into(), crate::trial::advice_fixes(key))
            }
            _ => add(key.into(), for_key(key)),
        }
    }
    out
}

/// Of a finding's fixes, the one for the SDK that sent its requests: an
/// engine's or a store's setting whatever the SDK (an engine's first, as
/// [`crate::engines::apply`] puts it); none for an SDK sonde has no fix in
/// the language of.
pub fn for_sdk<'a>(fixes: &'a [Fix], sdk: Option<&str>) -> Option<&'a Fix> {
    let lang = sdk.and_then(language);
    fixes
        .iter()
        .find(|f| f.sdk == "config")
        .or_else(|| fixes.iter().find(|f| Some(f.sdk) == lang))
        // (a change with no request in it is said once, as Python)
        .or_else(|| {
            let python = lang == Some(ASYNCIO);
            fixes.iter().find(|f| python && f.sdk == "python")
        })
}

/// A run after acting on the findings that name what they save.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WhatIf {
    /// Before and after.
    pub requests: (usize, usize),
    /// The bytes read out of the store, before and after.
    pub bytes_out: (u64, u64),
    /// None when the run's times cannot say it (an imported log's,
    /// to the second).
    pub waiting_ms: Option<(f64, f64)>,
    pub cost: (f64, f64),
    pub currency: String,
    /// The findings it counts, and how many findings there are (all that are
    /// listed with it): only those that name what they save are counted.
    pub findings: usize,
    pub of_findings: usize,
    /// The kinds of the findings counted (`obs.hot`), as they are named.
    pub counted: Vec<String>,
    /// What its figures rest on: the run's requests counted, its waiting
    /// attributed ([`crate::depth::DERIVED`]).
    pub basis: &'static str,
    /// The time the run replayed without them is shorter by, the least and
    /// the most, its chains of requests timed again ([`crate::depth::Chains`]):
    /// modelled. None when its times are not known, it saves no time, or
    /// its chains cannot be told.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub simulated: Option<crate::depth::Range>,
    /// The program's own work beside those requests, which goes with them
    /// ([`add_work`], 45.0): in `simulated`, between the parts of it a
    /// change takes away.
    #[serde(skip_serializing_if = "is_zero_ms")]
    pub work_ms: f64,
}

impl WhatIf {
    /// Counts what its diagnoses' requests took of the program's own.
    pub(crate) fn add_work(&mut self, diagnoses: &[Diagnosis], most_ms: f64) {
        let ms: f64 = diagnoses.iter().map(|d| d.work_ms).sum();
        if ms > 0.0
            && let Some((was, now)) = self.waiting_ms
        {
            let waits = was - now;
            let s = (self.simulated).map_or(crate::depth::Range::ms(waits, waits), |s| {
                crate::depth::Range::ms(s.low, s.high.max(waits))
            });
            self.work_ms = ms;
            self.simulated = Some(with_work(s, ms, most_ms));
        }
    }
}

/// A run's requests as its findings are weighed against them, worked out
/// once for [`rank_by_saving`], [`what_if`] and [`diagnose`]: each by its id,
/// and each one's part of the waiting ([`crate::profile::waits_ms`]).
pub struct Reckoning<'a> {
    pub records: &'a [Record],
    pub profile: &'a Profile,
    /// Whether the run's times are known: an imported log's are to the second.
    pub timed: bool,
    /// The run's time, every share of it said against it
    /// ([`crate::profile::run_ms`]): its program's where sonde ran it, else
    /// its requests' span ([`Reckoning::program`]).
    pub wall_ms: f64,
    /// Of it, the most that fewer requests can take away: from the first
    /// one's start to the last one's end. Before and after it the program
    /// loads, prepares and ends whatever it asks the store for.
    pub most_ms: f64,
    pub(crate) by_id: crate::episode::RecordsById<'a>,
    pub(crate) waits: Vec<f64>,
    /// Its timeline's order: none when its times are not known.
    pub(crate) orders: Option<crate::depth::Orders>,
    /// Its chains of requests, for a replay of it without some requests
    /// ([`crate::depth::Chains`]): inferred when first asked.
    pub(crate) chains: std::sync::OnceLock<crate::depth::Chains>,
}

impl<'a> Reckoning<'a> {
    pub fn of(records: &'a [Record], profile: &'a Profile, timed: bool) -> Reckoning<'a> {
        crate::at_once::parts! { records.len();
            orders = timed.then(|| crate::depth::Orders::of(records));
            waits = match timed {
                true => crate::profile::waits_ms(records),
                false => Vec::new(),
            };
            by_id = crate::episode::RecordsById::of(records);
        }
        Reckoning {
            records,
            profile,
            timed,
            wall_ms: crate::profile::run_ms(None, profile),
            most_ms: crate::profile::run_ms(None, profile),
            by_id,
            waits,
            orders,
            chains: std::sync::OnceLock::new(),
        }
    }

    /// The reckoning of a run whose program's time is `program_ms` (start
    /// to exit, where sonde ran it): its shares said of that time.
    pub fn program(mut self, program_ms: Option<f64>) -> Self {
        self.wall_ms = crate::profile::run_ms(program_ms, self.profile);
        self.most_ms = self.most_ms.min(self.wall_ms);
        self
    }

    /// The reckoning of `header`'s run: its program's time
    /// ([`Reckoning::program`]). The demo store's times rank its findings
    /// as any store's, said indicative where they are said (39.0).
    pub fn on(mut self, header: &crate::run::RunHeader) -> Self {
        // (of several programs' requests no time of one's is saved: 56.0)
        if self.timed && crate::program::several(header, self.records).is_some() {
            self.timed = false;
            self.orders = None;
        }
        self.program(header.program_ms)
    }

    /// Of request `i`'s time, the part that goes with it: all of it, or of
    /// one whose bytes are read still, its round trip ([`Reckoning::round_trip`]).
    fn part(&self, i: usize, keeps_bytes: bool) -> f64 {
        let r = &self.records[i];
        match (keeps_bytes, r.first_byte_ms.get()) {
            (true, Some(_)) if r.latency_ms > 0.0 => r.split().store / r.latency_ms,
            _ => 1.0,
        }
    }

    /// What the run replayed without the requests at `gone` (their places,
    /// sorted, each with the part of it that goes) is shorter by, in ms, the
    /// least and the most ([`crate::depth::Chains::replayed`]): none when its
    /// times are not known or its chains cannot be told.
    fn replayed(&self, gone: &[(u32, f32)]) -> Option<(f64, f64)> {
        let orders = self.orders.as_ref()?;
        let chains = self
            .chains
            .get_or_init(|| crate::depth::Chains::of(self.records, orders));
        let part = |i: usize| {
            gone.binary_search_by_key(&(i as u32), |g| g.0)
                .map_or(0.0, |at| gone[at].1 as f64)
        };
        chains.replayed(self.records, &part)
    }

    /// How much longer the run is with request `i` taking `took(i)` ms
    /// ([`crate::depth::Chains::longer_by`]).
    pub(crate) fn longer_by(&self, took: &dyn Fn(usize) -> f64) -> Option<f64> {
        let orders = self.orders.as_ref()?;
        let chains = self
            .chains
            .get_or_init(|| crate::depth::Chains::of(self.records, orders));
        Some(chains.longer_by(self.records, &|i| took(i) * 1000.0))
    }

    /// The time the run saves without these requests: their parts of its
    /// waiting for the store, in ms (what they waited for the program is in
    /// the line's own work: [`crate::why::work`]).
    fn waited<'i>(&self, ids: impl Iterator<Item = &'i u64>) -> f64 {
        ids.filter_map(|id| self.by_id.place(id))
            .map(|i| self.at_store(i))
            .sum()
    }

    /// The part of request `i`'s part of the waiting that goes when the
    /// request does and its bytes are read still, in another request
    /// ([`Observation::keeps_bytes`]): its round trip, up to its first byte
    /// (the connection, the store's own time). The rest moved its body, and
    /// the bytes still have to travel. All of it when the run does not say
    /// when the first byte came.
    fn round_trip(&self, i: usize) -> f64 {
        let Some(w) = self.waits.get(i) else {
            return 0.0;
        };
        let r = &self.records[i];
        match r.first_byte_ms.get() {
            Some(_) if r.latency_ms > 0.0 => w * r.split().store / r.latency_ms,
            _ => *w,
        }
    }

    /// Request `i`'s part of the waiting for the store: its part of the time
    /// in flight, less what it waited for the program.
    fn at_store(&self, i: usize) -> f64 {
        self.waits.get(i).map_or(0.0, |w| {
            w * (1.0 - crate::profile::program_share(&self.records[i]))
        })
    }

    /// [`Reckoning::waited`] of requests whose bytes are read still: their
    /// round trips ([`Reckoning::round_trip`]).
    fn round_trips<'i>(&self, ids: impl Iterator<Item = &'i u64>) -> f64 {
        ids.filter_map(|id| self.by_id.place(id))
            .map(|i| self.round_trip(i))
            .sum()
    }
}

/// Prices what each finding would save ([`Observation::saves_cost`]),
/// times it (the parts of the waiting of the requests it takes away:
/// [`crate::profile::waits_ms`]; of requests whose bytes are read still, in
/// fewer requests, their round trips alone: [`Reckoning::round_trip`]) and orders the findings by it: those that
/// save time first, the most first, then money, then requests; the rest as
/// they were (warnings first, by the requests they bear on). A run whose
/// times are not known (`timed` false) is ordered by money, then requests;
/// one whose times say little (`indicative`: the demo store's) by them
/// still, said so (39.0).
pub fn rank_by_saving(findings: &mut [Observation], r: &Reckoning) {
    let prices = &r.profile.prices;
    for o in findings.iter_mut() {
        if o.saved_ids.is_empty() && o.saves_bytes == 0 {
            continue;
        }
        o.saves_cost = o
            .saved_ids
            .iter()
            .filter_map(|id| r.by_id.get(id))
            .map(|x| match o.keeps_bytes {
                // its bytes are still read (and charged), in fewer requests
                true => crate::profile::request_price(x, prices),
                false => crate::profile::price(x, prices),
            })
            .sum::<f64>()
            + bytes_only_cost(o, prices);
        // (a sum of small prices, without its float's noise)
        o.saves_cost = (o.saves_cost * 1e9).round() / 1e9;
    }
    if r.timed {
        let time = |o: &mut Observation| {
            // (what no one can change saves nothing)
            if o.mend.as_ref().is_some_and(|m| m.who == "library") {
                (o.saves_ms, o.simulated) = (0.0, None);
                return;
            }
            // a saving of time alone (sent at once) is reckoned where it is found
            if o.saves_requests > 0 && !o.saved_ids.is_empty() && saves_time(o) {
                let kept: std::collections::HashSet<u64> = o.kept_ids.iter().copied().collect();
                let gone = o.saved_ids.iter().filter(|id| !kept.contains(id));
                // its bytes still travel, in fewer requests: the round trips go
                let ms = match o.keeps_bytes {
                    true => r.round_trips(gone),
                    false => r.waited(gone),
                };
                o.saves_ms = (ms.min(r.profile.waiting_ms) * 10.0).round() / 10.0;
                // replayed without them: their chains timed again
                let mut gone: Vec<(u32, f32)> = o
                    .saved_ids
                    .iter()
                    .filter(|id| !kept.contains(id))
                    .filter_map(|id| r.by_id.place(id))
                    .map(|i| (i as u32, r.part(i, o.keeps_bytes) as f32))
                    .collect();
                gone.sort_unstable_by_key(|g| g.0);
                gone.dedup_by_key(|g| g.0);
                o.simulated = r
                    .replayed(&gone)
                    .filter(|_| o.saves_ms > 0.0)
                    .map(|(low, high)| crate::depth::Range::ms(low, high));
            }
            o.saves_ms = crate::depth::bounded(o.saves_ms, o.simulated);
            if let Some(s) = time_saved(o.saves_ms, r.wall_ms) {
                o.saving_text = Some(s.en());
                o.saving = Some(s);
            }
        };
        let time = &time;
        let each = findings.iter_mut();
        crate::at_once::all(
            r.records.len(),
            each.map(|o| Box::new(move || time(o)) as crate::at_once::Part)
                .collect(),
        );
    }
    findings.sort_by(|a, b| {
        saves(b)
            .cmp(&saves(a))
            .then(b.saves_ms.total_cmp(&a.saves_ms))
            .then(b.saves_cost.total_cmp(&a.saves_cost))
            .then(b.saves_requests.cmp(&a.saves_requests))
    });
}

/// Time saved as time of the run: `≈1.9 s of 6.1 s (31%)`, `(<1%)` under
/// half a percent; none under a millisecond.
fn time_saved(ms: f64, wall_ms: f64) -> Option<crate::phrase::Phrase> {
    (ms >= 0.5 && wall_ms > 0.0).then(|| {
        crate::phrase::p(
            "obs.savesWall",
            &[
                ("time", sonde_fmt::duration(ms)),
                ("wall", sonde_fmt::duration(wall_ms)),
                ("pct", {
                    let pct = ms * 100.0 / wall_ms;
                    if pct < 0.5 {
                        "<1".to_string()
                    } else {
                        (pct.round() as usize).min(100).to_string()
                    }
                }),
            ],
        )
    })
}

/// Findings that share a root cause, as one: what to change once, and what
/// that saves. A finding that saves something joins the diagnosis whose
/// headline (the first, the one that saves the most) it shares at least half
/// of each one's objects with (600 small objects written one each, read one
/// each, each with a HEAD first); never through a third.
/// Requests one after another join the diagnosis whose objects or callers
/// most of them are (`and send the other N at once`), unless sending them at
/// once saves more than its headline: then, as when no diagnosis owns them,
/// they stand alone.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Diagnosis {
    /// The same diagnosis across runs: made of its findings' identities.
    pub id: String,
    /// Its findings, by their place in the run's findings: the headline
    /// first, the requests one after another (`serial`) last.
    pub findings: Vec<usize>,
    /// Their identities, in the same order: what the fix loop matches.
    pub identities: Vec<String>,
    /// `warn` when one of its findings is a warning the project does not
    /// keep on purpose (what `sonde check` holds as a warning, and the
    /// text marks `!`), else `info` ([`level_of`]).
    pub level: &'static str,
    /// Its findings' requests one after another, by place, when it has them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub serial: Option<usize>,
    /// Its requests one after another (`serial`) are moot: the other
    /// findings' fix leaves fewer than two of them (a key read 40 times,
    /// cached, is read once), nothing to send at once. Kept among its
    /// findings for the fix loop, said as no member: an agent making every
    /// member's fix wrapped one cached read in a pool of eight (38.0).
    #[serde(skip)]
    pub moot: bool,
    /// What acting on it saves, all its findings at once ([`what_if`] of
    /// them together, never their sum): time waited, money, requests. Each
    /// said, 0 too (37.0: left out at 0, and an agent's `d["savesCost"]`
    /// failed).
    pub saves_ms: f64,
    /// Of `saves_ms`, the program's own work that goes with its requests
    /// ([`add_work`], 45.0); the rest is waiting for the store.
    #[serde(skip_serializing_if = "is_zero_ms")]
    pub work_ms: f64,
    pub saves_cost: f64,
    pub saves_requests: usize,
    /// What they rest on: the run's requests counted, its waiting
    /// attributed ([`crate::depth::DERIVED`]); none when it saves nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub basis: Option<&'static str>,
    /// The time the run replayed without its requests is shorter by, the
    /// least and the most: modelled ([`what_if`]'s).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub simulated: Option<crate::depth::Range>,
    /// The saving said: time of the run, money beside it from a cent (a
    /// month's, when the run says its runs a month), else the requests.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub saving: Vec<crate::phrase::Phrase>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub saving_text: String,
    /// Its requests one after another, said as the rest of the change:
    /// `and send the other 87 requests 8 at once`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rest: Option<crate::phrase::Phrase>,
    /// Its requests one after another, counted: how many, how many at
    /// once, and the time that saves on its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at_once: Option<AtOnce>,
}

fn is_zero_ms(v: &f64) -> bool {
    *v == 0.0
}

/// Requests sent at once that went one after another ([`Diagnosis::at_once`]):
/// those the diagnosis's other findings leave, and the time sending them at
/// once saves (the part of the finding's saving that is theirs).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AtOnce {
    pub requests: usize,
    pub concurrency: usize,
    pub saves_ms: f64,
}

/// A diagnosis's level, by its findings (places in `all`): `warn` when one
/// of them is a warning not kept on purpose (`expected`), else `info`.
pub fn level_of(findings: &[usize], all: &[Observation]) -> &'static str {
    match findings
        .iter()
        .filter_map(|&i| all.get(i))
        .any(|o| o.level == "warn" && o.expected.is_none())
    {
        true => "warn",
        false => "info",
    }
}

/// Whether a finding says something is wrong rather than slow: a warning
/// that saves nothing to count (a lost update, a trial that broke, uploads
/// left unfinished). Its diagnosis comes first, whatever the others save.
pub(crate) fn wrong(o: &Observation) -> bool {
    o.level == "warn" && !saves(o)
}

/// The run's findings as diagnoses ([`Diagnosis`]), in their order: those
/// that say something is wrong ([`wrong`]) first, then the most time saved,
/// then money, then requests. The findings put in that order too, each
/// diagnosis's together. `findings` ranked first ([`rank_by_saving`]).
pub fn diagnose(
    findings: &mut Vec<Observation>,
    episodes: &[crate::episode::Episode],
    r: &Reckoning,
    month: Option<&crate::month::Month>,
) -> Vec<Diagnosis> {
    use std::collections::HashSet;
    let (by_id, timed) = (&r.by_id, r.timed);
    let key = |o: &Observation| o.phrases.first().map_or("", |p| p.key);
    // the objects each finding bears on
    let objects: Vec<HashSet<(&str, &str)>> = findings
        .iter()
        .map(|o| {
            o.episodes
                .iter()
                .filter_map(|&i| episodes.get(i))
                .flat_map(|e| e.records.iter().filter_map(|id| by_id.get(id)))
                .filter_map(|r| Some((r.bucket.as_deref()?, r.key.as_deref()?)))
                .collect()
        })
        .collect();
    let joins = |i: usize| saves(&findings[i]) && key(&findings[i]) != "obs.serial";
    // half of each's objects the other's (a key read again among 600 small
    // objects is not their cause), and sent from one place in the code where
    // both say where: small files written at one line and read with HEAD
    // before GET at another share their objects, not a cause (36.0)
    let places = |i: usize| -> HashSet<&str> {
        findings[i]
            .callers
            .iter()
            .filter(|c| c.line.is_some())
            .map(|c| c.place.as_str())
            .collect()
    };
    let alike = |a: usize, b: usize| {
        let (x, y) = (&objects[a], &objects[b]);
        let (small, large) = if x.len() <= y.len() { (x, y) } else { (y, x) };
        let (pa, pb) = (places(a), places(b));
        !small.is_empty()
            && small.len() * 2 >= large.len()
            && small.iter().filter(|o| large.contains(*o)).count() * 2 >= large.len()
            && (pa.is_empty() || pb.is_empty() || !pa.is_disjoint(&pb))
    };
    // groups in the findings' order (the first of each its headline): a
    // finding joins the first headline it is alike with
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut serials: Vec<usize> = Vec::new();
    for (i, o) in findings.iter().enumerate() {
        if key(o) == "obs.serial" {
            serials.push(i);
            continue;
        }
        let home = joins(i)
            .then(|| groups.iter().position(|g| joins(g[0]) && alike(g[0], i)))
            .flatten();
        match home {
            Some(g) => groups[g].push(i),
            None => groups.push(vec![i]),
        }
    }
    // a table's log read again at each commit of a few rows: the commits are
    // the cause, however near the two are in what they save (44.0)
    for g in &mut groups {
        if key(&findings[g[0]]) == "obs.relog"
            && let Some(i) = g.iter().position(|&i| key(&findings[i]) == "obs.commits")
        {
            g[..=i].rotate_right(1);
        }
    }
    // requests one after another: with the diagnosis that owns most of
    // them, by their objects, else by where in the program they were sent
    let mut serial_of: Vec<Option<usize>> = vec![None; groups.len()];
    let saving: Vec<usize> = (0..groups.len())
        .filter(|&g| saves(&findings[groups[g][0]]))
        .collect();
    for s in serials {
        let mut owns = vec![0usize; groups.len()];
        let places: Vec<HashSet<&str>> = groups
            .iter()
            .map(|g| {
                g.iter()
                    .flat_map(|&i| findings[i].callers.iter().map(|c| c.place.as_str()))
                    .collect()
            })
            .collect();
        let timed_rs: Vec<&Record> = findings[s]
            .timed_ids
            .iter()
            .filter_map(|id| by_id.get(id))
            .collect();
        for r in &timed_rs {
            let object = r.bucket.as_deref().zip(r.key.as_deref());
            let caller = sonde_proxy::callers::caller(r);
            let owner = saving
                .iter()
                .copied()
                .find(|&g| {
                    object.is_some_and(|o| groups[g].iter().any(|&i| objects[i].contains(&o)))
                })
                .or_else(|| {
                    let c = caller.as_deref()?;
                    saving.iter().copied().find(|&g| places[g].contains(c))
                });
            if let Some(g) = owner {
                owns[g] += 1;
            }
        }
        match saving
            .iter()
            .copied()
            .max_by_key(|&g| (owns[g], usize::MAX - g))
        {
            // (sent at once saving more than the diagnosis's headline is a
            // change of its own, ranked by what it saves)
            Some(g)
                if owns[g] * 2 >= timed_rs.len().max(1)
                    && serial_of[g].is_none()
                    && findings[s].saves_ms <= findings[groups[g][0]].saves_ms =>
            {
                serial_of[g] = Some(s);
                groups[g].push(s);
            }
            _ => {
                serial_of.push(None);
                groups.push(vec![s]);
            }
        }
    }
    // what each saves, all of its findings at once
    let out: Vec<(Diagnosis, Vec<usize>)> = groups
        .into_iter()
        .zip(serial_of)
        .map(|(g, serial)| {
            let members: Vec<&Observation> = g.iter().map(|&i| &findings[i]).collect();
            let (ms, cost, requests, simulated) = match members.as_slice() {
                [one] => (
                    one.saves_ms,
                    one.saves_cost,
                    one.saves_requests,
                    one.simulated,
                ),
                _ => match what_if_of(r, &members, members.len()) {
                    Some(w) => (
                        w.waiting_ms
                            .map_or(0.0, |(a, b)| ((a - b) * 10.0).round() / 10.0),
                        ((w.cost.0 - w.cost.1) * 1e9).round() / 1e9,
                        w.requests.0 - w.requests.1,
                        w.simulated,
                    ),
                    None => (0.0, 0.0, 0, None),
                },
            };
            let mut ids: Vec<&str> = members.iter().map(|o| o.identity.as_str()).collect();
            ids.sort_unstable();
            // its requests one after another: joined, or its headline; of
            // them, those the diagnosis's other findings leave
            let chained = serial.or((key(members[0]) == "obs.serial").then_some(g[0]));
            // (a request one of them keeps in place of those it saves is left)
            let gone: HashSet<u64> = match chained {
                Some(_) => {
                    let kept: HashSet<u64> = members
                        .iter()
                        .flat_map(|o| o.kept_ids.iter().copied())
                        .collect();
                    members
                        .iter()
                        .flat_map(|o| o.saved_ids.iter().copied())
                        .filter(|id| !kept.contains(id))
                        .collect()
                }
                None => HashSet::new(),
            };
            let stays = |id: &&u64| !gone.contains(id);
            let left = chained.map_or(0, |s| findings[s].timed_ids.iter().filter(stays).count());
            // fewer than two left: nothing to send at once
            let at_once_left = left >= 2;
            // what sending those left at once saves: the finding's figure
            // was reckoned with every one of its requests, so the part of
            // it those left are of its requests' waiting (as [`what_if`]
            // takes it off), never the whole beside requests that are gone
            let left_ms = chained.map_or(0.0, |s| {
                let o = &findings[s];
                if gone.is_empty() {
                    return o.saves_ms;
                }
                let all = r.waited(o.timed_ids.iter());
                let rest = r.waited(o.timed_ids.iter().filter(stays));
                let part = match all > 0.0 {
                    true => rest / all,
                    false => left as f64 / o.timed_ids.len().max(1) as f64,
                };
                (o.saves_ms * part.clamp(0.0, 1.0) * 10.0).round() / 10.0
            });
            let simulated = simulated.filter(|_| timed);
            let ms = crate::depth::bounded(ms, simulated);
            let mut d = Diagnosis {
                id: diagnosis_id(&ids),
                findings: Vec::new(),
                identities: Vec::new(),
                level: "info",
                // (attached: its place is set below, once the findings are in order)
                serial,
                moot: serial.is_some() && !at_once_left,
                saves_ms: ms,
                work_ms: 0.0,
                saves_cost: cost,
                saves_requests: requests,
                basis: (ms > 0.0 || cost > 0.0 || requests > 0).then_some(crate::depth::DERIVED),
                simulated,
                saving: Vec::new(),
                saving_text: String::new(),
                rest: None,
                // (fewer than two left once the others' fix is made:
                // nothing to say of sending them at once, never "the
                // other 0" or "the other 1 request 8 at once")
                at_once: chained.filter(|_| at_once_left).map(|_| AtOnce {
                    requests: left,
                    concurrency: crate::profile::CHAIN_CONCURRENCY,
                    saves_ms: left_ms,
                }),
            };
            d.rest = serial.filter(|_| at_once_left).map(|_| {
                crate::phrase::p(
                    "obs.serial.rest",
                    &[
                        ("n", left.to_string()),
                        ("s", crate::phrase::plural(left)),
                        ("k", crate::profile::CHAIN_CONCURRENCY.to_string()),
                    ],
                )
            });
            d.saving = saving_of(&d, members[0], r, month, r.records.len());
            d.saving_text = crate::phrase::en(&d.saving);
            (d, g)
        })
        .collect();
    // what is wrong first; then one with a fix or a place in the code to
    // change; then the most time saved, money, requests; the rest after.
    // Greedy, by what each adds to those above it: the best is taken, its
    // requests out of the others' saving (as its fix would take them away),
    // and the rest ranked again. Time ranks on the demo store too, its
    // figures said indicative (38.0 ranked there by money alone: test
    // fixtures' writes before a loop saving twice their time)
    let some = |d: &Diagnosis| d.saves_ms > 0.0 || d.saves_cost > 0.0 || d.saves_requests > 0;
    let actionable = |g: &[usize]| {
        g.iter()
            .any(|&i| !findings[i].fixes.is_empty() || !findings[i].callers.is_empty())
    };
    let better = |(a, ga): &(Diagnosis, Vec<usize>), (b, gb): &(Diagnosis, Vec<usize>)| {
        wrong(&findings[gb[0]])
            .cmp(&wrong(&findings[ga[0]]))
            .then(actionable(gb).cmp(&actionable(ga)))
            .then(some(b).cmp(&some(a)))
            .then(b.saves_ms.total_cmp(&a.saves_ms))
            .then(b.saves_cost.total_cmp(&a.saves_cost))
            .then(b.saves_requests.cmp(&a.saves_requests))
            .then(ga[0].cmp(&gb[0]))
    };
    // the requests each group's findings take away or send at once
    let touches = |g: &[usize]| -> HashSet<u64> {
        g.iter()
            .flat_map(|&i| findings[i].saved_ids.iter().chain(&findings[i].timed_ids))
            .copied()
            .collect()
    };
    let mut rest = out;
    let mut ranked: Vec<(Diagnosis, Vec<usize>)> = Vec::with_capacity(rest.len());
    let mut above: Vec<usize> = Vec::new();
    let mut touched: HashSet<u64> = HashSet::new();
    let mut before: Option<WhatIf> = None;
    while !rest.is_empty() {
        if !above.is_empty() {
            let after = |d: &mut Diagnosis, g: &[usize]| {
                if !g.iter().any(|&i| saves(&findings[i])) || touches(g).is_disjoint(&touched) {
                    return;
                }
                let both: Vec<&Observation> = above
                    .iter()
                    .chain(g.iter())
                    .map(|&i| &findings[i])
                    .collect();
                let with = what_if_of(r, &both, both.len());
                let (ms, cost, requests, simulated) = added(r, before.as_ref(), with.as_ref());
                d.simulated = simulated.filter(|_| r.timed);
                d.saves_ms = crate::depth::bounded(ms, d.simulated);
                d.saves_cost = cost;
                d.saves_requests = requests;
                d.basis = some(d).then_some(crate::depth::DERIVED);
                d.saving = saving_of(d, &findings[g[0]], r, month, r.records.len());
                if !d.saving.is_empty() {
                    d.saving.push(crate::phrase::p("obs.savesAfter", &[]));
                }
                d.saving_text = crate::phrase::en(&d.saving);
            };
            let after = &after;
            let each = rest.iter_mut();
            crate::at_once::all(
                r.records.len(),
                each.map(|(d, g)| Box::new(move || after(d, g)) as crate::at_once::Part)
                    .collect(),
            );
        }
        let best = (0..rest.len())
            .min_by(|&a, &b| better(&rest[a], &rest[b]))
            .expect("one left");
        let (d, g) = rest.remove(best);
        if g.iter().any(|&i| saves(&findings[i])) {
            above.extend(g.iter().copied());
            touched.extend(touches(&g));
            let all: Vec<&Observation> = above.iter().map(|&i| &findings[i]).collect();
            before = what_if_of(r, &all, all.len());
        }
        ranked.push((d, g));
    }
    let out = ranked;
    let out = in_order(out, findings);
    share_out(&out, findings);
    out
}

/// The work that goes with its requests ([`add_work`]) is told by the line
/// they were sent from, and what a change really takes away is between
/// these parts of it: of the eight jobs `scripts/accuracy.py` runs as they
/// are and mended, each several times over, on two machines, from 0.65 to 1.8 (46.0; the
/// range before ended at the figure itself, and held two of the eight).
const WORK: (f64, f64) = (0.6, 2.0);

/// A range of time saved, with `ms` of the program's work beside it, up to
/// [`Reckoning::most_ms`].
fn with_work(waits: crate::depth::Range, ms: f64, most_ms: f64) -> crate::depth::Range {
    crate::depth::Range::ms(
        (waits.low + ms * WORK.0).min(most_ms),
        (waits.high + ms * WORK.1).min(most_ms),
    )
}

/// Adds to each diagnosis's saving the program's own work that goes with
/// its requests (45.0): what its packages computed at the lines that sent
/// them ([`crate::why::work`]), by the part of those lines' requests it
/// takes away. It was a tenth of what a change saved without it: a small
/// request is signed, sent and read in more time than a near store takes.
pub(crate) fn add_work(
    diagnoses: &mut [Diagnosis],
    findings: &mut [Observation],
    r: &Reckoning,
    work: &HashMap<String, f64>,
    month: Option<&crate::month::Month>,
) {
    if work.is_empty() || !r.timed {
        return;
    }
    let line =
        |i: usize| sonde_proxy::callers::caller(&r.records[i]).filter(|c| work.contains_key(c));
    let mut sent: HashMap<String, usize> = HashMap::new();
    for l in (0..r.records.len()).filter_map(line) {
        *sent.entry(l).or_default() += 1;
    }
    let mut taken: HashSet<usize> = HashSet::new();
    for d in diagnoses.iter_mut() {
        let of = || {
            d.findings
                .iter()
                .filter_map(|&i| findings.get(i))
                .filter(|o| saves_time(o))
        };
        let kept: HashSet<u64> = of().flat_map(|o| o.kept_ids.iter().copied()).collect();
        let gone: Vec<usize> = of()
            .flat_map(|o| &o.saved_ids)
            .filter(|id| !kept.contains(id))
            .filter_map(|id| r.by_id.place(id))
            .filter(|i| taken.insert(*i))
            .collect();
        // small files packed into one are read as one: this run's own reads
        // of those that would not be there
        let packed: HashSet<(&str, &str)> = of()
            .filter(|o| o.phrases.first().is_some_and(|p| p.key == "obs.small"))
            .flat_map(|o| &o.saved_ids)
            .filter_map(|id| r.by_id.place(id))
            .filter_map(|i| {
                Some((
                    r.records[i].bucket.as_deref()?,
                    r.records[i].key.as_deref()?,
                ))
            })
            .collect();
        let read: Vec<usize> = (0..if packed.is_empty() {
            0
        } else {
            r.records.len()
        })
            .filter(|&i| {
                let x = &r.records[i];
                matches!(x.kind.as_str(), "GetObject" | "HeadObject")
                    && x.bucket
                        .as_deref()
                        .zip(x.key.as_deref())
                        .is_some_and(|k| packed.contains(&k))
            })
            .filter(|i| taken.insert(*i))
            .collect();
        let read_ms = waited(&read, r);
        // The replay ([`crate::depth::Chains`]) keeps what lies between one
        // request and the next of its chain as the program's own. A package
        // that sends several at once (an event loop) spends that beside
        // others in flight: with those gone too it goes, so the most is their
        // whole part of the waiting (46.0: on a busy machine half of what
        // zarr's reads took was left out)
        let bytes_read_still: HashSet<u64> = of()
            .filter(|o| o.keeps_bytes)
            .flat_map(|o| o.saved_ids.iter().copied())
            .collect();
        let in_flight: f64 = gone
            .iter()
            .filter(|&&i| line(i).is_some())
            .map(|&i| match bytes_read_still.contains(&r.records[i].id) {
                true => r.round_trip(i),
                // (what it waited for the program is in the line's work)
                false => r.at_store(i),
            })
            .sum();
        let mut by: HashMap<String, usize> = HashMap::new();
        for l in gone.into_iter().chain(read).filter_map(line) {
            *by.entry(l).or_default() += 1;
        }
        let ms: f64 = by
            .iter()
            .map(|(l, n)| work[l] * *n as f64 / sent[l].max(1) as f64)
            .sum::<f64>()
            + read_ms;
        if ms < 0.1 {
            continue;
        }
        let waits = d
            .simulated
            .unwrap_or(crate::depth::Range::ms(d.saves_ms, d.saves_ms));
        let waits = crate::depth::Range::ms(waits.low, waits.high.max(in_flight));
        d.saves_ms = d.saves_ms.max(in_flight);
        d.work_ms = (ms * 10.0).round() / 10.0;
        d.saves_ms = (((d.saves_ms + ms).min(r.most_ms)) * 10.0).round() / 10.0;
        d.simulated = Some(with_work(waits, ms, r.most_ms));
        if let Some(&head) = d.findings.first() {
            let after = d.saving.iter().any(|p| p.key == "obs.savesAfter");
            d.saving = saving_of(d, &findings[head], r, month, r.records.len());
            if after && !d.saving.is_empty() {
                d.saving.push(crate::phrase::p("obs.savesAfter", &[]));
            }
            d.saving_text = crate::phrase::en(&d.saving);
        }
    }
    share_out(diagnoses, findings);
}

/// How long at least one of these requests was out, in ms.
fn waited(of: &[usize], r: &Reckoning) -> f64 {
    let mut spans: Vec<(i64, i64)> = of
        .iter()
        .map(|&i| {
            let at = r.records[i].time.timestamp_micros();
            (at, at + (r.records[i].latency_ms * 1000.0) as i64)
        })
        .collect();
    spans.sort_unstable();
    let (mut us, mut end) = (0, i64::MIN);
    for (a, b) in spans {
        us += (b - a.max(end)).max(0);
        end = end.max(b);
    }
    us as f64 / 1000.0
}

/// Shares each diagnosis's saving (`saves_ms` and its replayed range, said
/// after those above it) among its findings by what each saves on its own
/// ([`Observation::planned`]): what fixing them is predicted to save adds
/// up to what the plan says, never a request's time twice.
pub fn share_out(diagnoses: &[Diagnosis], findings: &mut [Observation]) {
    for d in diagnoses {
        let own: f64 = d
            .findings
            .iter()
            .filter_map(|&i| findings.get(i))
            .map(|o| o.saves_ms.max(0.0))
            .sum();
        let n = d.findings.len().max(1) as f64;
        let present: Vec<usize> = d
            .findings
            .iter()
            .copied()
            .filter(|&i| i < findings.len())
            .collect();
        let parts: Vec<f64> = present
            .iter()
            .map(|&i| {
                if own > 0.0 {
                    findings[i].saves_ms.max(0.0) / own
                } else {
                    1.0 / n
                }
            })
            .collect();
        let ms = shares(d.saves_ms, &parts);
        let range = d
            .simulated
            .map(|r| (shares(r.low, &parts), shares(r.high, &parts)));
        for (j, &i) in present.iter().enumerate() {
            let range = range
                .as_ref()
                .map(|(l, h)| crate::depth::Range::ms(l[j], h[j]));
            findings[i].planned = Some((ms[j], range));
        }
    }
}

/// `all` shared out by `parts` (adding up to 1), each to a tenth, by where
/// each part's running sum rounds to: the shares add up to `all` (as
/// rounded) and none is below 0. 38.0's review: each but the last was
/// rounded apart and the last took what was left, which could be negative.
fn shares(all: f64, parts: &[f64]) -> Vec<f64> {
    let round = |v: f64| (v * 10.0).round() / 10.0;
    let last = parts.len().saturating_sub(1);
    let (mut sum, mut before) = (0.0, 0.0);
    parts
        .iter()
        .enumerate()
        .map(|(j, p)| {
            sum += p;
            let upto = round(if j == last { all } else { all * sum });
            let share = round(upto - before).max(0.0);
            before = upto;
            share
        })
        .collect()
}

/// What a diagnosis adds to those above it: the run after acting on them
/// and it (`with`) against after acting on them alone (`before`; none, the
/// run as it is). Time, money and requests, and the replayed range, never
/// below nothing.
fn added(
    r: &Reckoning,
    before: Option<&WhatIf>,
    with: Option<&WhatIf>,
) -> (f64, f64, usize, Option<crate::depth::Range>) {
    let p = r.profile;
    let Some(w) = with else {
        return (0.0, 0.0, 0, None);
    };
    let waiting = |x: Option<&WhatIf>| {
        x.and_then(|x| x.waiting_ms)
            .map_or(p.waiting_ms, |(_, after)| after)
    };
    let cost = |x: Option<&WhatIf>| x.map_or(p.cost.amount, |x| x.cost.1);
    let requests = |x: Option<&WhatIf>| x.map_or(r.records.len(), |x| x.requests.1);
    let ms = (((waiting(before) - waiting(Some(w))) * 10.0).round() / 10.0).max(0.0);
    let money = (((cost(before) - cost(Some(w))) * 1e9).round() / 1e9).max(0.0);
    let fewer = requests(before).saturating_sub(w.requests.1);
    let simulated = w.simulated.map(|s| {
        let (low, high) = before
            .and_then(|b| b.simulated)
            .map_or((0.0, 0.0), |b| (b.low, b.high));
        let (a, b) = ((s.low - low).max(0.0), (s.high - high).max(0.0));
        crate::depth::Range::ms(a.min(b), a.max(b))
    });
    (
        ms,
        money,
        fewer,
        simulated.filter(|s| ms > 0.0 && s.high > 0.0),
    )
}

/// Diagnoses with their findings (by place in `findings`), as they are to
/// be read: the findings put in that order too, each diagnosis's together,
/// and the diagnoses' places and identities made again.
pub(crate) fn in_order(
    out: Vec<(Diagnosis, Vec<usize>)>,
    findings: &mut Vec<Observation>,
) -> Vec<Diagnosis> {
    let mut old: Vec<Option<Observation>> =
        std::mem::take(findings).into_iter().map(Some).collect();
    out.into_iter()
        .map(|(mut d, g)| {
            d.findings.clear();
            d.identities.clear();
            for i in g {
                if let Some(o) = old[i].take() {
                    d.identities.push(o.identity.clone());
                    d.findings.push(findings.len());
                    findings.push(o);
                }
            }
            // attached, it is the last
            if d.serial.is_some() {
                d.serial = d.findings.last().copied();
            }
            d.level = level_of(&d.findings, findings);
            d
        })
        .collect()
}

/// A diagnosis's id: its findings' identities (sorted), hashed (FNV-1a):
/// the same findings, the same id, in any run.
pub(crate) fn diagnosis_id(identities: &[&str]) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in identities.join("\n").bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("dx-{:012x}", h >> 16)
}

/// A diagnosis's saving said: the time of the run it saves (with no
/// times, the requests; with neither, its headline's saving), and beside it
/// the money from a cent (a month's, when the run says how many a month).
fn saving_of(
    d: &Diagnosis,
    head: &Observation,
    r: &Reckoning,
    month: Option<&crate::month::Month>,
    total: usize,
) -> Vec<crate::phrase::Phrase> {
    use crate::phrase::p;
    let (profile, timed) = (r.profile, r.timed);
    let first = match time_saved(d.saves_ms, r.wall_ms).filter(|_| timed) {
        Some(t) => Some(t),
        None if d.saves_requests > 0 => Some(p(
            "obs.saves",
            &[
                ("n", d.saves_requests.to_string()),
                ("s", crate::phrase::plural(d.saves_requests)),
                (
                    "pct",
                    crate::episode::share_pct(d.saves_requests, total).to_string(),
                ),
            ],
        )),
        None => head.saving.clone(),
    };
    let mut out: Vec<crate::phrase::Phrase> = first.into_iter().collect();
    let (amount, key, currency) = match month {
        Some(m) => (m.of(d.saves_cost), "obs.savesMonth", m.currency.as_str()),
        None => (
            d.saves_cost,
            "obs.savesMoney",
            profile.cost.currency.as_str(),
        ),
    };
    if !out.is_empty() && amount >= crate::program::CENT {
        out.push(p(
            key,
            &[("money", crate::program::money_text(amount, currency))],
        ));
    }
    out
}

/// Whether the requests a finding takes away are time the program waits
/// less: not a poll's, whose loop waits between tries already and whose fix
/// (a capped backoff) waits as long, in fewer requests.
fn saves_time(o: &Observation) -> bool {
    o.phrases.first().is_none_or(|p| p.key != "obs.polled")
}

/// Whether acting on a finding saves something it can count: requests,
/// time or bytes.
fn saves(o: &Observation) -> bool {
    o.saves_requests > 0 || o.saves_ms > 0.0 || o.saves_bytes > 0
}

/// What a finding that saves bytes and no request (a read of the ranges
/// used for a whole one) saves, as egress: when the bytes out are charged.
fn bytes_only_cost(o: &Observation, prices: &crate::profile::RequestPrices) -> f64 {
    match prices.egress() {
        crate::profile::Egress::Charged if o.saved_ids.is_empty() => prices.out(o.saves_bytes),
        _ => 0.0,
    }
}

/// What acting on the findings would leave: the requests the findings name
/// are taken out of the run, and the run without them is reckoned again.
/// The waiting goes down by those requests' parts of it
/// ([`crate::profile::waits_ms`]: one that ran beside seven others saves an
/// eighth of its time), and a request one finding keeps in place of those it
/// saves is never taken away by another's ([`Observation::kept_ids`]). The
/// cost is the price of those left. A finding that saves time without
/// removing a request (requests sent at once) takes its own figure off, in
/// the part of its requests no other finding takes away. A finding whose
/// requests' bytes are read still, in fewer requests
/// ([`Observation::keeps_bytes`]), takes the requests away and not their
/// bytes, nor the time their bytes took to move ([`Reckoning::round_trip`]). A finding that does not name its requests is not counted. A run
/// whose waiting is not known (`timed` false: an imported log's) says none,
/// and counts no finding that saves only time.
pub fn what_if(r: &Reckoning, findings: &[Observation]) -> Option<WhatIf> {
    let all: Vec<&Observation> = findings.iter().collect();
    what_if_of(r, &all, findings.len())
}

/// [`what_if`] of some findings (`of` listed in all).
fn what_if_of(r: &Reckoning, findings: &[&Observation], of: usize) -> Option<WhatIf> {
    let (records, profile, timed) = (r.records, r.profile, r.timed);
    let saving: Vec<&Observation> = findings.iter().copied().filter(|o| saves(o)).collect();
    if saving.is_empty() || records.is_empty() {
        return None;
    }
    // each request's place marked with what the findings do to it: one
    // byte a request, not a set of ids (a million of them at a million)
    const SAVED: u8 = 1;
    const KEPT: u8 = 2;
    const WITH_BYTES: u8 = 4;
    const BYTES_KEPT: u8 = 8;
    const TIMED: u8 = 16;
    let mut marks = vec![0u8; records.len()];
    let mut counted: Vec<&Observation> = Vec::new();
    for o in saving.iter().filter(|o| o.saves_requests > 0) {
        if o.saved_ids.is_empty() {
            continue;
        }
        let mark = SAVED
            | if o.keeps_bytes {
                BYTES_KEPT
            } else {
                WITH_BYTES
            }
            | if saves_time(o) { TIMED } else { 0 };
        for i in o.saved_ids.iter().filter_map(|id| r.by_id.place(id)) {
            marks[i] |= mark;
        }
        counted.push(o);
    }
    // what one finding keeps in place of what it saves stays, whatever
    // another saves: a cache's first read of a key is not also a HEAD
    // dropped before a GET the cache took away (one read is left, not none)
    for o in &counted {
        for i in o.kept_ids.iter().filter_map(|id| r.by_id.place(id)) {
            marks[i] |= KEPT;
        }
    }
    let gone = |m: u8| m & SAVED != 0 && m & KEPT == 0;
    // the requests gone whose bytes are read still, in fewer requests (small
    // objects read from shards): unless another finding takes them away
    // with their bytes (a cache)
    let still_read = |m: u8| gone(m) && m & BYTES_KEPT != 0 && m & WITH_BYTES == 0;
    // never the whole run: a request each finding keeps is among the ids
    // it does not name. Those left are added up where they are, not copied
    let left = || {
        records
            .iter()
            .zip(&marks)
            .filter(|(_, m)| !gone(**m))
            .map(|(r, _)| r)
    };
    let moved = || {
        records
            .iter()
            .zip(&marks)
            .filter(|(r, m)| still_read(**m) && crate::profile::billed(r))
            .map(|(r, _)| r)
    };
    // (a poll's requests go, not its time: [`saves_time`])
    // (and of a request whose bytes are read still, its round trip alone)
    let mut waiting = profile.waiting_ms
        - marks
            .iter()
            .zip(&r.waits)
            .enumerate()
            .filter(|(_, (m, _))| gone(**m) && **m & TIMED != 0)
            .map(|(i, (m, _))| match still_read(*m) {
                true => r.round_trip(i),
                false => r.at_store(i),
            })
            .sum::<f64>();
    // the run replayed without them: what it is shorter by, the least and the most
    let mut replayed = timed
        .then(|| {
            let parts: Vec<(u32, f32)> = marks
                .iter()
                .enumerate()
                .filter(|(_, m)| gone(**m) && **m & TIMED != 0)
                .map(|(i, m)| (i as u32, r.part(i, still_read(*m)) as f32))
                .collect();
            r.replayed(&parts)
        })
        .flatten();
    let is_gone = |id: &&u64| r.by_id.place(id).is_some_and(|i| gone(marks[i]));
    for o in saving.iter().filter(|o| timed && o.saves_requests == 0) {
        // its figure was reckoned with every one of its requests: those
        // another finding takes away are not sent at once, its figure is
        // the part of the rest (about)
        let all = r.waited(o.timed_ids.iter());
        let rest = r.waited(o.timed_ids.iter().filter(|id| !is_gone(id)));
        let ms = if all > 0.0 {
            o.saves_ms * rest / all
        } else {
            0.0
        };
        if ms <= 0.0 {
            continue;
        }
        // (of the time saved, what was the store's)
        let place = |id: &u64| r.by_id.place(id);
        let flown: f64 = (o.timed_ids.iter().filter_map(place))
            .filter_map(|i| r.waits.get(i))
            .sum();
        waiting -= (ms * all / flown.max(1e-9)).min(waiting.max(0.0));
        // (its own range, in the same part)
        if let (Some((low, high)), Some(own)) = (replayed.as_mut(), o.simulated) {
            *low += own.low * ms / o.saves_ms.max(1e-9);
            *high += own.high * ms / o.saves_ms.max(1e-9);
        }
        counted.push(o);
    }
    // a finding that saves bytes alone (ranges read for a whole object):
    // its bytes, and their egress when charged
    let (mut fewer_bytes, mut fewer_cost) = (0u64, 0.0);
    for o in saving
        .iter()
        .filter(|o| o.saves_requests == 0 && o.saves_ms == 0.0 && o.saves_bytes > 0)
    {
        fewer_bytes += o.saves_bytes;
        fewer_cost += bytes_only_cost(o, &profile.prices);
        counted.push(o);
    }
    // one whose requests' bytes are read still, in fewer, reads those it
    // read twice once (overlapping ranges coalesced): those bytes
    for o in counted
        .iter()
        .filter(|o| o.keeps_bytes && o.saves_requests > 0)
    {
        fewer_bytes += o.saves_bytes;
        if let crate::profile::Egress::Charged = profile.prices.egress() {
            fewer_cost += profile.prices.out(o.saves_bytes);
        }
    }
    if counted.is_empty() {
        return None;
    }
    let cost: f64 = left()
        .map(|r| crate::profile::price(r, &profile.prices))
        .chain(moved().map(|r| {
            crate::profile::price(r, &profile.prices)
                - crate::profile::request_price(r, &profile.prices)
        }))
        .sum::<f64>()
        - fewer_cost;
    let bytes_left: u64 = left()
        .chain(moved())
        .filter(|r| crate::profile::billed(r))
        .map(crate::profile::out_bytes)
        .sum();
    let waiting = waiting.clamp(0.0, profile.waiting_ms);
    let simulated = replayed
        .filter(|_| profile.waiting_ms - waiting > 0.0)
        .map(|(low, high)| crate::depth::Range::ms(low, high));
    Some(WhatIf {
        simulated,
        work_ms: 0.0,
        basis: crate::depth::DERIVED,
        requests: (records.len(), left().count()),
        bytes_out: (
            profile.cost.transfer.bytes,
            bytes_left
                .saturating_sub(fewer_bytes)
                .min(profile.cost.transfer.bytes),
        ),
        waiting_ms: timed.then_some((profile.waiting_ms, waiting)),
        cost: (profile.cost.amount, cost.clamp(0.0, profile.cost.amount)),
        currency: profile.cost.currency.clone(),
        findings: counted.len(),
        of_findings: of,
        counted: counted
            .iter()
            .filter_map(|o| o.phrases.first().map(|p| p.key.to_string()))
            .collect(),
    })
}

impl WhatIf {
    /// The line `sonde show` closes its findings with: their total, the
    /// cost a month when `month` says one.
    pub fn line(&self, month: Option<&crate::month::Month>) -> String {
        use crate::program::money_text;
        use crate::signals::{count_text, ms_text};
        let which = if self.findings < self.of_findings {
            // which ones, when not all: the reader cannot guess
            let mut kinds: Vec<&str> = self.counted.iter().map(|k| kind_name(k)).collect();
            kinds.dedup();
            format!(
                "{} of {} findings: {}",
                count_text(self.findings),
                count_text(self.of_findings),
                kinds.join(", ")
            )
        } else {
            format!(
                "{} finding{}",
                count_text(self.findings),
                if self.findings == 1 { "" } else { "s" }
            )
        };
        // time first, then money, then requests and bytes
        let mut parts = Vec::new();
        if let Some((before, after)) = self.waiting_ms
            && ms_text(before) != ms_text(after)
        {
            parts.push(format!("waiting {} → {}", ms_text(before), ms_text(after)));
        }
        let (a, b, a_month) = match month {
            Some(m) => (m.of(self.cost.0), m.of(self.cost.1), " a month"),
            None => (self.cost.0, self.cost.1, ""),
        };
        let (before, after) = (money_text(a, &self.currency), money_text(b, &self.currency));
        // under a cent, an amount nobody acts on: not said, nor its share
        if a.max(b) >= crate::program::CENT && before != after {
            parts.push(format!("cost {before} → {after}{a_month}"));
        }
        if self.requests.0 != self.requests.1 {
            parts.push(format!(
                "{} → {} requests",
                count_text(self.requests.0),
                count_text(self.requests.1)
            ));
        }
        let bytes = crate::episode::human_bytes;
        if bytes(self.bytes_out.0) != bytes(self.bytes_out.1) {
            parts.push(format!(
                "read {} → {}",
                bytes(self.bytes_out.0),
                bytes(self.bytes_out.1)
            ));
        }
        format!("in all ({which}): {}", parts.join(" · "))
    }
}

/// A finding's kind in a few words, for naming which were counted.
fn kind_name(key: &str) -> &'static str {
    match key {
        "obs.hot" => "a key read again and again",
        "obs.hot.many" => "a folder's objects read again and again",
        "obs.hot.mixed" => "a key read and checked again and again",
        "obs.hot.head" => "a key asked with HEAD again and again",
        "obs.nearranges" => "near ranges read one by one",
        "obs.rename" => "a commit by rename",
        "obs.markers" => "directory markers deleted",
        "obs.listed" => "a prefix listed again and again",
        "obs.rangeagain" => "a range read again",
        "obs.wholeread" => "objects read whole",
        "obs.smallreads" => "small objects read one by one",
        "obs.commits" => "a table committed to a little at a time",
        "obs.relog" => "a table's log read again and again",
        "obs.crawl" => "prefixes listed one by one",
        "obs.headget" | "obs.headget.one" => "HEAD before GET",
        "obs.small" | "obs.small.parts" => "small files",
        "obs.deletes" => "objects deleted one at a time",
        "obs.polled" => "a missing key polled",
        "obs.pages" => "a listing in small pages",
        "obs.copied" => "objects copied through the program",
        "obs.rewritten" => "objects written again as they were",
        "obs.unread" => "objects asked for and not read",
        "obs.deletedfirst" => "objects deleted before their replacement",
        "obs.earlymarker" => "a marker before its data",
        "obs.mixedread" => "an object read in two versions",
        "obs.siblings" | "obs.siblings.read" => "a prefix without its slash",
        "obs.firstpage" | "obs.firstpage.asked" => "a listing cut at its first page",
        "obs.clockkeys" => "objects written over under a name from the clock",
        "obs.nameorder" => "numbers put in the order of names",
        "obs.raced" => "a key looked for and written by two at once",
        "obs.passedover" => "objects a time cursor passes over",
        "obs.neverread" => "objects that came and were never read",
        "obs.nameinuse" => "a name in use taken for a new one",
        "obs.staleround" => "a round that read what the last one left",
        "obs.ownoutput" => "its own output taken for input",
        "obs.misspelt" => "objects asked for under another spelling",
        "obs.deletedinuse" => "objects deleted while they were being read",
        "obs.tagslost" => "tags wiped by a later set",
        "obs.renewed" => "an old object made the newest by a copy",
        "obs.notstored" => "writes refused and let go",
        "obs.slower" => "requests that became slower",
        "obs.failed.store" => "requests the store failed",
        "obs.failed" => "writes that failed, and were never made",
        "obs.failed.read" => "reads that failed, and were never answered",
        "obs.partlost" => "parts written over unread",
        "obs.emptied" => "files stored empty",
        "obs.sweptunread" => "late files deleted unread",
        "obs.offsetlost" => "a new file read from the old one's end",
        "obs.abortedinuse" => "an upload aborted while it was sent",
        "obs.classlost" => "a storage class lost by a copy",
        "obs.metaignored" => "metadata a copy was sent, ignored",
        "obs.storedasked" => "a HEAD after each write",
        "obs.mirrored" => "a mirror's files removed by the next",
        "obs.stoppedatgap" => "a count ended at a gap",
        "obs.elsewhere" => "names asked for in another folder",
        "obs.readagain" => "the same bytes downloaded again and again",
        "obs.unusednames" | "obs.unusednames.log" => "a folder listed for a few of its names",
        "obs.movedfirst" => "inputs moved away before their output",
        "obs.overlap" => "ranges that share a byte",
        "obs.laterlook" => "a write held to a later look than its read",
        "obs.deletednewer" => "newer objects deleted unread",
        "obs.untyped" => "a site's files with no type",
        "obs.cachedlong" => "objects written again, kept in caches for long",
        "obs.tagged" => "tags sent apart from their object",
        "obs.latekeys" => "keys that come late, never listed",
        "obs.leftover" => "parts of a longer write left",
        "obs.metalost" => "metadata lost by a copy",
        "obs.coldsmall" | "obs.coldsmall.gone" => "small objects in a cold class",
        "obs.piecemeal" => "an object rewritten a piece at a time",
        "obs.headlisted" => "a HEAD for each key listed",
        "obs.growing" => "an object that grows, written whole each time",
        "obs.serial" => "requests one after another",
        "obs.connections" | "obs.connections.cli" | "obs.connections.line" => {
            "a connection opened for each request"
        }
        "obs.pool" | "obs.pool.untold" => "requests queued for the client's pool",
        _ => "another",
    }
}

#[cfg(test)]
mod tests {

    /// 38.0's review: each share but the last rounded apart, the last taking
    /// what was left: four of 0.25 ms gave 0.1 three times and -0.1.
    #[test]
    fn planned_shares_add_up_and_are_never_negative() {
        let q = super::shares(0.25, &[0.25; 4]);
        assert!(q.iter().all(|s| *s >= 0.0), "{q:?}");
        assert!((q.iter().sum::<f64>() - 0.3).abs() < 1e-9, "{q:?}");
        assert_eq!(
            super::shares(100.0, &[0.5, 0.3, 0.2]),
            vec![50.0, 30.0, 20.0]
        );
        for k in 1..30 {
            let s = super::shares(12.34, &vec![1.0 / k as f64; k]);
            assert!(s.iter().all(|s| *s >= 0.0), "{s:?}");
            assert!((s.iter().sum::<f64>() - 12.3).abs() < 1e-6, "{k}: {s:?}");
        }
    }
    use super::*;
    use crate::episode::{episodes, observations};
    use crate::profile::{RequestPrices, profile};
    use chrono::DateTime;

    #[test]
    fn a_saving_under_half_a_percent_of_the_run_is_under_one_percent() {
        let pct = |ms: f64| time_saved(ms, 10_000.0).unwrap().args["pct"].to_string();
        assert_eq!(pct(4.0), "<1");
        assert_eq!(pct(50.0), "1");
        assert_eq!(pct(10_000.0), "100");
    }

    #[test]
    fn the_fix_shown_is_the_detected_sdks_and_a_setting_for_any() {
        let head = for_key("obs.headget");
        let pick = |sdk: Option<&str>| for_sdk(&head, sdk).map(|f| f.sdk);
        assert_eq!(pick(Some("boto3 1.44")), Some("python"));
        assert_eq!(pick(Some("aws-sdk-java 2.21")), Some("java"));
        assert_eq!(pick(Some("aws-sdk-go-v2 1.30")), Some("go"));
        assert_eq!(pick(Some("aws-sdk-js 3.600")), Some("js"));
        // object_store, Rust's: its own calls (an engine on top of it, SlateDB
        // or Lance, gets the engine's setting instead: tests/engines.rs)
        assert_eq!(pick(Some("object_store 0.14")), Some("rust"));
        // the AWS SDK for Rust is another API than object_store: its own
        // code, never object_store's (32.0 showed it none)
        assert_eq!(pick(Some("aws-sdk-rust 1.3")), Some(RUST_AWS));
        let shown = for_sdk(&head, Some("aws-sdk-rust 1.3")).unwrap();
        assert!(shown.code.contains("s3.get_object().bucket(b).key(k)"));
        assert!(!shown.code.contains("store."));
        assert!(
            retries_on(language("aws-sdk-rust 1.3").unwrap())
                .is_some_and(|s| s.contains("RetryConfig::standard()"))
        );
        // retries turned on name the mode, and leave the attempts at its
        // default (3 since 2026-11-10); more attempts are a setting of their own
        for lang in ["python", "java", "go", "js", RUST_AWS] {
            let on = retries_on(lang).unwrap();
            assert!(on.to_ascii_lowercase().contains("standard"), "{on}");
            assert!(!on.contains('5'), "{on}");
            assert!(more_attempts(lang, 5).unwrap().contains('5'), "{lang}");
        }
        // every finding with code for the four SDKs has it for Rust's too
        for s in catalogue().iter().filter(|s| s.fix.sdk == "go") {
            let rust = s.id.replace("/go", "/rust-aws");
            let none = [
                "obs.small[media]",
                "obs.smallreads[media]",
                "obs.small.parts",
            ];
            assert_eq!(
                catalogue().iter().any(|x| x.id == rust),
                !none.iter().any(|k| s.id.starts_with(k)),
                "{rust}"
            );
        }
        // an SDK with no fix in its language, or none detected: none shown
        assert_eq!(pick(Some("aws-sdk-cpp 1.11")), None);
        // the Python SDK v4 is configured unlike boto3: no boto3 code for it
        assert_eq!(pick(Some("aws-sdk-python 0.14")), None);
        assert_eq!(language("aws-sdk-python 0.14"), None);
        assert_eq!(pick(None), None);
        // the AWS CLI is botocore underneath, and no Python a user writes:
        // boto3's code is no fix for it (D-258)
        assert_eq!(pick(Some("aws-cli 2.15")), None);
        assert_eq!(retries_on(language("aws-cli 2.15").unwrap_or("")), None);
        // an engine's setting, whatever sent it
        assert_eq!(
            for_sdk(&for_key("obs.rename"), Some("hadoop 3.3")).map(|f| f.sdk),
            Some("config")
        );
    }

    #[test]
    fn each_fix_does_what_its_sdk_needs_for_it() {
        let code = |key: &str, sdk: &str| {
            for_key(key)
                .into_iter()
                .find(|f| f.sdk == sdk)
                .unwrap()
                .code
        };
        // a batch delete answers a key it did not delete in its errors, not
        // as an error: every SDK's fix looks
        for (sdk, errors) in [
            ("python", "out.get(\"Errors\")"),
            ("java", "out.errors()"),
            ("go", "out.Errors"),
            ("js", "out.Errors"),
        ] {
            assert!(code("obs.deletes", sdk).contains(errors), "{sdk}");
        }
        // a poll backed off asks fewer times; it is no sooner
        for f in for_key("obs.polled") {
            assert!(
                f.code.contains("fewer requests, not less time"),
                "{}",
                f.code
            );
        }
        // eight GETs at once: each body read and closed (Go's connection is
        // kept only so)
        assert!(
            at_once("GET", false, false)[3]
                .code
                .contains("defer out.Body.Close()")
        );
        assert!(
            at_once("GET", false, false)[4]
                .code
                .contains("transformToByteArray")
        );
        // listings one after another are listed at once, never read as GETs
        // (32.0's eval); an upload's parts are sent at once
        let r = |kind: &str, method: &str| Record {
            kind: kind.into(),
            method: method.into(),
            ..Default::default()
        };
        let lists = [r("ListObjectsV2", "GET"), r("ListObjectsV2", "GET")];
        let fixes = for_finding(
            "obs.serial",
            &lists.iter().collect::<Vec<_>>(),
            false,
            false,
            false,
        );
        assert!(fixes.iter().all(|f| !f.code.contains("GetObject")
            && !f.code.contains("get_object")
            && !f.code.contains("store.get")));
        assert!(fixes[0].code.contains("paginate(Bucket=b, Prefix=k)"));
        let parts = [
            r("UploadPart", "PUT"),
            r("UploadPart", "PUT"),
            r("CreateMultipartUpload", "POST"),
        ];
        let fixes = for_finding(
            "obs.serial",
            &parts.iter().collect::<Vec<_>>(),
            false,
            false,
            false,
        );
        assert!(
            fixes[0].code.contains("s3.upload_part("),
            "{}",
            fixes[0].code
        );
        assert!(fixes.iter().all(|f| !f.code.contains("put_object")));
        // one PUT under the threshold: the CRT's threshold, not its part size
        assert!(code("obs.small.parts", "java").contains("thresholdInBytes"));
    }

    #[test]
    fn no_fix_undoes_what_the_program_relies_on() {
        // throttled: the advice is to send fewer, never a larger pool than
        // the SDK's own (boto3's is 10)
        for key in ["obs.throttled", "obs.throttled.rate"] {
            assert!(
                for_key(key)
                    .iter()
                    .all(|f| !f.code.contains("max_pool_connections")),
                "{key}"
            );
        }
        // an upload rule goes beside the bucket's own rules: a put of a
        // lifecycle configuration replaces them all, `bucket lifecycle` keeps
        // them (services::mpu's tests)
        let rule = &for_key("obs.unfinished")[0];
        assert!(
            rule.code.contains("sonde bucket lifecycle"),
            "{}",
            rule.code
        );
        assert!(!rule.code.contains("<LifecycleConfiguration>"));
        // keys named another way, markers kept: what every other reader of
        // the bucket must do the same, said with the change
        assert!(
            for_key("obs.prefixrate.reads")
                .iter()
                .all(|f| f.code.contains("every reader"))
        );
        assert!(for_key("obs.markers")[0].code.contains("every client"));
        // what a cache, a listing kept or requests at once would change is
        // never found: episode's and profile's tests (a key rewritten or
        // missing, a prefix written between listings, a read of a write)
    }

    /// 29.0 joined findings through a third: A with B, B with C, so A
    /// with C, though A and C share no object.
    #[test]
    fn a_finding_joins_the_headline_it_is_alike_with_never_through_a_third() {
        let rs: Vec<Record> = (0..24u64)
            .map(|i| Record {
                id: i + 1,
                time: DateTime::from_timestamp_millis(1_700_000_000_000 + i as i64 * 50).unwrap(),
                method: "GET".into(),
                kind: "GetObject".into(),
                bucket: Some("b".into()),
                key: Some(match i {
                    0..4 => format!("k{i}").into(),
                    _ => "conf.json".into(),
                }),
                status: Some(200),
                latency_ms: 10.0,
                ..Default::default()
            })
            .collect();
        let eps = episodes(&rs);
        let p = profile(&rs, &RequestPrices::default());
        let hot = observations(&rs, &eps)
            .into_iter()
            .find(|o| o.phrases[0].key == "obs.hot")
            .expect("a hot key");
        let of = |key: &str| {
            let id = rs
                .iter()
                .find(|r| r.key.as_deref() == Some(key))
                .unwrap()
                .id;
            eps.iter().position(|e| e.records.contains(&id)).unwrap()
        };
        // A: k0 k1, B: k0 … k3, C: k2 k3; A saves the most, then B, then C
        let finding = |name: &str, keys: &[&str], saves: usize| {
            let mut o = hot.clone();
            o.episodes = keys.iter().map(|k| of(k)).collect();
            o.identity = name.into();
            o.saves_requests = saves;
            o.saves_ms = saves as f64;
            o
        };
        let mut findings = vec![
            finding("a", &["k0", "k1"], 3),
            finding("b", &["k0", "k1", "k2", "k3"], 2),
            finding("c", &["k2", "k3"], 1),
        ];
        let d = diagnose(&mut findings, &eps, &Reckoning::of(&rs, &p, true), None);
        let ids: Vec<Vec<String>> = d.iter().map(|d| d.identities.clone()).collect();
        assert_eq!(ids, [vec!["a", "b"], vec!["c"]]);
    }

    /// A finding with no fix and no place in the code to change (38.0:
    /// `obs.listed` of DuckDB's requests, `at: null`) is never the plan's
    /// first step: one an agent can act on is, though it saves less.
    #[test]
    fn a_finding_with_no_fix_and_no_place_ranks_below_one_with_a_fix() {
        let rs: Vec<Record> = (0..24u64)
            .map(|i| Record {
                id: i + 1,
                time: DateTime::from_timestamp_millis(1_700_000_000_000 + i as i64 * 50).unwrap(),
                method: "GET".into(),
                kind: "GetObject".into(),
                bucket: Some("b".into()),
                key: Some(match i {
                    0..4 => format!("k{i}").into(),
                    _ => "conf.json".into(),
                }),
                status: Some(200),
                latency_ms: 10.0,
                ..Default::default()
            })
            .collect();
        let eps = episodes(&rs);
        let p = profile(&rs, &RequestPrices::default());
        let hot = observations(&rs, &eps)
            .into_iter()
            .find(|o| o.phrases[0].key == "obs.hot")
            .expect("a hot key");
        assert!(!hot.fixes.is_empty());
        let of = |key: &str| {
            eps.iter()
                .position(|e| {
                    e.records
                        .iter()
                        .any(|id| rs[*id as usize - 1].key.as_deref() == Some(key))
                })
                .unwrap()
        };
        let finding = |name: &str, key: &str, saves: usize, fixed: bool| {
            let mut o = hot.clone();
            o.episodes = vec![of(key)];
            o.identity = name.into();
            o.saves_requests = saves;
            o.saves_ms = saves as f64;
            o.callers.clear();
            if !fixed {
                o.fixes.clear();
            }
            o
        };
        let mut findings = vec![
            finding("none", "k0", 9, false),
            finding("fix", "k2", 1, true),
        ];
        let d = diagnose(&mut findings, &eps, &Reckoning::of(&rs, &p, true), None);
        let ids: Vec<&str> = d.iter().map(|d| d.identities[0].as_str()).collect();
        assert_eq!(ids, ["fix", "none"]);
    }

    #[test]
    fn acting_on_a_hot_key_leaves_one_read_and_shows_how() {
        let rs: Vec<Record> = (0..20u64)
            .map(|i| Record {
                id: i + 1,
                time: DateTime::from_timestamp_millis(1_700_000_000_000 + i as i64 * 50).unwrap(),
                method: "GET".into(),
                kind: "GetObject".into(),
                bucket: Some("b".into()),
                key: Some(if i < 15 {
                    "conf.json".into()
                } else {
                    format!("k{i}").into()
                }),
                status: Some(200),
                latency_ms: 10.0,
                ..Default::default()
            })
            .collect();
        let p = profile(&rs, &RequestPrices::default());
        let obs = observations(&rs, &episodes(&rs));
        let hot = obs
            .iter()
            .find(|o| o.phrases[0].key == "obs.hot")
            .expect("a hot key");
        assert_eq!(hot.saves_requests, 14);
        assert!(
            hot.fixes
                .iter()
                .any(|f| f.sdk == "python" && f.code.contains("lru_cache"))
        );
        let w = what_if(&Reckoning::of(&rs, &p, true), &obs).unwrap();
        assert_eq!(w.requests, (20, 6));
        let waiting = w.waiting_ms.unwrap();
        assert!(waiting.1 < waiting.0 && w.cost.1 < w.cost.0);
        // 20 reads of 10 ms each, 50 ms apart: the 14 gone took 140 ms
        assert_eq!(w.waiting_ms, Some((200.0, 60.0)));
        // no change to its requests takes away the time before the first and
        // after the last: a program that loads for a second still does
        let r = Reckoning::of(&rs, &p, true).program(Some(2_000.0));
        assert_eq!((r.wall_ms, r.most_ms), (2_000.0, 960.0));
        let all = with_work(crate::depth::Range::ms(500.0, 900.0), 700.0, r.most_ms);
        assert_eq!((all.low, all.high), (920.0, 960.0));
    }

    #[test]
    fn three_quick_heads_gone_take_their_own_time_and_price_and_no_more() {
        let prices = RequestPrices {
            per_1000_writes: 5.0,
            per_1000_reads: 0.4,
            per_1000_lists: None,
            currency: "USD".into(),
            ..RequestPrices::default()
        };
        let mut rs = Vec::new();
        for i in 0..3u64 {
            let at = 1_700_000_000_000 + i as i64 * 400;
            let r = |id, at, method: &str, op: &str, ms| Record {
                id,
                time: DateTime::from_timestamp_millis(at).unwrap(),
                method: method.into(),
                kind: op.into(),
                bucket: Some("b".into()),
                key: Some(format!("k{i}").into()),
                status: Some(200),
                latency_ms: ms,
                ..Default::default()
            };
            // a 2 ms HEAD, then the 60 ms GET it was sent before
            rs.push(r(i * 3 + 1, at, "HEAD", "HeadObject", 2.0));
            rs.push(r(i * 3 + 2, at + 10, "GET", "GetObject", 60.0));
            // and a slow write, most of the cost
            let mut put = r(i * 3 + 3, at + 100, "PUT", "PutObject", 3.0);
            put.key = Some(format!("out{i}").into());
            rs.push(put);
        }
        let p = profile(&rs, &prices);
        let obs = observations(&rs, &episodes(&rs));
        assert!(obs.iter().any(|o| o.phrases[0].key == "obs.headget"));
        let w = what_if(&Reckoning::of(&rs, &p, true), &obs).unwrap();
        assert_eq!(w.requests, (9, 6));
        // 195 ms of waiting, of which the three HEADs were 6: not a third of it
        assert_eq!(w.waiting_ms, Some((195.0, 189.0)));
        // each HEAD was alone in flight: replayed without them, the run is
        // shorter by all of their time, as much as is attributed to them
        assert_eq!(w.basis, crate::depth::DERIVED);
        assert_eq!(w.simulated, Some(crate::depth::Range::ms(6.0, 6.0)));
        // three reads' price off: 3 × 0.0004 of 0.0174
        assert!((w.cost.0 - 0.0174).abs() < 1e-9, "{:?}", w.cost);
        assert!((w.cost.1 - 0.0162).abs() < 1e-9, "{:?}", w.cost);
        // and it is the same on every reading
        assert_eq!(
            what_if(&Reckoning::of(&rs, &p, true), &obs),
            Some(w.clone())
        );
        assert_eq!(
            w.line(None),
            "in all (1 finding): waiting 195 ms → 189 ms · 9 → 6 requests",
            "a cost that reads the same before and after is not printed as a change"
        );
    }

    #[test]
    fn a_finding_that_names_no_request_is_left_out_and_the_line_says_which_count() {
        let rs: Vec<Record> = (0..20u64)
            .map(|i| Record {
                id: i + 1,
                time: DateTime::from_timestamp_millis(1_700_000_000_000 + i as i64 * 50).unwrap(),
                method: "GET".into(),
                kind: "GetObject".into(),
                bucket: Some("b".into()),
                key: Some("conf.json".into()),
                status: Some(200),
                latency_ms: 10.0,
                ..Default::default()
            })
            .collect();
        let p = profile(&rs, &RequestPrices::default());
        let mut obs = observations(&rs, &episodes(&rs));
        let mut vague = obs
            .iter()
            .find(|o| o.phrases[0].key == "obs.hot")
            .unwrap()
            .clone();
        vague.saved_ids.clear();
        vague.phrases[0].key = "obs.listed";
        obs.push(vague.clone());
        let w = what_if(&Reckoning::of(&rs, &p, true), &obs).unwrap();
        assert_eq!((w.findings, w.of_findings), (1, 2));
        assert_eq!(w.requests, (20, 1));
        assert!(
            w.line(None).starts_with(
                "in all (1 of 2 findings: a key read again and again): waiting 200 ms → 10 ms · 20 → 1 requests"
            ),
            "{}",
            w.line(None)
        );
        // nothing that can be counted: nothing is said
        assert_eq!(what_if(&Reckoning::of(&rs, &p, true), &[vague]), None);
    }
}
