//! A small in-memory S3 for tests: buckets, objects with conditional writes,
//! multipart uploads, paged ListObjectsV2, DeleteObjects. With
//! `honor_conditions: false` it ignores If-None-Match and If-Match, as some
//! stores do. `versioned` keeps every version of a key and a delete marker
//! for each delete, as a bucket with versioning on does; `log` is every
//! request it was sent (method, path and query, body).
#![allow(dead_code)]

use std::collections::{BTreeMap, HashMap};
use std::convert::Infallible;
use std::sync::Arc;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use parking_lot::Mutex;
use tokio::net::TcpListener;

type Object = (Vec<u8>, String);

#[derive(Default)]
pub struct State {
    pub buckets: BTreeMap<String, BTreeMap<String, Object>>,
    uploads: HashMap<String, (String, String, BTreeMap<u32, Object>)>,
    next: u64,
    /// Keep versions and delete markers.
    pub versioned: bool,
    /// (bucket, key, version id, whether it is a delete marker)
    pub versions: Vec<(String, String, String, bool)>,
    /// Every request: `METHOD /path?query`, and its body as text.
    pub log: Vec<(String, String)>,
    /// `DeleteObjects` is answered 501, as a store without it does.
    pub no_batch_delete: bool,
    /// Keys no delete removes (a batch names them among its errors).
    pub undeletable: Vec<String>,
    /// Multipart uploads are not aborted (the answer is 500).
    pub no_abort: bool,
    /// A completion is answered 200 with this `<Error>` code in its body,
    /// after whitespace, as S3 answers one that failed while it worked:
    /// the upload stays.
    pub complete_error: Option<String>,
    /// Every page of multipart uploads is the first, said to be truncated
    /// (a store whose listing never ends).
    pub same_uploads_page: bool,
}

impl State {
    /// How many multipart uploads are neither completed nor aborted.
    #[allow(dead_code)]
    pub fn open_uploads(&self) -> usize {
        self.uploads.len()
    }
    fn version(&mut self, bucket: &str, key: &str, marker: bool) {
        if self.versioned {
            self.next += 1;
            let id = format!("v{}", self.next);
            self.versions
                .push((bucket.to_string(), key.to_string(), id, marker));
        }
    }
}

pub struct MiniS3 {
    pub url: String,
    pub state: Arc<Mutex<State>>,
}

fn etag(data: &[u8]) -> String {
    format!("\"{}\"", &s3raw::sigv4::sha256_hex(data)[..32])
}

fn tags<'a>(xml: &'a str, name: &str) -> Vec<&'a str> {
    let (open, close) = (format!("<{name}>"), format!("</{name}>"));
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(i) = rest.find(&open) {
        let after = &rest[i + open.len()..];
        let Some(j) = after.find(&close) else { break };
        out.push(&after[..j]);
        rest = &after[j + close.len()..];
    }
    out
}

/// The payload of an `aws-chunked` body.
fn unframed(mut rest: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(eol) = rest.windows(2).position(|w| w == b"\r\n") {
        let size = String::from_utf8_lossy(&rest[..eol]).into_owned();
        let size = size.split(';').next().unwrap_or("");
        let n = usize::from_str_radix(size.trim(), 16).unwrap_or(0);
        if n == 0 {
            break;
        }
        out.extend_from_slice(&rest[eol + 2..eol + 2 + n]);
        rest = &rest[eol + 4 + n..];
    }
    out
}

fn reply(status: u16, headers: &[(&str, String)], body: impl Into<Bytes>) -> Response<Full<Bytes>> {
    let mut b = Response::builder()
        .status(status)
        .header("x-amz-request-id", "MINI");
    for (k, v) in headers {
        b = b.header(*k, v);
    }
    b.body(Full::new(body.into())).unwrap()
}

fn err(status: u16, code: &str) -> Response<Full<Bytes>> {
    reply(
        status,
        &[("content-type", "application/xml".into())],
        format!("<Error><Code>{code}</Code><Message>{code}</Message></Error>"),
    )
}

async fn serve(
    st: Arc<Mutex<State>>,
    honor: bool,
    req: Request<Incoming>,
) -> Result<Response<Full<Bytes>>, Infallible> {
    let (parts, body) = req.into_parts();
    // a request whose body stops before its end made nothing
    let Ok(body) = body.collect().await else {
        return Ok(err(400, "IncompleteBody"));
    };
    let body = body.to_bytes().to_vec();
    let host = parts
        .headers
        .get("host")
        .and_then(|h| h.to_str().ok())
        .unwrap_or("")
        .to_string();
    let (bucket, key) = sonde_proxy::parse_target(&host, parts.uri.path());
    let q = sonde_proxy::parse_query(parts.uri.query());
    let has = |n: &str| q.iter().any(|(k, _)| k == n);
    let get = |n: &str| q.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone());
    let header = |n: &str| {
        parts
            .headers
            .get(n)
            .and_then(|v| v.to_str().ok())
            .map(String::from)
    };
    let mut s = st.lock();
    s.log.push((
        format!("{} {}", parts.method, parts.uri),
        String::from_utf8_lossy(&body[..body.len().min(4096)]).into_owned(),
    ));
    // chunks are taken out of their framing, as a store does
    let framed = parts.headers.get("x-amz-content-sha256");
    let framed = framed.is_some_and(|v| v.as_bytes().starts_with(b"STREAMING-"));
    let body = if framed { unframed(&body) } else { body };
    let Some(bucket) = bucket else {
        return Ok(reply(200, &[], "<ListAllMyBucketsResult/>"));
    };
    let m = parts.method.as_str();
    Ok(match (m, key) {
        ("PUT", None) => match s.buckets.entry(bucket) {
            std::collections::btree_map::Entry::Occupied(_) => err(409, "BucketAlreadyOwnedByYou"),
            std::collections::btree_map::Entry::Vacant(v) => {
                v.insert(BTreeMap::new());
                reply(200, &[], "")
            }
        },
        ("PUT", Some(k)) if has("uploadId") => {
            let id = get("uploadId").unwrap();
            let n: u32 = get("partNumber").and_then(|n| n.parse().ok()).unwrap_or(0);
            match s.uploads.get_mut(&id) {
                Some(u) => {
                    let e = etag(&body);
                    u.2.insert(n, (body, e.clone()));
                    let _ = k;
                    reply(200, &[("etag", e)], "")
                }
                None => err(404, "NoSuchUpload"),
            }
        }
        ("PUT", Some(k)) => {
            let objects = s.buckets.entry(bucket.clone()).or_default();
            let existing = objects.get(&k).map(|o| o.1.clone());
            if honor {
                if header("if-none-match").as_deref() == Some("*") && existing.is_some() {
                    return Ok(err(412, "PreconditionFailed"));
                }
                if let Some(want) = header("if-match")
                    && existing.as_deref() != Some(want.as_str())
                {
                    return Ok(err(412, "PreconditionFailed"));
                }
            }
            let e = etag(&body);
            objects.insert(k.clone(), (body, e.clone()));
            s.version(&bucket, &k, false);
            reply(200, &[("etag", e)], "")
        }
        ("POST", Some(k)) if has("uploads") => {
            s.next += 1;
            let id = format!("upload-{}", s.next);
            s.uploads
                .insert(id.clone(), (bucket.clone(), k.clone(), BTreeMap::new()));
            reply(
                200,
                &[],
                format!(
                    "<InitiateMultipartUploadResult><Bucket>{bucket}</Bucket><Key>{k}</Key><UploadId>{id}</UploadId></InitiateMultipartUploadResult>"
                ),
            )
        }
        ("POST", Some(_)) if has("uploadId") => {
            let id = get("uploadId").unwrap();
            // a completion on If-None-Match: * over a key there: the upload stays
            if honor
                && header("if-none-match").as_deref() == Some("*")
                && s.uploads
                    .get(&id)
                    .is_some_and(|(b, k, _)| s.buckets.get(b).is_some_and(|o| o.contains_key(k)))
            {
                return Ok(err(412, "PreconditionFailed"));
            }
            if let Some(code) = s.complete_error.clone()
                && s.uploads.contains_key(&id)
            {
                return Ok(reply(
                    200,
                    &[("content-type", "application/xml".into())],
                    format!(
                        "{}\n<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Error><Code>{code}</Code><Message>We encountered an internal error. Please try again.</Message></Error>",
                        " ".repeat(3000)
                    ),
                ));
            }
            let Some((b, k, stored)) = s.uploads.remove(&id) else {
                return Ok(err(404, "NoSuchUpload"));
            };
            let xml = String::from_utf8_lossy(&body).to_string();
            let numbers = tags(&xml, "PartNumber");
            let etags = tags(&xml, "ETag");
            let mut data = Vec::new();
            for (n, e) in numbers.iter().zip(etags.iter()) {
                let n: u32 = n.trim().parse().unwrap_or(0);
                match stored.get(&n) {
                    Some((d, pe)) if pe == e.trim() => data.extend_from_slice(d),
                    _ => return Ok(err(400, "InvalidPart")),
                }
            }
            let e = format!(
                "\"{}-{}\"",
                &s3raw::sigv4::sha256_hex(&data)[..32],
                numbers.len()
            );
            s.buckets
                .entry(b.clone())
                .or_default()
                .insert(k.clone(), (data, e.clone()));
            s.version(&b, &k, false);
            reply(
                200,
                &[],
                format!(
                    "<CompleteMultipartUploadResult><ETag>{e}</ETag></CompleteMultipartUploadResult>"
                ),
            )
        }
        ("POST", None) if has("delete") && s.no_batch_delete => err(501, "NotImplemented"),
        ("POST", None) if has("delete") => {
            let xml = String::from_utf8_lossy(&body).to_string();
            let mut out = String::from("<DeleteResult>");
            for object in tags(&xml, "Object") {
                let Some(k) = tags(object, "Key").first().copied() else {
                    continue;
                };
                if s.undeletable.iter().any(|u| u == k) {
                    out.push_str(&format!(
                        "<Error><Key>{k}</Key><Code>AccessDenied</Code></Error>"
                    ));
                    continue;
                }
                match tags(object, "VersionId").first() {
                    Some(v) => s
                        .versions
                        .retain(|(b, key, id, _)| !(*b == bucket && key == k && id == v)),
                    None => {
                        s.buckets.entry(bucket.clone()).or_default().remove(k);
                        s.version(&bucket, k, true);
                    }
                }
                out.push_str(&format!("<Deleted><Key>{k}</Key></Deleted>"));
            }
            out.push_str("</DeleteResult>");
            reply(200, &[], out)
        }
        ("HEAD", None) if s.buckets.contains_key(&bucket) => reply(200, &[], ""),
        ("HEAD", None) => reply(404, &[], ""),
        ("GET", None) if has("uploads") => {
            // 1,000 a page, as S3 lists them, in the order of (key, upload id)
            let prefix = get("prefix").unwrap_or_default();
            let after = (!s.same_uploads_page)
                .then(|| get("key-marker").zip(get("upload-id-marker")))
                .flatten();
            let mut all: Vec<(&String, &String)> = s
                .uploads
                .iter()
                .filter(|(_, (b, k, _))| *b == bucket && k.starts_with(&prefix))
                .map(|(id, (_, k, _))| (k, id))
                .filter(|(k, id)| {
                    after.as_ref().is_none_or(|(km, um)| {
                        (k.as_str(), id.as_str()) > (km.as_str(), um.as_str())
                    })
                })
                .collect();
            all.sort();
            let page = &all[..all.len().min(1000)];
            let more = all.len() > page.len() || (s.same_uploads_page && !page.is_empty());
            let mut out = format!("<ListMultipartUploadsResult><IsTruncated>{more}</IsTruncated>");
            if let Some((k, id)) = page.last().filter(|_| more) {
                out.push_str(&format!(
                    "<NextKeyMarker>{k}</NextKeyMarker><NextUploadIdMarker>{id}</NextUploadIdMarker>"
                ));
            }
            for (k, id) in page {
                out.push_str(&format!(
                    "<Upload><Key>{k}</Key><UploadId>{id}</UploadId></Upload>"
                ));
            }
            out.push_str("</ListMultipartUploadsResult>");
            reply(200, &[], out)
        }
        ("GET", None) if has("versions") => {
            let prefix = get("prefix").unwrap_or_default();
            let mut out = String::from("<ListVersionsResult><IsTruncated>false</IsTruncated>");
            for (b, k, id, marker) in &s.versions {
                if *b == bucket && k.starts_with(&prefix) {
                    let tag = if *marker { "DeleteMarker" } else { "Version" };
                    out.push_str(&format!(
                        "<{tag}><Key>{k}</Key><VersionId>{id}</VersionId></{tag}>"
                    ));
                }
            }
            out.push_str("</ListVersionsResult>");
            reply(200, &[], out)
        }
        ("GET", None) => {
            let prefix = get("prefix").unwrap_or_default();
            let max: usize = get("max-keys").and_then(|m| m.parse().ok()).unwrap_or(1000);
            let after = get("continuation-token")
                .map(|t| t.trim_start_matches("ct:").to_string())
                .or_else(|| get("start-after"));
            let objects = s.buckets.entry(bucket).or_default();
            let keys: Vec<&String> = objects
                .keys()
                .filter(|k| k.starts_with(&prefix) && after.as_ref().is_none_or(|a| *k > a))
                .collect();
            let page = &keys[..keys.len().min(max)];
            let mut out = format!(
                "<ListBucketResult><Prefix>{prefix}</Prefix><KeyCount>{}</KeyCount>",
                page.len()
            );
            for k in page {
                let (d, e) = &objects[*k];
                out.push_str(&format!(
                    "<Contents><Key>{k}</Key><Size>{}</Size><ETag>{e}</ETag></Contents>",
                    d.len()
                ));
            }
            if keys.len() > page.len() {
                out.push_str(&format!("<IsTruncated>true</IsTruncated><NextContinuationToken>ct:{}</NextContinuationToken>", page.last().unwrap()));
            } else {
                out.push_str("<IsTruncated>false</IsTruncated>");
            }
            out.push_str("</ListBucketResult>");
            reply(200, &[], out)
        }
        ("GET" | "HEAD", Some(k)) => match s.buckets.get(&bucket).and_then(|o| o.get(&k)) {
            // `bytes=a-` and `bytes=a-b`: enough to resume a download
            Some((d, e)) if m == "GET" && header("range").is_some() => {
                let range = header("range").unwrap_or_default();
                let (a, b) = range
                    .strip_prefix("bytes=")
                    .and_then(|r| r.split_once('-'))
                    .unwrap_or(("0", ""));
                let first: usize = a.parse().unwrap_or(0);
                let last: usize = b
                    .parse()
                    .unwrap_or(usize::MAX)
                    .min(d.len().saturating_sub(1));
                if first >= d.len() || last < first {
                    return Ok(err(416, "InvalidRange"));
                }
                reply(
                    206,
                    &[
                        ("etag", e.clone()),
                        ("content-range", format!("bytes {first}-{last}/{}", d.len())),
                    ],
                    d[first..=last].to_vec(),
                )
            }
            Some((d, e)) => {
                let len = d.len().to_string();
                reply(
                    200,
                    &[("etag", e.clone()), ("content-length", len)],
                    if m == "HEAD" { Vec::new() } else { d.clone() },
                )
            }
            None if m == "HEAD" => reply(404, &[], ""),
            None => err(404, "NoSuchKey"),
        },
        ("DELETE", Some(_)) if has("uploadId") && s.no_abort => err(500, "InternalError"),
        ("DELETE", Some(k)) if s.undeletable.contains(&k) => err(403, "AccessDenied"),
        ("DELETE", Some(k)) if has("uploadId") => {
            s.uploads.remove(&get("uploadId").unwrap());
            let _ = k;
            reply(204, &[], "")
        }
        ("DELETE", Some(k)) => {
            match get("versionId") {
                Some(v) => s
                    .versions
                    .retain(|(b, key, id, _)| !(*b == bucket && *key == k && *id == v)),
                None => {
                    if let Some(o) = s.buckets.get_mut(&bucket) {
                        o.remove(&k);
                    }
                    s.version(&bucket, &k, true);
                }
            }
            reply(204, &[], "")
        }
        _ => err(501, "NotImplemented"),
    })
}

impl MiniS3 {
    pub async fn start(honor_conditions: bool) -> MiniS3 {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let state: Arc<Mutex<State>> = Arc::default();
        let st = state.clone();
        tokio::spawn(async move {
            loop {
                let (s, _) = listener.accept().await.unwrap();
                let st = st.clone();
                tokio::spawn(async move {
                    let svc = service_fn(move |r| serve(st.clone(), honor_conditions, r));
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(TokioIo::new(s), svc)
                        .await;
                });
            }
        });
        MiniS3 { url, state }
    }

    /// The requests it was sent whose line starts with `start`.
    pub fn sent(&self, start: &str) -> Vec<(String, String)> {
        self.state
            .lock()
            .log
            .iter()
            .filter(|(line, _)| line.starts_with(start))
            .cloned()
            .collect()
    }

    pub fn keys(&self, bucket: &str) -> Vec<String> {
        self.state
            .lock()
            .buckets
            .get(bucket)
            .map(|o| o.keys().cloned().collect())
            .unwrap_or_default()
    }
}
