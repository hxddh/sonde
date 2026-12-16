//! OpenTelemetry traces as requests: the spans an AWS SDK's instrumentation
//! makes of its S3 calls ([`is_s3`]: `rpc.system` or, by the stable RPC
//! conventions, `rpc.system.name` = `aws-api`, and S3 named by
//! `rpc.service`, a qualified `rpc.method`, the span's name or
//! `aws.s3.bucket`), as OTLP JSON writes them (`{"resourceSpans": …}`: a file the Collector's
//! file exporter writes a document a line, or one document). One call, one
//! request: its operation (`rpc.method`), bucket and key (`aws.s3.bucket`,
//! `aws.s3.key`), status (`http.response.status_code`), its time and
//! duration, and where the program's code made it (`code.*`) or else the
//! service (`service.name`) as who sent it. Other spans (a program's own, an
//! HTTP client's under an SDK's call, another service's) are no request
//! to S3: counted in `other`, left out.

use chrono::{DateTime, Utc};
use reqlog::Record;
use serde_json::Value;

/// A span's attributes by key, a value as text: OTLP JSON writes one as
/// `{"stringValue": …}`, `{"intValue": "200"}` (a string, or a number),
/// `{"boolValue": …}`, `{"doubleValue": …}`.
fn attributes(list: &Value) -> Vec<(&str, String)> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| {
            let key = a["key"].as_str()?;
            let v = &a["value"];
            let text = if let Some(s) = v["stringValue"].as_str() {
                s.to_string()
            } else if let Some(n) = v.get("intValue").filter(|n| !n.is_null()) {
                match n {
                    Value::String(s) => s.clone(),
                    n => n.to_string(),
                }
            } else if let Some(b) = v["boolValue"].as_bool() {
                b.to_string()
            } else {
                v["doubleValue"].as_f64()?.to_string()
            };
            Some((key, text))
        })
        .collect()
}

/// A time in nanoseconds since the epoch, as OTLP JSON writes it (a string
/// of digits, or a number).
fn nanos(v: &Value) -> Option<i128> {
    match v {
        Value::String(s) => s.trim().parse().ok(),
        Value::Number(n) => n.as_u64().map(i128::from),
        _ => None,
    }
    .filter(|n| *n > 0)
}

/// The method an S3 operation is sent with, when the span does not say it.
fn method_of(operation: &str) -> &'static str {
    match operation {
        o if o.starts_with("Get") || o.starts_with("List") => "GET",
        o if o.starts_with("Head") => "HEAD",
        "DeleteObjects" => "POST",
        o if o.starts_with("Delete") => "DELETE",
        "AbortMultipartUpload" => "DELETE",
        "CreateMultipartUpload"
        | "CompleteMultipartUpload"
        | "RestoreObject"
        | "SelectObjectContent" => "POST",
        _ => "PUT",
    }
}

/// The bare S3 operation of an `rpc.method` or a span's name, however it
/// is qualified: `GetObject`, `S3/GetObject`, `S3.GetObject`,
/// `com.amazonaws.s3.GetObject`, `com.amazonaws.s3.AmazonS3/GetObject`.
fn bare(method: &str) -> &str {
    method.rsplit(['.', '/', ' ']).next().unwrap_or(method)
}

/// What qualifies a method (`com.amazonaws.s3` of
/// `com.amazonaws.s3.GetObject`), none when it is bare.
fn qualifier(method: &str) -> Option<&str> {
    method
        .rfind(['.', '/', ' '])
        .map(|i| &method[..i])
        .filter(|q| !q.is_empty())
}

/// Whether a qualifier names S3: one of its parts is `S3` or `AmazonS3`
/// (`com.amazonaws.s3control` is another service).
fn names_s3(qualifier: &str) -> bool {
    qualifier
        .split(['.', '/', ' '])
        .any(|p| p.eq_ignore_ascii_case("s3") || p.eq_ignore_ascii_case("amazons3"))
}

/// Whether a span is an AWS SDK's call to S3, by the attributes it has.
/// The system: `rpc.system` (before semconv 1.39) or `rpc.system.name`
/// (the stable RPC conventions), `aws-api`. The service: `rpc.service`
/// when it is there (deprecated since 1.39); else the qualifier of a fully
/// qualified `rpc.method` (`S3/GetObject`, `com.amazonaws.s3.GetObject`),
/// else of the span's name (`S3.GetObject`), else `aws.s3.bucket`.
fn is_s3<'v>(get: &dyn Fn(&[&str]) -> Option<&'v str>, span_name: &str) -> bool {
    let system = get(&["rpc.system.name", "rpc.system"]);
    if !system.is_some_and(|s| s.eq_ignore_ascii_case("aws-api")) {
        return false;
    }
    if let Some(service) = get(&["rpc.service"]) {
        return service.eq_ignore_ascii_case("s3") || service.eq_ignore_ascii_case("amazons3");
    }
    match get(&["rpc.method"]).and_then(qualifier) {
        Some(q) => names_s3(q),
        None => qualifier(span_name).is_some_and(names_s3) || get(&["aws.s3.bucket"]).is_some(),
    }
}

/// Whether a text reads as one OTLP JSON document of spans, by its first
/// characters.
pub(super) fn is_otlp(head: &str) -> bool {
    head.contains("\"resourceSpans\"")
}

/// The S3 calls of one OTLP JSON document (`{"resourceSpans": …}`). A span
/// of S3's that does not say when is counted in `malformed`; any other span
/// in `other`.
pub(super) fn spans(
    doc: &Value,
    malformed: &mut usize,
    other: &mut usize,
    hosts: &mut std::collections::BTreeMap<String, usize>,
) -> Vec<Record> {
    let mut out = Vec::new();
    for rs in doc["resourceSpans"].as_array().into_iter().flatten() {
        let resource = Resource::of(&rs["resource"]);
        // (`instrumentationLibrarySpans` before OTLP 0.15; a document with
        // both, which no exporter writes, has both read)
        let scopes = ["scopeSpans", "instrumentationLibrarySpans"]
            .into_iter()
            .flat_map(|k| rs[k].as_array().into_iter().flatten());
        for span in scopes.flat_map(|s| s["spans"].as_array().into_iter().flatten()) {
            out.extend(span_of(span, &resource, malformed, other, hosts));
        }
    }
    out
}

/// What of a span's resource its requests say: the service that sent
/// them, and the region it ran in.
#[derive(Default)]
pub(super) struct Resource {
    service: Option<String>,
    region: Option<String>,
}

impl Resource {
    #[cfg(test)]
    pub(super) fn service(&self) -> Option<String> {
        self.service.clone()
    }

    #[cfg(test)]
    pub(super) fn region(&self) -> Option<String> {
        self.region.clone()
    }

    /// Of a `resource` (`{"attributes": […]}`).
    pub(super) fn of(resource: &Value) -> Resource {
        let attrs = attributes(&resource["attributes"]);
        let of = |k: &str| {
            attrs
                .iter()
                .find(|(key, _)| *key == k)
                .map(|(_, v)| v.clone())
        };
        Resource {
            service: of("service.name"),
            region: of("cloud.region"),
        }
    }
}

/// One span as a request, of `resource`: none when it is no call to S3
/// (counted in `other`) or does not say when (in `malformed`).
pub(super) fn span_of(
    span: &Value,
    resource: &Resource,
    malformed: &mut usize,
    other: &mut usize,
    hosts: &mut std::collections::BTreeMap<String, usize>,
) -> Option<Record> {
    let attrs = attributes(&span["attributes"]);
    let get = |keys: &[&str]| {
        keys.iter().find_map(|k| {
            attrs
                .iter()
                .find(|(key, _)| key == k)
                .map(|(_, v)| v.as_str())
                .filter(|v| !v.is_empty())
        })
    };
    let span_name = span["name"].as_str().unwrap_or("");
    if !is_s3(&get, span_name) {
        *other += 1;
        return None;
    }
    let (Some(start), end) = (
        nanos(&span["startTimeUnixNano"]),
        nanos(&span["endTimeUnixNano"]),
    ) else {
        *malformed += 1;
        return None;
    };
    let time = i64::try_from(start / 1_000_000_000)
        .ok()
        .zip(u32::try_from(start % 1_000_000_000).ok())
        .and_then(|(s, ns)| DateTime::<Utc>::from_timestamp(s, ns));
    let Some(time) = time else {
        *malformed += 1;
        return None;
    };
    let ms = end
        .filter(|e| *e >= start)
        .map_or(0.0, |e| (e - start) as f64 / 1e6);
    // the operation: rpc.method (the stable conventions' `_OTHER` says
    // the instrumentation did not know it: `rpc.method_original` does),
    // else the span's name (`S3.GetObject`); bare, however qualified
    let method = match get(&["rpc.method"]) {
        Some("_OTHER") => get(&["rpc.method_original"]),
        m => m,
    };
    let operation = bare(method.unwrap_or(span_name)).to_string();
    let url = get(&["url.full", "http.url"]).and_then(|u| reqwest::Url::parse(u).ok());
    let method = get(&["http.request.method", "http.method"])
        .map(str::to_ascii_uppercase)
        .unwrap_or_else(|| method_of(&operation).to_string());
    let bucket = get(&["aws.s3.bucket"]).map(String::from);
    let key = get(&["aws.s3.key"]).map(String::from);
    let mut query = url
        .as_ref()
        .and_then(|u| u.query())
        .map(super::query_of)
        .unwrap_or_default();
    query.retain(|(k, _)| !sonde_proxy::PRESIGN_PARAMS.contains(&k.as_str()));
    for (attr, name) in [
        ("aws.s3.upload_id", "uploadId"),
        ("aws.s3.part_number", "partNumber"),
    ] {
        if let Some(v) = get(&[attr])
            && !query.iter().any(|(k, _)| k == name)
        {
            query.push((name.to_string(), v.to_string()));
        }
    }
    let http = |v: &str| v.parse::<u16>().ok().filter(|s| (100..=999).contains(s));
    // what failed: the store's error code, when the span names one (an
    // exception's type, `NoSuchKey`, `botocore.errorfactory.NoSuchKey`)
    let exception = |name: &str| {
        span["events"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|e| e["name"].as_str() == Some("exception"))
            .find_map(|e| {
                attributes(&e["attributes"])
                    .into_iter()
                    .find(|(k, _)| *k == name)
                    .map(|(_, v)| v)
            })
    };
    // a generic `error.type` (`ClientError`, the Java SDK v1's
    // `AmazonS3Exception`) leaves it to the exception: its type, else the
    // code its message names
    let code = get(&["aws.s3.error_code", "error.type"])
        .and_then(s3_code)
        .or_else(|| exception("exception.type").and_then(|t| s3_code(&t)))
        .or_else(|| exception("exception.message").and_then(|m| code_in_message(&m)));
    // the HTTP status; else the RPC's (semconv 1.45 `rpc.status_code`,
    // before it `rpc.response.status_code`), a number or the store's code;
    // else `error.type` as a number or a code S3 answers with
    let rpc = get(&["rpc.status_code", "rpc.response.status_code"]);
    let code = code.or_else(|| rpc.and_then(s3_code));
    let status = get(&["http.response.status_code", "http.status_code"])
        .and_then(http)
        .or_else(|| rpc.and_then(http))
        .or_else(|| get(&["error.type"]).and_then(http))
        .or_else(|| code.as_deref().and_then(super::known_status));
    // an error span with no status: no answer came (a timeout, the
    // connection lost); else one that said nothing of it is answered
    let error = span["status"]["code"].as_i64() == Some(2)
        || span["status"]["code"].as_str() == Some("STATUS_CODE_ERROR");
    let status = status.or((!error).then_some(200));
    let mut r = super::record(time, &method, bucket, key, query, status, ms);
    if !operation.is_empty() {
        r.kind = operation.as_str().into();
    }
    // the store it went to
    let host = get(&["server.address", "net.peer.name"])
        .map(String::from)
        .or_else(|| url.as_ref().and_then(|u| u.host_str().map(String::from)));
    if let Some(h) = host.and_then(|h| super::store_host(&h, r.bucket.as_deref())) {
        *hosts.entry(h).or_default() += 1;
    }
    if let Some(region) = get(&["aws.region", "cloud.region"])
        .map(String::from)
        .or_else(|| resource.region.clone())
    {
        r.rare_mut().region = Some(region.as_str().into());
    }
    r.rare_mut().request_id = get(&["aws.request_id"]).map(String::from);
    // `x-amz-id-2` (semconv 1.39's `aws.extended_request_id`)
    r.rare_mut().host_id = get(&["aws.extended_request_id"]).map(String::from);
    if let Some(u) = &url {
        let mut shown = u.clone();
        shown.set_query(None);
        r.rare_mut().url = shown.to_string();
    }
    // where in the program's code the call was made, else the
    // service that made it, as an imported log's requester
    let file = get(&["code.file.path", "code.filepath"]);
    let line = get(&["code.line.number", "code.lineno"]);
    let function = get(&["code.function.name", "code.function"]);
    let mut headers = Vec::new();
    if let (Some(f), Some(l)) = (file, line) {
        let place = match function {
            Some(func) => format!("{f}:{l} {func}"),
            None => format!("{f}:{l}"),
        };
        headers.push(reqlog::Header::new(
            sonde_proxy::callers::CALLER_HEADER,
            place,
        ));
    } else {
        r.lists_mut().requester = resource.service.as_deref().map(Into::into);
    }
    if let Some(ua) = get(&["user_agent.original", "http.user_agent"]) {
        headers.push(reqlog::Header::new("user-agent", ua));
    }
    if let Some(src) = get(&["aws.s3.copy_source"]) {
        headers.push(reqlog::Header::new("x-amz-copy-source", src));
    }
    r.lists_mut().request_headers = headers;
    let size = |keys: &[&str]| get(keys).and_then(|v| v.parse::<u64>().ok());
    r.request_bytes = size(&["http.request.body.size", "http.request_content_length"]).into();
    r.response_bytes = size(&["http.response.body.size", "http.response_content_length"]).into();
    match status {
        Some(s) if s >= 300 => {
            if let Some(c) = code {
                r.rare_mut().error_body = Some(format!("<Error><Code>{c}</Code></Error>"));
            }
        }
        None => {
            let why = span["status"]["message"].as_str().unwrap_or("");
            r.rare_mut().transport_error = Some(if why.is_empty() {
                "no answer".to_string()
            } else {
                why.to_string()
            });
        }
        _ => {}
    }
    Some(r)
}

/// The S3 error code a span's `error.type`, exception type or RPC status
/// names: the last word of a qualified name (`NoSuchKey` of
/// `botocore.errorfactory.NoSuchKey`, of the Java SDK's
/// `software.amazon.awssdk.services.s3.model.NoSuchKeyException`), in
/// S3's own case (`SlowDown`). None for a class of the language's or the
/// SDK's own (`java.net.SocketTimeoutException`,
/// `botocore.exceptions.ReadTimeoutError`: no answer came), a gRPC status
/// (`UNAVAILABLE`), or `_OTHER`.
fn s3_code(t: &str) -> Option<String> {
    let (qualifier, last) = match t.rfind(['.', ':', '$']) {
        Some(i) => (Some(&t[..i]), &t[i + 1..]),
        None => (None, t),
    };
    let last = match qualifier {
        None => last,
        Some(q) if q.ends_with("errorfactory") => last,
        // the Java SDK's modeled exceptions (S3Exception is any of them)
        // (`S3Exception`, and the SDK v1's `AmazonS3Exception`, are any of
        // them)
        Some(q) if q.ends_with(".s3.model") => last
            .strip_suffix("Exception")
            .filter(|c| !matches!(*c, "S3" | "AmazonS3"))?,
        Some(_) => return None,
    };
    let word = last.chars().next().is_some_and(|c| c.is_ascii_uppercase())
        && last.chars().all(|c| c.is_ascii_alphanumeric())
        && last.chars().any(|c| c.is_ascii_lowercase())
        && !last.ends_with("Exception");
    word.then(|| last.to_string())
}

/// The S3 error code an SDK's exception message names: botocore's
/// `An error occurred (NoSuchKey) when calling …`, the Java SDK v1's
/// `(Service: Amazon S3; Status Code: 404; Error Code: NoSuchKey; …)`.
fn code_in_message(m: &str) -> Option<String> {
    let after = |at: &str, end: &[char]| {
        let rest = &m[m.find(at)? + at.len()..];
        Some(&rest[..rest.find(end)?])
    };
    after("An error occurred (", &[')'])
        .or_else(|| after("Error Code: ", &[';', ')']))
        .and_then(|c| s3_code(c.trim()))
}

/// An OTLP JSON file's S3 calls: one document, or one a line (the
/// Collector's file exporter). A line that does not read is counted in
/// `malformed`.
pub(super) fn read(
    text: &str,
    malformed: &mut usize,
    other: &mut usize,
    hosts: &mut std::collections::BTreeMap<String, usize>,
) -> Vec<Record> {
    if let Ok(doc) = serde_json::from_str::<Value>(text) {
        return spans(&doc, malformed, other, hosts);
    }
    let mut out = Vec::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        match serde_json::from_str::<Value>(line) {
            Ok(doc) => out.extend(spans(&doc, malformed, other, hosts)),
            Err(_) => *malformed += 1,
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A span named `name` with string attributes `attrs`, a millisecond long.
    fn span(name: &str, attrs: &[(&str, &str)]) -> Value {
        let attributes: Vec<Value> = attrs
            .iter()
            .map(|(k, v)| serde_json::json!({"key": k, "value": {"stringValue": v}}))
            .collect();
        serde_json::json!({
            "name": name,
            "startTimeUnixNano": "1767225600000000000",
            "endTimeUnixNano": "1767225600001000000",
            "attributes": attributes,
        })
    }

    /// The span as a request, and how many spans were left out as other.
    fn read(s: &Value) -> (Option<Record>, usize) {
        let (mut malformed, mut other) = (0, 0);
        let mut hosts = Default::default();
        let r = span_of(
            s,
            &Resource::default(),
            &mut malformed,
            &mut other,
            &mut hosts,
        );
        assert_eq!(malformed, 0);
        (r, other)
    }

    #[test]
    fn the_stable_rpc_conventions_name_s3_as_the_old_ones_did() {
        let cases: &[(&str, &[(&str, &str)])] = &[
            // before semconv 1.39
            (
                "S3.GetObject",
                &[
                    ("rpc.system", "aws-api"),
                    ("rpc.service", "S3"),
                    ("rpc.method", "GetObject"),
                ],
            ),
            // `OTEL_SEMCONV_STABILITY_OPT_IN=rpc`: no rpc.system, no rpc.service
            (
                "S3/GetObject",
                &[
                    ("rpc.system.name", "aws-api"),
                    ("rpc.method", "S3/GetObject"),
                ],
            ),
            (
                "GetObject",
                &[
                    ("rpc.system.name", "aws-api"),
                    ("rpc.method", "com.amazonaws.s3.GetObject"),
                ],
            ),
            (
                "x",
                &[
                    ("rpc.system.name", "aws-api"),
                    ("rpc.method", "com.amazonaws.s3.AmazonS3/GetObject"),
                ],
            ),
            // `rpc/dup`: both
            (
                "S3.GetObject",
                &[
                    ("rpc.system", "aws-api"),
                    ("rpc.system.name", "aws-api"),
                    ("rpc.service", "S3"),
                    ("rpc.method", "S3.GetObject"),
                ],
            ),
            // by the span's name, by the bucket
            ("S3.GetObject", &[("rpc.system.name", "aws-api")]),
            (
                "S3/GetObject",
                &[("rpc.system.name", "aws-api"), ("rpc.method", "GetObject")],
            ),
            (
                "aws.call",
                &[
                    ("rpc.system.name", "aws-api"),
                    ("rpc.method", "GetObject"),
                    ("aws.s3.bucket", "lake"),
                ],
            ),
            // an operation the instrumentation did not know
            (
                "S3/x",
                &[
                    ("rpc.system.name", "aws-api"),
                    ("rpc.method", "_OTHER"),
                    ("rpc.method_original", "S3/GetObject"),
                    ("aws.s3.bucket", "lake"),
                ],
            ),
        ];
        for (name, attrs) in cases {
            let (r, other) = read(&span(name, attrs));
            let r = r.unwrap_or_else(|| panic!("{name} {attrs:?} left out"));
            assert_eq!(
                (r.kind.as_str(), r.method.as_str(), other),
                ("GetObject", "GET", 0)
            );
        }
    }

    #[test]
    fn another_services_span_is_still_left_out() {
        let cases: &[(&str, &[(&str, &str)])] = &[
            (
                "DynamoDB.GetItem",
                &[("rpc.system", "aws-api"), ("rpc.service", "DynamoDB")],
            ),
            (
                "x",
                &[
                    ("rpc.system.name", "aws-api"),
                    ("rpc.method", "DynamoDB/GetItem"),
                ],
            ),
            (
                "x",
                &[
                    ("rpc.system.name", "aws-api"),
                    ("rpc.method", "com.amazonaws.s3control.GetJob"),
                ],
            ),
            // the service said is not S3, whatever the bucket
            (
                "S3.GetObject",
                &[
                    ("rpc.system", "aws-api"),
                    ("rpc.service", "SQS"),
                    ("aws.s3.bucket", "b"),
                ],
            ),
            // no AWS SDK's call: an HTTP client's, a gRPC call's
            (
                "GET",
                &[("http.request.method", "GET"), ("aws.s3.bucket", "b")],
            ),
            (
                "S3/GetObject",
                &[("rpc.system.name", "grpc"), ("rpc.method", "S3/GetObject")],
            ),
            // a bare method and nothing else to say S3
            (
                "GetItem",
                &[("rpc.system.name", "aws-api"), ("rpc.method", "GetItem")],
            ),
        ];
        for (name, attrs) in cases {
            let (r, other) = read(&span(name, attrs));
            assert!(r.is_none() && other == 1, "{name} {attrs:?} read as S3");
        }
    }

    #[test]
    fn the_extended_request_id_is_the_records_host_id() {
        let (r, _) = read(&span(
            "S3.PutObject",
            &[
                ("rpc.system.name", "aws-api"),
                ("rpc.method", "S3/PutObject"),
                ("aws.request_id", "R1"),
                ("aws.extended_request_id", "H2"),
            ],
        ));
        let r = r.unwrap();
        assert_eq!((r.kind.as_str(), r.method.as_str()), ("PutObject", "PUT"));
        assert_eq!(r.rare().request_id.as_deref(), Some("R1"));
        assert_eq!(r.rare().host_id.as_deref(), Some("H2"));
    }

    #[test]
    fn an_s3_code_is_the_stores_word_never_a_class_of_the_language() {
        for (t, code) in [
            ("NoSuchKey", Some("NoSuchKey")),
            ("SlowDown", Some("SlowDown")),
            ("botocore.errorfactory.NoSuchKey", Some("NoSuchKey")),
            (
                "software.amazon.awssdk.services.s3.model.NoSuchKeyException",
                Some("NoSuchKey"),
            ),
            ("software.amazon.awssdk.services.s3.model.S3Exception", None),
            // the Java SDK v1's one exception of every code (38.0's review:
            // read as the code `AmazonS3`)
            ("com.amazonaws.services.s3.model.AmazonS3Exception", None),
            ("java.net.SocketTimeoutException", None),
            ("botocore.exceptions.ReadTimeoutError", None),
            ("botocore.exceptions.ClientError", None),
            ("UNAVAILABLE", None),
            ("_OTHER", None),
            ("503", None),
        ] {
            assert_eq!(s3_code(t).as_deref(), code, "{t}");
        }
    }

    /// 38.0's review: a generic `error.type` (`ClientError`, the Java SDK
    /// v1's `AmazonS3Exception`) hid the code the exception event names, by
    /// its type or its message.
    #[test]
    fn a_generic_error_type_leaves_the_code_to_the_exception() {
        let failed = |error_type: &str, exception: &[(&str, &str)]| {
            let mut s = span(
                "S3.GetObject",
                &[
                    ("rpc.system", "aws-api"),
                    ("rpc.service", "S3"),
                    ("rpc.method", "GetObject"),
                    ("http.status_code", "404"),
                    ("error.type", error_type),
                ],
            );
            let attributes: Vec<Value> = exception
                .iter()
                .map(|(k, v)| serde_json::json!({"key": k, "value": {"stringValue": v}}))
                .collect();
            s["events"] = serde_json::json!([{"name": "exception", "attributes": attributes}]);
            crate::episode::code_of(&read(&s).0.unwrap()).map(String::from)
        };
        assert_eq!(
            failed(
                "botocore.exceptions.ClientError",
                &[("exception.type", "botocore.errorfactory.NoSuchKey")]
            )
            .as_deref(),
            Some("NoSuchKey")
        );
        assert_eq!(
            failed(
                "botocore.exceptions.ClientError",
                &[
                    ("exception.type", "botocore.exceptions.ClientError"),
                    (
                        "exception.message",
                        "An error occurred (NoSuchKey) when calling the GetObject operation: The specified key does not exist."
                    )
                ]
            )
            .as_deref(),
            Some("NoSuchKey")
        );
        assert_eq!(
            failed(
                "com.amazonaws.services.s3.model.AmazonS3Exception",
                &[
                    ("exception.type", "com.amazonaws.services.s3.model.AmazonS3Exception"),
                    (
                        "exception.message",
                        "The specified key does not exist. (Service: Amazon S3; Status Code: 404; Error Code: NoSuchKey; Request ID: R1)"
                    )
                ]
            )
            .as_deref(),
            Some("NoSuchKey")
        );
        assert_eq!(
            failed(
                "com.amazonaws.services.s3.model.AmazonS3Exception",
                &[(
                    "exception.type",
                    "com.amazonaws.services.s3.model.AmazonS3Exception"
                )]
            ),
            None
        );
    }

    #[test]
    fn a_method_is_bare_however_it_is_qualified() {
        for m in [
            "GetPart",
            "S3/GetPart",
            "S3.GetPart",
            "com.amazonaws.s3.GetPart",
            "com.amazonaws.s3.AmazonS3/GetPart",
        ] {
            assert_eq!(bare(m), "GetPart");
        }
        assert_eq!(qualifier("GetPart"), None);
        assert!(names_s3("com.amazonaws.s3") && names_s3("S3") && !names_s3("s3control"));
    }
}
