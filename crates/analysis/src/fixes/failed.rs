//! The fixes for requests that failed while the program went on
//! ([`crate::detect`]'s `failed`, 56.0): each in boto3, aiobotocore, Java,
//! Go, JavaScript and the AWS SDK for Rust.

use super::{ASYNCIO, Fix, RUST_AWS, f};

pub(super) fn for_key(key: &str) -> Vec<Fix> {
    match key {
        "obs.failed" => vec![
            f(
                "python",
                r##"# what could not be written is kept, and the run ends with an error where any is left: nothing after it takes it for done
from botocore.exceptions import BotoCoreError, ClientError
failed = {}
for k in keys:
    try:
        s3.put_object(Bucket=b, Key=k, Body=body)
    except (BotoCoreError, ClientError) as e:
        failed[k] = e
if failed:
    raise RuntimeError(f"{len(failed)} of {len(keys)} not written: {failed}")"##,
            ),
            f(
                ASYNCIO,
                r##"# what could not be written is kept, and the run ends with an error where any is left: nothing after it takes it for done
import asyncio
done = await asyncio.gather(*(s3.put_object(Bucket=b, Key=k, Body=body) for k in keys), return_exceptions=True)
failed = {k: e for k, e in zip(keys, done) if isinstance(e, BaseException)}
if failed:
    raise RuntimeError(f"{len(failed)} of {len(keys)} not written: {failed}")"##,
            ),
            f(
                "java",
                r##"// what could not be written is kept, and the run ends with an error where any is left: nothing after it takes it for done
var failed = new TreeMap<String, Exception>();
for (String k : keys) {
    try {
        s3.putObject(r -> r.bucket(b).key(k), RequestBody.fromBytes(body));
    } catch (software.amazon.awssdk.core.exception.SdkException e) {
        failed.put(k, e);
    }
}
if (!failed.isEmpty()) throw new IllegalStateException("not written: " + failed);"##,
            ),
            f(
                "go",
                r##"// every error is kept, and returned: nothing after it takes what failed for done
var failed []error
for _, k := range keys {
    if _, err := s3c.PutObject(ctx, &s3.PutObjectInput{Bucket: &b, Key: &k, Body: bytes.NewReader(body)}); err != nil {
        failed = append(failed, fmt.Errorf("%s: %w", k, err))
    }
}
if err := errors.Join(failed...); err != nil {
    return err
}"##,
            ),
            f(
                "js",
                r##"// what could not be written is kept, and the run ends with an error where any is left: nothing after it takes it for done
import { PutObjectCommand } from "@aws-sdk/client-s3";
const done = await Promise.allSettled(keys.map((k) => s3.send(new PutObjectCommand({ Bucket: b, Key: k, Body: body }))));
const failed = keys.filter((_, i) => done[i].status === "rejected");
if (failed.length) throw new Error(`${failed.length} of ${keys.length} not written: ${failed}`);"##,
            ),
            f(
                RUST_AWS,
                r##"// what could not be written is kept, and returned as an error: nothing after it takes it for done
let mut failed = Vec::new();
for k in &keys {
    if let Err(e) = s3.put_object().bucket(b).key(k).body(body.clone().into()).send().await {
        failed.push(format!("{k}: {e}"));
    }
}
if !failed.is_empty() {
    return Err(format!("not written: {failed:?}").into());
}"##,
            ),
        ],
        "obs.failed.read" => vec![
            f(
                "python",
                r##"# only "not there" is an answer: any other failure ends it, and is not taken for an empty object
from botocore.exceptions import ClientError
try:
    data = s3.get_object(Bucket=b, Key=k)["Body"].read()
except ClientError as e:
    if e.response["Error"]["Code"] != "NoSuchKey":
        raise
    data = None"##,
            ),
            f(
                ASYNCIO,
                r##"# only "not there" is an answer: any other failure ends it, and is not taken for an empty object
from botocore.exceptions import ClientError
try:
    data = await (await s3.get_object(Bucket=b, Key=k))["Body"].read()
except ClientError as e:
    if e.response["Error"]["Code"] != "NoSuchKey":
        raise
    data = None"##,
            ),
            f(
                "java",
                r##"// only "not there" is an answer: any other failure ends it, and is not taken for an empty object
byte[] data = null;
try {
    data = s3.getObjectAsBytes(r -> r.bucket(b).key(k)).asByteArray();
} catch (NoSuchKeyException e) {
    // not there
}"##,
            ),
            f(
                "go",
                r##"// only "not there" is an answer: any other failure is returned, and is not taken for an empty object
got, err := s3c.GetObject(ctx, &s3.GetObjectInput{Bucket: &b, Key: &k})
var none *types.NoSuchKey
if err != nil && !errors.As(err, &none) {
    return err
}
if err == nil {
    defer got.Body.Close()
}"##,
            ),
            f(
                "js",
                r##"// only "not there" is an answer: any other failure ends it, and is not taken for an empty object
import { GetObjectCommand, NoSuchKey } from "@aws-sdk/client-s3";
let data;
try {
    data = await (await s3.send(new GetObjectCommand({ Bucket: b, Key: k }))).Body.transformToByteArray();
} catch (e) {
    if (!(e instanceof NoSuchKey)) throw e;
}"##,
            ),
            f(
                RUST_AWS,
                r##"// only "not there" is an answer: any other failure is returned, and is not taken for an empty object
let data = match s3.get_object().bucket(b).key(k).send().await {
    Ok(got) => Some(got.body.collect().await?.into_bytes()),
    Err(e) if e.as_service_error().is_some_and(|e| e.is_no_such_key()) => None,
    Err(e) => return Err(e.into()),
};"##,
            ),
        ],
        _ => Vec::new(),
    }
}
