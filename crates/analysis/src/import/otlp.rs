//! OpenTelemetry traces as requests: the spans an AWS SDK's instrumentation
//! makes of its S3 calls (`rpc.system = aws-api`, `rpc.service = S3`), as
//! OTLP JSON writes them (`{"resourceSpans": …}`: a file the Collector's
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
            } else if let Some(d) = v["doubleValue"].as_f64() {
                d.to_string()
            } else {
                return None;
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
        let resource = attributes(&rs["resource"]["attributes"]);
        let of_resource = |k: &str| {
            resource
                .iter()
                .find(|(key, _)| *key == k)
                .map(|(_, v)| v.clone())
        };
        let service = of_resource("service.name");
        // (`instrumentationLibrarySpans` before OTLP 0.15)
        let scopes = rs["scopeSpans"]
            .as_array()
            .or_else(|| rs["instrumentationLibrarySpans"].as_array());
        for span in scopes
            .into_iter()
            .flatten()
            .flat_map(|s| s["spans"].as_array().into_iter().flatten())
        {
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
            let s3 = get(&["rpc.system"]) == Some("aws-api")
                && get(&["rpc.service"]).is_some_and(|s| s.eq_ignore_ascii_case("s3"));
            if !s3 {
                *other += 1;
                continue;
            }
            let (Some(start), end) = (
                nanos(&span["startTimeUnixNano"]),
                nanos(&span["endTimeUnixNano"]),
            ) else {
                *malformed += 1;
                continue;
            };
            let time = DateTime::<Utc>::from_timestamp(
                (start / 1_000_000_000) as i64,
                (start % 1_000_000_000) as u32,
            );
            let Some(time) = time else {
                *malformed += 1;
                continue;
            };
            let ms = end
                .filter(|e| *e >= start)
                .map_or(0.0, |e| (e - start) as f64 / 1e6);
            // the operation: rpc.method, else the span's name (`S3.GetObject`)
            let span_name = span["name"].as_str().unwrap_or("");
            let operation = get(&["rpc.method"]).map(String::from).unwrap_or_else(|| {
                span_name
                    .rsplit(['.', '/', ' '])
                    .next()
                    .unwrap_or(span_name)
                    .to_string()
            });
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
            let status = get(&["http.response.status_code", "http.status_code"])
                .and_then(|s| s.parse::<u16>().ok())
                .filter(|s| (100..=999).contains(s));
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
                .or_else(|| of_resource("cloud.region"))
            {
                r.rare_mut().region = Some(region.as_str().into());
            }
            r.rare_mut().request_id = get(&["aws.request_id"]).map(String::from);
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
                r.rare_mut().requester = service.clone();
            }
            if let Some(ua) = get(&["user_agent.original", "http.user_agent"]) {
                headers.push(reqlog::Header::new("user-agent", ua));
            }
            if let Some(src) = get(&["aws.s3.copy_source"]) {
                headers.push(reqlog::Header::new("x-amz-copy-source", src));
            }
            r.lists_mut().request_headers = headers;
            let size = |keys: &[&str]| get(keys).and_then(|v| v.parse::<u64>().ok());
            r.request_bytes =
                size(&["http.request.body.size", "http.request_content_length"]).into();
            r.response_bytes =
                size(&["http.response.body.size", "http.response_content_length"]).into();
            // what failed: the store's error code, when the exception names
            // one (`NoSuchKey`, `botocore.errorfactory.NoSuchKey`)
            let exception = span["events"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|e| e["name"].as_str() == Some("exception"))
                .find_map(|e| {
                    attributes(&e["attributes"])
                        .into_iter()
                        .find(|(k, _)| *k == "exception.type")
                        .map(|(_, v)| v)
                });
            let code = get(&["aws.s3.error_code", "error.type"])
                .map(String::from)
                .or(exception)
                .map(|t| t.rsplit(['.', ':', '$']).next().unwrap_or(&t).to_string())
                .filter(|c| {
                    c.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                        && c.chars().all(|c| c.is_ascii_alphanumeric())
                });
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
            out.push(r);
        }
    }
    out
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
