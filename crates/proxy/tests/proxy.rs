//! The proxy end to end: an application signing with a dummy key, the proxy,
//! and an upstream that checks every SigV4 signature against the real secret.

use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::Arc;

use bytes::Bytes;
use chrono::{NaiveDateTime, TimeZone, Utc};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use parking_lot::Mutex;
use reqlog::RequestLog;
use s3raw::sigv4::{self, SignInput};
use s3raw::{Body, ClientConfig, Credentials, S3Client, S3Request, StaticProvider};
use sonde_proxy::{Policy, Proxy, ProxyConfig};
use tokio::net::TcpListener;

const REAL_KEY: &str = "AKIDREALKEY";

/// A header of the answer sonde recorded.
fn answer_header<'a>(r: &'a reqlog::Record, name: &str) -> Option<&'a str> {
    r.response_headers()
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case(name))
        .map(|h| h.value.as_ref())
}

/// Answered by a fault of sonde's, and marked so in the answer.
fn faulted(r: &reqlog::Record) -> bool {
    r.rare().injected.is_some() && answer_header(r, "x-sonde-fault").is_some()
}
const REAL_SECRET: &str = "real-secret-only-sonde-knows";

#[derive(Default)]
struct Upstream {
    objects: Mutex<HashMap<String, (Vec<u8>, Vec<(String, String)>)>>,
    calls: Mutex<Vec<String>>,
    /// The `Accept-Encoding` each request came with ("" for none).
    encodings: Mutex<Vec<String>>,
    /// A bucket in another region, as AWS has it: a request signed for any
    /// other is redirected with `x-amz-bucket-region`.
    elsewhere: Mutex<Option<(String, String)>>,
}

/// The region a request was signed for: its credential's scope.
fn signed_region(req: &http::request::Parts) -> String {
    let auth = req
        .headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    auth.split("Credential=")
        .nth(1)
        .and_then(|c| c.split('/').nth(2))
        .unwrap_or("")
        .to_string()
}

/// Verifies the request's SigV4 signature; `Err` says why it is wrong.
fn verify(req: &http::request::Parts, body_hash: &str) -> Result<(), String> {
    let auth = req
        .headers
        .get("authorization")
        .ok_or("no authorization")?
        .to_str()
        .unwrap();
    let field = |name: &str| {
        auth.split([',', ' '])
            .find_map(|p| p.trim().strip_prefix(name))
            .unwrap_or("")
            .to_string()
    };
    let credential = field("Credential=");
    let signed = field("SignedHeaders=");
    let signature = field("Signature=");
    let mut scope = credential.split('/');
    let key = scope.next().unwrap_or("");
    if key != REAL_KEY {
        return Err(format!("signed with key {key:?}"));
    }
    let _date = scope.next();
    let region = scope.next().unwrap_or("").to_string();
    let amz_date = req.headers["x-amz-date"].to_str().unwrap();
    let time =
        Utc.from_utc_datetime(&NaiveDateTime::parse_from_str(amz_date, "%Y%m%dT%H%M%SZ").unwrap());
    let headers: Vec<(String, String)> = signed
        .split(';')
        .map(|h| {
            (
                h.to_string(),
                req.headers
                    .get(h)
                    .map(|v| String::from_utf8(v.as_bytes().to_vec()).unwrap())
                    .unwrap_or_default(),
            )
        })
        .collect();
    let query = sonde_proxy::parse_query(req.uri.query());
    let payload = req.headers["x-amz-content-sha256"].to_str().unwrap();
    if payload != body_hash
        && payload != sigv4::UNSIGNED_PAYLOAD
        && payload != "STREAMING-UNSIGNED-PAYLOAD-TRAILER"
    {
        return Err(format!(
            "payload hash {payload} but the body hashes to {body_hash}"
        ));
    }
    let creds = Credentials::new(REAL_KEY, REAL_SECRET, None);
    let sig = sigv4::sign(
        &SignInput {
            method: req.method.as_str(),
            // as a store makes it: the path decoded, then encoded once
            canonical_uri: &sigv4::canonical_uri(req.uri.path()),
            query: &query,
            headers: &headers,
            payload_hash: payload,
            region: &region,
            service: "s3",
            time,
        },
        &creds,
    );
    if sig.signature == signature {
        Ok(())
    } else {
        Err(format!(
            "bad signature; canonical request:\n{}",
            sig.canonical_request
        ))
    }
}

async fn serve(
    up: Arc<Upstream>,
    req: Request<Incoming>,
) -> Result<Response<Full<Bytes>>, Infallible> {
    let (parts, body) = req.into_parts();
    let body = body.collect().await.unwrap().to_bytes();
    up.calls
        .lock()
        .push(format!("{} {}", parts.method, parts.uri));
    up.encodings.lock().push(
        parts
            .headers
            .get("accept-encoding")
            .map_or("", |v| v.to_str().unwrap())
            .to_string(),
    );
    if let Err(why) = verify(&parts, &sigv4::sha256_hex(&body)) {
        return Ok(Response::builder()
            .status(403)
            .header("x-amz-request-id", "UP403")
            .body(Full::new(Bytes::from(format!(
                "<Error><Code>SignatureDoesNotMatch</Code><Message>{why}</Message></Error>"
            ))))
            .unwrap());
    }
    let path = parts.uri.path().to_string();
    if let Some((bucket, region)) = up.elsewhere.lock().clone()
        && path.starts_with(&format!("/{bucket}"))
        && signed_region(&parts) != region
    {
        return Ok(Response::builder()
            .status(301)
            .header("x-amz-bucket-region", region)
            .body(Full::new(Bytes::from(
                "<Error><Code>PermanentRedirect</Code></Error>",
            )))
            .unwrap());
    }
    let resp = match parts.method.as_str() {
        "PUT" => {
            let mut checksums: Vec<(String, String)> = parts
                .headers
                .iter()
                .filter(|(k, _)| {
                    k.as_str().starts_with("x-amz-checksum-") || k.as_str() == "content-encoding"
                })
                .map(|(k, v)| (k.to_string(), v.to_str().unwrap().to_string()))
                .collect();
            // an unsigned aws-chunked body, read as S3 reads it: the payload,
            // and its trailing checksums as the object's
            let mut data = body.to_vec();
            if parts.headers["x-amz-content-sha256"] == "STREAMING-UNSIGNED-PAYLOAD-TRAILER" {
                let d = sonde_proxy::chunked::decode(&body).expect("aws-chunked");
                // (the decoded length, where the program said one)
                if let Some(said) = parts.headers.get("x-amz-decoded-content-length") {
                    let said: usize = said.to_str().unwrap().parse().unwrap();
                    assert_eq!(d.payload.len(), said, "the decoded length said");
                }
                // what S3 needs to read it as framing, not as the object
                let h = |k: &str| parts.headers.get(k).map_or("", |v| v.to_str().unwrap());
                assert!(h("content-encoding").contains("aws-chunked"), "{parts:?}");
                assert!(
                    h("x-amz-trailer").starts_with("x-amz-checksum-"),
                    "{parts:?}"
                );
                data = d.payload;
                checksums.retain(|(k, _)| k != "content-encoding");
                checksums.extend(d.trailers);
            }
            up.objects.lock().insert(path, (data, checksums));
            Response::builder().status(200).header("etag", "\"e\"")
        }
        // a listing of the bucket: every object's key
        "GET" if parts.uri.query().is_some_and(|q| q.contains("list-type=2")) => {
            let keys: String = up
                .objects
                .lock()
                .keys()
                .map(|k| format!("<Contents><Key>{k}</Key></Contents>"))
                .collect();
            return Ok(Response::builder()
                .status(200)
                .body(Full::new(Bytes::from(format!(
                    "<ListBucketResult>{keys}</ListBucketResult>"
                ))))
                .unwrap());
        }
        "GET" | "HEAD" => match up.objects.lock().get(&path) {
            Some((data, _)) => {
                return Ok(Response::builder()
                    .status(200)
                    .header("x-amz-request-id", "UPGET")
                    .body(Full::new(Bytes::from(data.clone())))
                    .unwrap());
            }
            None if parts.method == "HEAD" => Response::builder().status(204),
            None => Response::builder().status(404),
        },
        // a multipart upload started: its id
        "POST" if parts.uri.query().is_some_and(|q| q.starts_with("uploads")) => {
            return Ok(Response::builder()
                .status(200)
                .body(Full::new(Bytes::from(
                    "<InitiateMultipartUploadResult><Bucket>data</Bucket><Key>big</Key><UploadId>UP-1</UploadId></InitiateMultipartUploadResult>",
                )))
                .unwrap());
        }
        _ => Response::builder().status(204),
    };
    Ok(resp
        .header("x-amz-request-id", "UP200")
        .body(Full::new(Bytes::new()))
        .unwrap())
}

async fn upstream() -> (String, Arc<Upstream>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let up = Arc::new(Upstream::default());
    let state = up.clone();
    tokio::spawn(async move {
        loop {
            let (s, _) = listener.accept().await.unwrap();
            let state = state.clone();
            tokio::spawn(async move {
                let svc = service_fn(move |r| serve(state.clone(), r));
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(TokioIo::new(s), svc)
                    .await;
            });
        }
    });
    (format!("http://{addr}"), up)
}

fn client(endpoint: &str, key: &str, secret: &str, log: RequestLog) -> S3Client {
    let cfg = ClientConfig::new("target", endpoint, "eu-west-1").unwrap();
    S3Client::new(
        cfg,
        Arc::new(StaticProvider(Some(Credentials::new(key, secret, None)))),
        log,
    )
    .unwrap()
}

async fn setup(policy: Policy) -> (Proxy, S3Client, RequestLog, Arc<Upstream>) {
    let (url, up) = upstream().await;
    let log = RequestLog::default();
    let target = client(&url, REAL_KEY, REAL_SECRET, RequestLog::default());
    let proxy = Proxy::start(
        target,
        log.clone(),
        ProxyConfig {
            policy,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    // the application: another region, the keys sonde gives it
    let cfg = ClientConfig::new("app", &proxy.url(), "us-east-1").unwrap();
    let (key, secret) = proxy.client_keys();
    let app = S3Client::new(
        cfg,
        Arc::new(StaticProvider(Some(Credentials::new(key, secret, None)))),
        RequestLog::default(),
    )
    .unwrap();
    (proxy, app, log, up)
}

/// An `Authorization` (and its date) for a request sent by hand to the proxy.
fn signed(
    proxy: &Proxy,
    method: &str,
    path: &str,
    query: &[(String, String)],
    extra: &[(&str, &str)],
    payload: &str,
) -> (String, String) {
    let (key, secret) = proxy.client_keys();
    let now = Utc::now();
    let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
    let mut headers: Vec<(String, String)> = vec![
        ("host".into(), proxy.addr().to_string()),
        ("x-amz-date".into(), amz_date.clone()),
        ("x-amz-content-sha256".into(), payload.into()),
    ];
    headers.extend(extra.iter().map(|(k, v)| (k.to_string(), v.to_string())));
    let sig = sigv4::sign(
        &SignInput {
            method,
            canonical_uri: path,
            query,
            headers: &headers,
            payload_hash: payload,
            region: "us-east-1",
            service: "s3",
            time: now,
        },
        &Credentials::new(key, secret, None),
    );
    (amz_date, sig.authorization(key))
}

#[tokio::test]
async fn put_get_list_are_resigned_and_recorded() {
    let (_proxy, app, log, up) = setup(Policy::Allow).await;
    let put = S3Request::new("PutObject", http::Method::PUT)
        .bucket("data")
        .key("dir/a b+c.txt")
        .header("content-type", "text/plain")
        .body(Body::from("hello through sonde"));
    let r = app.send_raw(put).await.unwrap();
    assert_eq!(r.status, 200, "{}", r.text());

    let get = S3Request::new("GetObject", http::Method::GET)
        .bucket("data")
        .key("dir/a b+c.txt");
    let r = app.send_raw(get).await.unwrap();
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(&r.body[..], b"hello through sonde");

    let list = S3Request::new("ListObjectsV2", http::Method::GET)
        .bucket("data")
        .query("list-type", "2")
        .query("prefix", "dir/");
    let r = app.send_raw(list).await.unwrap();
    assert_eq!(r.status, 200, "{}", r.text());
    let keys = r.text().matches("<Key>").count();
    assert_eq!(keys, 1);

    // an answer with a length and no body is whole as it is
    let head = S3Request::new("HeadObject", http::Method::HEAD)
        .bucket("data")
        .key("dir/a b+c.txt");
    assert_eq!(app.send_raw(head).await.unwrap().status, 200);
    let mut records = log.list(&reqlog::Filter::default(), 100);
    let head = records.remove(0);
    assert_eq!(head.kind, "HeadObject");
    assert!(head.rare().transport_error.is_none(), "{head:?}");
    assert_eq!(head.response_bytes, Some(0));

    // a listing's record says how many keys it listed
    let listed = records.iter().find(|r| r.kind == "ListObjectsV2").unwrap();
    assert_eq!(
        listed.header(reqlog::KEYS_HEADER),
        Some(keys.to_string().as_str())
    );
    let ops: Vec<&str> = records.iter().rev().map(|r| r.kind.as_str()).collect();
    assert_eq!(ops, ["PutObject", "GetObject", "ListObjectsV2"]);
    let put = records.last().unwrap();
    assert_eq!(put.key.as_deref(), Some("dir/a b+c.txt"));
    assert_eq!(put.request_bytes, Some(19));
    assert_eq!(put.rare().endpoint, "target");
    // what the application sent is kept; its signature is masked
    let auth = put
        .request_headers()
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case("authorization"))
        .unwrap();
    assert!(!auth.value.contains("dummy"));
    assert!(up.calls.lock().len() == 4);
    // a body read to its end: logged with its first byte inside its whole time
    let get = records.iter().find(|r| r.kind == "GetObject").unwrap();
    let first = get.first_byte_ms.get().expect("first byte measured");
    assert!(first <= get.latency_ms, "{first} > {}", get.latency_ms);
    assert_eq!(get.response_bytes, Some(19));
}

/// A signed header's value is its bytes: UTF-8 text (as go-v2 and minio-go
/// send metadata) is signed and forwarded as sent; other bytes are refused.
#[tokio::test]
async fn a_signed_header_in_utf8_is_admitted_and_forwarded_as_sent() {
    let (proxy, app, log, up) = setup(Policy::Allow).await;
    let put = S3Request::new("PutObject", http::Method::PUT)
        .bucket("data")
        .key("k")
        .header("x-amz-meta-name", "café")
        .body(Body::from("x"));
    let r = app.send_raw(put).await.unwrap();
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(up.calls.lock().len(), 1);

    let (date, auth) = signed(&proxy, "GET", "/data/k", &[], &[], sigv4::UNSIGNED_PAYLOAD);
    let r = reqwest::Client::new()
        .get(format!("{}/data/k", proxy.url()))
        .header("x-amz-date", date)
        .header("x-amz-content-sha256", sigv4::UNSIGNED_PAYLOAD)
        .header("authorization", auth)
        .header(
            "x-other",
            http::HeaderValue::from_bytes(b"caf\xe9").unwrap(),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    assert!(r.text().await.unwrap().contains("not UTF-8"));
    assert_eq!(up.calls.lock().len(), 1);
    assert_eq!(log.list(&reqlog::Filter::default(), 10).len(), 2);
}

/// A bucket in another region than the endpoint's: the store's redirect
/// says which, the request with no body is sent again signed for it, and
/// the bucket's next requests (a write too) are signed for it from the start.
#[tokio::test]
async fn a_bucket_in_another_region_is_signed_for_its_region() {
    let (_proxy, app, log, up) = setup(Policy::Allow).await;
    up.objects
        .lock()
        .insert("/far/k".into(), (b"far away".to_vec(), Vec::new()));
    *up.elsewhere.lock() = Some(("far".into(), "ap-southeast-2".into()));
    let get = S3Request::new("GetObject", http::Method::GET)
        .bucket("far")
        .key("k");
    let r = app.send_raw(get).await.unwrap();
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(&r.body[..], b"far away");
    let put = S3Request::new("PutObject", http::Method::PUT)
        .bucket("far")
        .key("new")
        .body(Body::from("written"));
    let r = app.send_raw(put).await.unwrap();
    assert_eq!(r.status, 200, "{}", r.text());
    // one redirect, then the region the store said
    let calls = up.calls.lock().clone();
    assert_eq!(calls.len(), 3, "{calls:?}");
    let records = log.list(&reqlog::Filter::default(), 10);
    assert!(
        records
            .iter()
            .all(|r| r.rare().region.as_deref() == Some("ap-southeast-2")),
        "{:?}",
        records.iter().map(|r| &r.rare().region).collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn signed_aws_chunked_bodies_are_decoded() {
    let (proxy, _app, log, up) = setup(Policy::Allow).await;
    let sig = "0".repeat(64);
    let body = format!(
        "a;chunk-signature={sig}\r\n0123456789\r\n5;chunk-signature={sig}\r\nabcde\r\n0;chunk-signature={sig}\r\nx-amz-checksum-crc32:Ufg6kA==\r\nx-amz-trailer-signature:{sig}\r\n\r\n"
    );
    let (date, auth) = signed(
        &proxy,
        "PUT",
        "/data/chunked",
        &[],
        &[],
        "STREAMING-AWS4-HMAC-SHA256-PAYLOAD-TRAILER",
    );
    let resp = web()
        .put(format!("{}/data/chunked", proxy.url()))
        .header(
            "x-amz-content-sha256",
            "STREAMING-AWS4-HMAC-SHA256-PAYLOAD-TRAILER",
        )
        .header("x-amz-date", date)
        .header("content-encoding", "aws-chunked")
        .header("x-amz-decoded-content-length", "15")
        .header("x-amz-trailer", "x-amz-checksum-crc32")
        .header("authorization", auth)
        .body(body)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200, "{}", resp.text().await.unwrap());
    let (data, headers) = up.objects.lock().get("/data/chunked").cloned().unwrap();
    assert_eq!(data, b"0123456789abcde");
    assert!(headers.contains(&("x-amz-checksum-crc32".into(), "Ufg6kA==".into())));
    assert!(!headers.iter().any(|(k, _)| k == "content-encoding"));
    let r = &log.list(&reqlog::Filter::default(), 1)[0];
    assert_eq!(r.kind, "PutObject");
    assert_eq!(r.request_bytes, Some(15));
}

/// An unsigned aws-chunked upload (as newer SDKs send with a checksum)
/// goes on as sent, and its record counts the payload, not the framing.
#[tokio::test]
async fn an_unsigned_chunked_upload_counts_its_payload() {
    let (proxy, _app, log, up) = setup(Policy::Allow).await;
    let body = "f\r\n0123456789abcde\r\n0\r\nx-amz-checksum-crc32:Ufg6kA==\r\n\r\n";
    let sha = "STREAMING-UNSIGNED-PAYLOAD-TRAILER";
    let (date, auth) = signed(&proxy, "PUT", "/data/u", &[], &[], sha);
    let resp = web()
        .put(format!("{}/data/u", proxy.url()))
        .header("x-amz-content-sha256", sha)
        .header("x-amz-date", date)
        .header("content-encoding", "aws-chunked")
        .header("x-amz-decoded-content-length", "15")
        .header("x-amz-trailer", "x-amz-checksum-crc32")
        .header("authorization", auth)
        .body(body)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200, "{}", resp.text().await.unwrap());
    let (data, _) = up.objects.lock().get("/data/u").cloned().unwrap();
    assert_eq!(data, b"0123456789abcde");
    let r = &log.list(&reqlog::Filter::default(), 1)[0];
    assert_eq!(r.request_bytes, Some(15));
}

/// One that says no payload length (`x-amz-decoded-content-length`) but
/// has a `Content-Length` is held to its framing all the same, and its
/// record counts its payload (34.7 sent it as a plain body: its framing
/// unchecked, its record the framed length).
#[tokio::test]
async fn an_unsigned_chunked_upload_without_its_decoded_length_is_still_measured() {
    let (proxy, _app, log, up) = setup(Policy::Allow).await;
    let sha = "STREAMING-UNSIGNED-PAYLOAD-TRAILER";
    let send = |path: &'static str, body: &'static str| {
        let (date, auth) = signed(&proxy, "PUT", path, &[], &[], sha);
        web()
            .put(format!("{}{path}", proxy.url()))
            .header("x-amz-content-sha256", sha)
            .header("x-amz-date", date)
            .header("content-encoding", "aws-chunked")
            .header("x-amz-trailer", "x-amz-checksum-crc32")
            .header("content-length", body.len())
            .header("authorization", auth)
            .body(body)
            .send()
    };
    let body = "f\r\n0123456789abcde\r\n0\r\nx-amz-checksum-crc32:Ufg6kA==\r\n\r\n";
    let resp = send("/data/n", body).await.unwrap();
    assert_eq!(resp.status(), 200, "{}", resp.text().await.unwrap());
    let (data, _) = up.objects.lock().get("/data/n").cloned().unwrap();
    assert_eq!(data, b"0123456789abcde");
    let r = &log.list(&reqlog::Filter::default(), 1)[0];
    assert_eq!(r.request_bytes, Some(15));
    // framing that does not read: refused, the store given none of it whole
    let bad = "zz\r\n0123456789abcde\r\n0\r\n\r\n";
    let resp = send("/data/bad", bad).await.unwrap();
    assert_eq!(resp.status(), 400);
    assert!(resp.text().await.unwrap().contains("InvalidRequest"));
    assert!(!up.objects.lock().contains_key("/data/bad"));
}

/// The store is asked for an answer in no encoding, whatever the program
/// accepts: a gzip listing would hide its keys from sonde (it decodes
/// none). The program's own header stays on its record.
#[tokio::test]
async fn the_store_is_asked_for_an_uncompressed_answer() {
    let (proxy, _app, log, up) = setup(Policy::Allow).await;
    let query = vec![("list-type".to_string(), "2".to_string())];
    let (date, auth) = signed(
        &proxy,
        "GET",
        "/data",
        &query,
        &[("accept-encoding", "gzip, br")],
        sigv4::EMPTY_SHA256,
    );
    let resp = web()
        .get(format!("{}/data?list-type=2", proxy.url()))
        .header("x-amz-content-sha256", sigv4::EMPTY_SHA256)
        .header("x-amz-date", date)
        .header("accept-encoding", "gzip, br")
        .header("authorization", auth)
        .send()
        .await
        .unwrap();
    // signed again by sonde, its own header in it: the store took it
    assert_eq!(resp.status(), 200, "{}", resp.text().await.unwrap());
    assert_eq!(
        up.encodings.lock().last().map(String::as_str),
        Some("identity")
    );
    let r = &log.list(&reqlog::Filter::default(), 1)[0];
    assert!(
        r.request_headers()
            .iter()
            .any(|h| h.name.eq_ignore_ascii_case("accept-encoding")
                && h.value.as_ref() == "gzip, br"),
        "{:?}",
        r.request_headers()
    );
    // an object's own bytes are asked as the program asked them (a store
    // may decode one stored gzipped for a client that did not ask)
    let (date, auth) = signed(
        &proxy,
        "GET",
        "/data/k.txt",
        &[],
        &[("accept-encoding", "gzip")],
        sigv4::EMPTY_SHA256,
    );
    web()
        .get(format!("{}/data/k.txt", proxy.url()))
        .header("x-amz-content-sha256", sigv4::EMPTY_SHA256)
        .header("x-amz-date", date)
        .header("accept-encoding", "gzip")
        .header("authorization", auth)
        .send()
        .await
        .unwrap();
    assert_eq!(up.encodings.lock().last().map(String::as_str), Some("gzip"));
}

/// A large signed body goes on as it comes, in pieces of any size: without
/// a trailer as its payload, unsigned; with one, framed again with the
/// client's checksum. Neither is read whole first.
#[tokio::test]
async fn signed_aws_chunked_bodies_stream_with_and_without_a_trailer() {
    let (proxy, _app, log, up) = setup(Policy::Allow).await;
    let sig = "0".repeat(64);
    let payload: Vec<u8> = (0..(3 << 20) + 17).map(|i: u32| (i % 251) as u8).collect();
    for (key, trailer) in [
        ("plain", None),
        ("trailed", Some("x-amz-checksum-crc64nvme")),
    ] {
        let mut body = Vec::new();
        for c in payload.chunks(64 << 10) {
            body.extend(format!("{:x};chunk-signature={sig}\r\n", c.len()).as_bytes());
            body.extend(c);
            body.extend(b"\r\n");
        }
        body.extend(format!("0;chunk-signature={sig}\r\n").as_bytes());
        if let Some(t) = trailer {
            body.extend(
                format!("{t}:AAAAAAAAAAA=\r\nx-amz-trailer-signature:{sig}\r\n").as_bytes(),
            );
        }
        body.extend(b"\r\n");
        let sha = if trailer.is_some() {
            "STREAMING-AWS4-HMAC-SHA256-PAYLOAD-TRAILER"
        } else {
            "STREAMING-AWS4-HMAC-SHA256-PAYLOAD"
        };
        let path = format!("/data/{key}");
        let (date, auth) = signed(&proxy, "PUT", &path, &[], &[], sha);
        // sent in pieces of an odd size: chunk headers fall across them
        let pieces: Vec<Result<Bytes, std::io::Error>> = body
            .chunks(7919)
            .map(|c| Ok(Bytes::copy_from_slice(c)))
            .collect();
        let mut req = web()
            .put(format!("{}{path}", proxy.url()))
            .header("x-amz-content-sha256", sha)
            .header("x-amz-date", date)
            .header("content-encoding", "aws-chunked")
            .header("content-length", body.len())
            .header("x-amz-decoded-content-length", payload.len())
            .header("authorization", auth);
        if let Some(t) = trailer {
            req = req.header("x-amz-trailer", t);
        }
        let resp = req
            .body(reqwest::Body::wrap_stream(futures::stream::iter(pieces)))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 200, "{key}: {}", resp.text().await.unwrap());
        let (data, headers) = up.objects.lock().get(&path).cloned().unwrap();
        assert!(data == payload, "{key}: the payload, whole");
        assert_eq!(
            headers
                .iter()
                .any(|(k, v)| k == "x-amz-checksum-crc64nvme" && v == "AAAAAAAAAAA="),
            trailer.is_some(),
            "{key}: {headers:?}"
        );
        let r = &log.list(&reqlog::Filter::default(), 1)[0];
        assert_eq!(r.request_bytes, Some(payload.len() as u64), "{key}");
    }
}

#[tokio::test]
async fn presigned_urls_are_resigned() {
    let (proxy, app, _log, _up) = setup(Policy::Allow).await;
    let put = S3Request::new("PutObject", http::Method::PUT)
        .bucket("data")
        .key("p")
        .body(Body::from("x"));
    app.send(put).await.unwrap();
    let url = app.presign("GET", "data", "p", 60, &[]).await.unwrap();
    assert!(url.starts_with(&proxy.url()));
    let resp = web().get(&url).send().await.unwrap();
    assert_eq!(resp.status(), 200);
    assert_eq!(resp.text().await.unwrap(), "x");
}

#[tokio::test]
async fn no_delete_refuses_without_calling_upstream() {
    let (_proxy, app, log, up) = setup(Policy::NoDelete).await;
    let del = S3Request::new("DeleteObject", http::Method::DELETE)
        .bucket("data")
        .key("k");
    let r = app.send_raw(del).await.unwrap();
    assert_eq!(r.status, 403);
    assert!(r.text().contains("no-delete"));
    assert!(up.calls.lock().is_empty());
    let rec = &log.list(&reqlog::Filter::default(), 1)[0];
    assert_eq!(rec.kind, "DeleteObject");
    assert_eq!(rec.status, Some(403));
}

/// No-delete lets a program remove what it made in the same recording: an
/// upload it started, an object it wrote, a bucket it created. Not what it
/// did not make.
#[tokio::test]
async fn no_delete_lets_a_program_remove_what_it_made_and_nothing_else() {
    let (_proxy, app, _log, up) = setup(Policy::NoDelete).await;
    let send = |r: S3Request| {
        let app = app.clone();
        async move { app.send_raw(r.no_retry()).await.unwrap().status }
    };
    let abort = |id: &str| {
        S3Request::new("AbortMultipartUpload", http::Method::DELETE)
            .bucket("data")
            .key("big")
            .query("uploadId", id)
    };
    // another's upload, then its own
    assert_eq!(send(abort("UP-1")).await, 403, "not started here yet");
    let started = S3Request::new("CreateMultipartUpload", http::Method::POST)
        .bucket("data")
        .key("big")
        .query("uploads", "");
    let r = app.send_raw(started.no_retry()).await.unwrap();
    assert_eq!(r.status, 200);
    assert!(
        r.text().contains("<UploadId>UP-1</UploadId>"),
        "the answer goes on whole"
    );
    assert_eq!(send(abort("UP-2")).await, 403, "an upload it did not start");
    assert_eq!(send(abort("UP-1")).await, 204);
    // an object: refused until it writes it
    let delete = |k: &str| {
        S3Request::new("DeleteObject", http::Method::DELETE)
            .bucket("data")
            .key(k)
    };
    assert_eq!(send(delete("tmp/a")).await, 403);
    // made here: created if absent, or written where the store had said
    // nothing was
    let put = |k: &str| {
        S3Request::new("PutObject", http::Method::PUT)
            .bucket("data")
            .key(k)
            .body(s3raw::Body::from("x".to_string()))
    };
    assert_eq!(send(put("tmp/a").header("if-none-match", "*")).await, 200);
    let look = S3Request::new("GetObject", http::Method::GET)
        .bucket("data")
        .key("tmp/b");
    assert_eq!(send(look).await, 404);
    assert_eq!(send(put("tmp/b")).await, 200);
    assert_eq!(send(delete("tmp/a")).await, 204);
    // a version it did not write is not its own
    assert_eq!(send(delete("tmp/b").query("versionId", "v0")).await, 403);
    // a batch goes by each of its objects
    let batch = |keys: &[&str]| {
        let objects: String = keys
            .iter()
            .map(|k| format!("<Object><Key>{k}</Key></Object>"))
            .collect();
        S3Request::new("DeleteObjects", http::Method::POST)
            .bucket("data")
            .query("delete", "")
            .body(s3raw::Body::from(format!("<Delete>{objects}</Delete>")))
    };
    assert_eq!(send(batch(&["tmp/b", "theirs"])).await, 403);
    assert_eq!(send(batch(&["tmp/a", "tmp/b"])).await, 204);
    // a bucket: only one it created
    let drop_bucket = |b: &str| S3Request::new("DeleteBucket", http::Method::DELETE).bucket(b);
    assert_eq!(send(drop_bucket("scratch")).await, 403);
    let create = S3Request::new("CreateBucket", http::Method::PUT).bucket("scratch");
    assert!((200..300).contains(&send(create).await));
    assert_eq!(send(drop_bucket("scratch")).await, 204);
    let calls = up.calls.lock().clone();
    assert!(!calls.iter().any(|c| c.contains("UP-2")), "{calls:?}");
    assert!(!calls.iter().any(|c| c.contains("versionId")), "{calls:?}");
}

#[tokio::test]
async fn upstream_errors_keep_their_body() {
    let (url, _up) = upstream().await;
    let log = RequestLog::default();
    // sonde holds the wrong secret: the upstream refuses, the record says why
    let target = client(&url, REAL_KEY, "wrong", RequestLog::default());
    let proxy = Proxy::start(target, log.clone(), ProxyConfig::default())
        .await
        .unwrap();
    let (date, auth) = signed(&proxy, "GET", "/data/k", &[], &[], "UNSIGNED-PAYLOAD");
    let resp = web()
        .get(format!("{}/data/k", proxy.url()))
        .header("x-amz-date", date)
        .header("x-amz-content-sha256", "UNSIGNED-PAYLOAD")
        .header("authorization", auth)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 403);
    let rec = &log.list(&reqlog::Filter::default(), 1)[0];
    assert_eq!(rec.rare().request_id.as_deref(), Some("UP403"));
    assert!(
        rec.rare()
            .error_body
            .as_deref()
            .unwrap()
            .contains("SignatureDoesNotMatch")
    );
}

#[tokio::test]
async fn a_control_document_sent_chunked_is_kept_for_replay() {
    let (proxy, _app, log, _up) = setup(Policy::Allow).await;
    let doc = "<Delete><Object><Key>a</Key></Object></Delete>";
    // a body streamed without a length: plain chunked transfer
    let stream = futures::stream::iter([Ok::<_, std::io::Error>(Bytes::from(doc))]);
    let (date, auth) = signed(
        &proxy,
        "POST",
        "/data",
        &[("delete".into(), "".into())],
        &[],
        "UNSIGNED-PAYLOAD",
    );
    let resp = web()
        .post(format!("{}/data?delete", proxy.url()))
        .header("x-amz-content-sha256", "UNSIGNED-PAYLOAD")
        .header("x-amz-date", date)
        .header("authorization", auth)
        .body(reqwest::Body::wrap_stream(stream))
        .send()
        .await
        .unwrap();
    assert_ne!(resp.status(), 400, "{}", resp.text().await.unwrap());
    let r = &log.list(&reqlog::Filter::default(), 1)[0];
    assert_eq!(r.kind, "DeleteObjects");
    assert_eq!(r.rare().request_body.as_deref(), Some(doc));
}

#[tokio::test]
async fn only_the_program_given_the_keys_uses_the_credentials() {
    let (proxy, _app, log, up) = setup(Policy::Allow).await;
    let calls = || up.calls.lock().len();
    // not signed at all
    let r = web()
        .get(format!("{}/data/k", proxy.url()))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    // signed with a key of its own
    let cfg = ClientConfig::new("other", &proxy.url(), "us-east-1").unwrap();
    let other = S3Client::new(
        cfg,
        Arc::new(StaticProvider(Some(Credentials::new(
            "sonde",
            "sonde-proxy-local-secret",
            None,
        )))),
        RequestLog::default(),
    )
    .unwrap();
    let r = other
        .send_raw(
            S3Request::new("GetObject", http::Method::GET)
                .bucket("data")
                .key("k"),
        )
        .await
        .unwrap();
    assert_eq!(r.status, 403, "{}", r.text());
    // the right signature from a page that rebound its own name to 127.0.0.1
    let (date, auth) = signed(&proxy, "GET", "/data/k", &[], &[], "UNSIGNED-PAYLOAD");
    let r = web()
        .get(format!("{}/data/k", proxy.url()))
        .header("host", "evil.example")
        .header("x-amz-date", date)
        .header("x-amz-content-sha256", "UNSIGNED-PAYLOAD")
        .header("authorization", auth)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    assert_eq!(calls(), 0, "nothing reached the store");
    // each refusal is in the run, saying why
    let refused = log.list(&reqlog::Filter::default(), 10);
    assert_eq!(refused.len(), 3);
    assert!(refused.iter().all(|r| r.status == Some(403)));
    assert!(refused.iter().any(|r| {
        r.rare()
            .error_body
            .as_deref()
            .is_some_and(|b| b.contains("not this machine's"))
    }));
}

#[test]
fn a_sigv2_presigned_url_with_the_keys_is_admitted_and_one_without_is_not() {
    use base64::Engine;
    use hmac::{Hmac, KeyInit, Mac};
    let cfg = ProxyConfig::default();
    let sign = |secret: &str, resource: &str, expires: &str| {
        let mut mac = Hmac::<sha1::Sha1>::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(format!("GET\n\n\n{expires}\n{resource}").as_bytes());
        base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes())
    };
    let enc = |s: &str| {
        s.replace('+', "%2B")
            .replace('/', "%2F")
            .replace('=', "%3D")
    };
    // an hour from now: within the week a presigned URL may last
    let expires = (Utc::now().timestamp() + 3600).to_string();
    let request_until = |sig: &str, key: &str, host: &str, path: &str, expires: &str| {
        let uri = format!(
            "{path}?AWSAccessKeyId={key}&Signature={}&Expires={expires}",
            enc(sig)
        );
        let (parts, _) = Request::builder()
            .uri(uri)
            .header("host", host)
            .body(())
            .unwrap()
            .into_parts();
        sonde_proxy::admit(&cfg, &parts, host)
    };
    let request = |sig: &str, key: &str, host: &str, path: &str| {
        request_until(sig, key, host, path, &expires)
    };
    // path style, a key with an encoded space
    let good = sign(&cfg.client_secret, "/data/a%20b.txt", &expires);
    assert_eq!(
        request(&good, &cfg.client_key, "127.0.0.1:9000", "/data/a%20b.txt"),
        Ok(())
    );
    // virtual-hosted: the bucket is in the Host, and in what was signed
    let vh = sign(&cfg.client_secret, "/data/k", &expires);
    assert_eq!(
        request(&vh, &cfg.client_key, "data.localhost:9000", "/k"),
        Ok(())
    );
    // the right key with another secret, or another key
    let bad = sign("not-the-secret", "/data/a%20b.txt", &expires);
    assert!(request(&bad, &cfg.client_key, "127.0.0.1:9000", "/data/a%20b.txt").is_err());
    let other = request(
        &good,
        "AKIAOTHERKEY4567",
        "127.0.0.1:9000",
        "/data/a%20b.txt",
    );
    // the key named masked, as everywhere sonde says one
    let other = other.unwrap_err();
    assert!(
        other.contains("AKIA…67") && !other.contains("AKIAOTHERKEY4567"),
        "{other}"
    );
    // rightly signed, but good for years: refused, as SigV4 refuses past a week
    let forever = sign(&cfg.client_secret, "/data/k", "1900000000");
    let r = request_until(
        &forever,
        &cfg.client_key,
        "127.0.0.1:9000",
        "/data/k",
        "1900000000",
    );
    assert!(r.unwrap_err().contains("more than a week"));
}

#[test]
fn an_expired_presigned_url_or_a_stale_signature_is_refused() {
    let cfg = ProxyConfig::default();
    let creds = Credentials::new(&cfg.client_key, &cfg.client_secret, None);
    let host = "127.0.0.1:9000";
    let v4 = |at: chrono::DateTime<Utc>, expires: u64| {
        let (query, _) = sigv4::presign(
            "GET",
            "/data/k",
            host,
            &[],
            "us-east-1",
            "s3",
            at,
            expires,
            &creds,
        );
        let uri = format!("/data/k?{}", sigv4::canonical_query(&query));
        let (parts, _) = Request::builder()
            .uri(uri)
            .header("host", host)
            .body(())
            .unwrap()
            .into_parts();
        sonde_proxy::admit(&cfg, &parts, host)
    };
    assert_eq!(v4(Utc::now(), 60), Ok(()));
    // signed with another key: the key named masked
    let (query, _) = sigv4::presign(
        "GET",
        "/data/k",
        host,
        &[],
        "us-east-1",
        "s3",
        Utc::now(),
        60,
        &Credentials::new("AKIAOTHERKEY4567", &cfg.client_secret, None),
    );
    let (parts, _) = Request::builder()
        .uri(format!("/data/k?{}", sigv4::canonical_query(&query)))
        .header("host", host)
        .body(())
        .unwrap()
        .into_parts();
    let why = sonde_proxy::admit(&cfg, &parts, host).unwrap_err();
    assert!(
        why.contains("AKIA…67") && !why.contains("AKIAOTHERKEY4567"),
        "{why}"
    );
    // made a minute ago for ten seconds
    let old = v4(Utc::now() - chrono::Duration::seconds(60), 10);
    assert!(old.unwrap_err().contains("expired"));
    // a header signature an hour old
    let stale = Utc::now() - chrono::Duration::hours(1);
    let amz_date = stale.format("%Y%m%dT%H%M%SZ").to_string();
    let headers: Vec<(String, String)> = vec![
        ("host".into(), host.into()),
        ("x-amz-date".into(), amz_date.clone()),
        (
            "x-amz-content-sha256".into(),
            sigv4::UNSIGNED_PAYLOAD.into(),
        ),
    ];
    let sig = sigv4::sign(
        &SignInput {
            method: "GET",
            canonical_uri: "/data/k",
            query: &[],
            headers: &headers,
            payload_hash: sigv4::UNSIGNED_PAYLOAD,
            region: "us-east-1",
            service: "s3",
            time: stale,
        },
        &creds,
    );
    let (parts, _) = Request::builder()
        .uri("/data/k")
        .header("host", host)
        .header("x-amz-date", amz_date)
        .header("x-amz-content-sha256", sigv4::UNSIGNED_PAYLOAD)
        .header("authorization", sig.authorization(&cfg.client_key))
        .body(())
        .unwrap()
        .into_parts();
    assert!(
        sonde_proxy::admit(&cfg, &parts, host)
            .unwrap_err()
            .contains("15 minutes")
    );
    // SigV2: expired in 2020
    let (parts, _) = Request::builder()
        .uri(format!(
            "/data/k?AWSAccessKeyId={}&Signature=x&Expires=1577836801",
            cfg.client_key
        ))
        .header("host", host)
        .body(())
        .unwrap()
        .into_parts();
    assert!(
        sonde_proxy::admit(&cfg, &parts, host)
            .unwrap_err()
            .contains("expired")
    );
}

#[test]
fn every_way_of_writing_this_machine_is_this_machine() {
    let cfg = ProxyConfig::default();
    let host_refused = |host: &str| {
        let (parts, _) = Request::builder()
            .uri("/b/k")
            .header("host", host)
            .body(())
            .unwrap()
            .into_parts();
        sonde_proxy::admit(&cfg, &parts, host)
            .unwrap_err()
            .contains("not this machine")
    };
    for ok in [
        "localhost:9000",
        "localhost.:9000",
        "b.localhost:9000",
        "127.0.0.1:9000",
        "[::1]:9000",
        "[0:0:0:0:0:0:0:1]:9000",
    ] {
        assert!(!host_refused(ok), "{ok} was refused as another machine");
    }
    for other in ["evil.com", "evil.com:9000", "10.0.0.1:9000", "[::]:9000"] {
        assert!(host_refused(other), "{other} was taken");
    }
}

/// An upstream that answers every request with `pieces` bytes, one every
/// `gap`, after the headers.
async fn dripping(pieces: usize, gap: std::time::Duration) -> String {
    dripping_after(0, pieces, gap).await
}

/// [`dripping`], with the first `at_once` bytes sent with the headers.
async fn dripping_after(at_once: usize, pieces: usize, gap: std::time::Duration) -> String {
    answering_after(std::time::Duration::ZERO, at_once, pieces, gap).await
}

/// [`dripping_after`], with the headers sent `wait` after the request.
async fn answering_after(
    wait: std::time::Duration,
    at_once: usize,
    pieces: usize,
    gap: std::time::Duration,
) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut s, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let mut seen = Vec::new();
                let mut buf = [0u8; 1024];
                while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
                    match s.read(&mut buf).await {
                        Ok(n) if n > 0 => seen.extend_from_slice(&buf[..n]),
                        _ => return,
                    }
                }
                tokio::time::sleep(wait).await;
                let head = format!(
                    "HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n{}",
                    at_once + pieces,
                    "x".repeat(at_once)
                );
                let _ = s.write_all(head.as_bytes()).await;
                for _ in 0..pieces {
                    tokio::time::sleep(gap).await;
                    if s.write_all(b"x").await.is_err() {
                        return;
                    }
                }
            });
        }
    });
    format!("http://{addr}")
}

/// An upstream that answers every request with `answer`, then holds the
/// connection open without a word more.
async fn answering_raw(answer: Vec<u8>) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut s, _) = listener.accept().await.unwrap();
            let answer = answer.clone();
            tokio::spawn(async move {
                let mut seen = Vec::new();
                let mut buf = [0u8; 1024];
                while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
                    match s.read(&mut buf).await {
                        Ok(n) if n > 0 => seen.extend_from_slice(&buf[..n]),
                        _ => return,
                    }
                }
                let _ = s.write_all(&answer).await;
                tokio::time::sleep(std::time::Duration::from_secs(30)).await;
            });
        }
    });
    format!("http://{addr}")
}

/// A store's error body that stops part way is a transport error, never
/// an answer whose length is not its body's.
#[tokio::test]
async fn an_error_body_that_stops_part_way_is_a_transport_error() {
    use std::time::Duration;
    let url = answering_raw(
        b"HTTP/1.1 500 Internal Server Error\r\ncontent-length: 100\r\n\r\n<Error>".to_vec(),
    )
    .await;
    let (proxy, log) = proxy_with_timeout(&url, Duration::from_millis(300)).await;
    let resp = get_k(&proxy).send().await.unwrap();
    assert_eq!(resp.status(), 502);
    assert!(resp.text().await.unwrap().contains("SondeUpstreamError"));
    let r = &records(&log, 1).await[0];
    assert!(r.rare().transport_error.is_some(), "{r:?}");
}

/// A store that refuses the signature echoes the key id sonde signed with
/// (the endpoint's): the program is told the one it signs with instead
/// (41.0), and the record keeps it shortened, as ever.
#[tokio::test]
async fn a_signature_refused_tells_the_program_its_own_key_id_not_the_endpoints() {
    use std::time::Duration;
    let body = format!(
        "<Error><Code>SignatureDoesNotMatch</Code><AWSAccessKeyId>{REAL_KEY}</AWSAccessKeyId><StringToSign>AWS4-HMAC-SHA256\n20310206T000038Z\n20310206/eu-west-1/s3/aws4_request\nabc</StringToSign><CanonicalRequest>GET\n/data/k\nX-Amz-Credential={REAL_KEY}%2F20310206</CanonicalRequest></Error>"
    );
    let url = answering_raw(
        format!(
            "HTTP/1.1 403 Forbidden\r\ncontent-length: {}\r\n\r\n{body}",
            body.len()
        )
        .into_bytes(),
    )
    .await;
    let (proxy, log) = proxy_with_timeout(&url, Duration::from_secs(5)).await;
    let resp = get_k(&proxy).send().await.unwrap();
    assert_eq!(resp.status(), 403);
    let told = resp.text().await.unwrap();
    assert!(!told.contains(REAL_KEY), "{told}");
    let own = proxy.client_keys().0;
    assert!(
        told.contains(&format!("<AWSAccessKeyId>{own}</AWSAccessKeyId>")),
        "{told}"
    );
    assert!(
        told.contains("<Code>SignatureDoesNotMatch</Code>"),
        "{told}"
    );
    let r = &records(&log, 1).await[0];
    assert!(!r.rare().error_body.as_deref().unwrap().contains(REAL_KEY));
}

/// A long error body goes through whole; the record keeps its start.
#[tokio::test]
async fn a_long_error_body_goes_through_whole_and_its_start_is_kept() {
    use std::time::Duration;
    let long = "e".repeat(200 << 10);
    let mut answer =
        b"HTTP/1.1 500 Internal Server Error\r\ntransfer-encoding: chunked\r\n\r\n".to_vec();
    for c in long.as_bytes().chunks(8 << 10) {
        answer.extend(format!("{:x}\r\n", c.len()).as_bytes());
        answer.extend(c);
        answer.extend(b"\r\n");
    }
    answer.extend(b"0\r\n\r\n");
    let url = answering_raw(answer).await;
    let (proxy, log) = proxy_with_timeout(&url, Duration::from_secs(5)).await;
    let resp = get_k(&proxy).send().await.unwrap();
    assert_eq!(resp.status(), 500);
    assert_eq!(resp.text().await.unwrap(), long);
    let r = &records(&log, 1).await[0];
    let kept = r.rare().error_body.clone().unwrap();
    assert!(kept.len() <= reqlog::MAX_ERROR_BODY + 100, "{}", kept.len());
    assert_eq!(r.response_bytes, Some(200 << 10));
}

/// A proxy whose store client has `timeout`, and a GET of `/data/k` sent to it.
async fn get_with_timeout(
    upstream: &str,
    timeout: std::time::Duration,
) -> (Proxy, RequestLog, reqwest::Response) {
    let (proxy, log) = proxy_with_timeout(upstream, timeout).await;
    let resp = get_k(&proxy).send().await.unwrap();
    (proxy, log, resp)
}

/// A GET of `/data/k`, signed for `proxy`.
fn get_k(proxy: &Proxy) -> reqwest::RequestBuilder {
    let (date, auth) = signed(proxy, "GET", "/data/k", &[], &[], "UNSIGNED-PAYLOAD");
    web()
        .get(format!("{}/data/k", proxy.url()))
        .header("x-amz-date", date)
        .header("x-amz-content-sha256", "UNSIGNED-PAYLOAD")
        .header("authorization", auth)
}

/// A proxy whose store client has `timeout`.
async fn proxy_with_timeout(upstream: &str, timeout: std::time::Duration) -> (Proxy, RequestLog) {
    let mut cfg = ClientConfig::new("target", upstream, "eu-west-1").unwrap();
    cfg.timeout = timeout;
    let target = S3Client::new(
        cfg,
        Arc::new(StaticProvider(Some(Credentials::new(
            REAL_KEY,
            REAL_SECRET,
            None,
        )))),
        RequestLog::default(),
    )
    .unwrap();
    let log = RequestLog::default();
    let proxy = Proxy::start(target, log.clone(), ProxyConfig::default())
        .await
        .unwrap();
    (proxy, log)
}

/// The records `log` has once it has `n`, or after 2 s.
async fn records(log: &RequestLog, n: usize) -> Vec<reqlog::Record> {
    for _ in 0..40 {
        if log.snapshot().len() >= n {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    log.snapshot()
}

#[tokio::test]
async fn a_request_the_program_stops_waiting_for_is_still_recorded() {
    use std::time::Duration;
    // the store answers after 2 s; the program waits 300 ms
    let url = answering_after(Duration::from_secs(2), 1, 0, Duration::ZERO).await;
    let (proxy, log) = proxy_with_timeout(&url, Duration::from_secs(30)).await;
    let gone = get_k(&proxy)
        .timeout(Duration::from_millis(300))
        .send()
        .await;
    assert!(gone.is_err(), "it timed out");
    let records = records(&log, 1).await;
    assert_eq!(records.len(), 1, "the attempt is recorded");
    let r = &records[0];
    assert_eq!(r.status, None);
    assert_eq!(
        r.rare().transport_error.as_deref(),
        Some("the program stopped waiting for the store's answer")
    );
    assert!(
        r.latency_ms >= 250.0 && r.latency_ms < 2000.0,
        "{}",
        r.latency_ms
    );
}

#[tokio::test]
async fn a_body_the_program_stops_reading_is_recorded_as_far_as_it_went() {
    use std::time::Duration;
    // one byte with the headers, five more 200 ms apart; the program reads
    // the headers and goes
    let url = dripping_after(1, 5, Duration::from_millis(200)).await;
    let (_proxy, log, resp) = get_with_timeout(&url, Duration::from_secs(30)).await;
    assert_eq!(resp.status(), 200);
    drop(resp);
    let records = records(&log, 1).await;
    let r = records.first().expect("the request is recorded");
    assert_eq!(r.status, Some(200));
    // the bytes that went, not the length the store said
    let read = r.response_bytes.get().unwrap();
    assert!(read < 6, "{read}");
    // stopping early is the program's choice (a header, a range), no error
    assert_eq!(r.rare().transport_error, None);
}

#[tokio::test]
async fn a_body_that_takes_longer_than_the_timeout_but_keeps_moving_goes_through() {
    use std::time::Duration;
    // 8 pieces 100 ms apart: 800 ms in all, against a timeout of 400 ms
    let url = dripping(8, Duration::from_millis(100)).await;
    let (_proxy, _log, resp) = get_with_timeout(&url, Duration::from_millis(400)).await;
    assert_eq!(resp.status(), 200);
    assert_eq!(resp.bytes().await.unwrap().len(), 8);
}

#[tokio::test]
async fn a_body_that_stops_moving_is_cut_after_the_timeout() {
    use std::time::Duration;
    // one byte at once, the next never (in this test's time)
    let url = dripping_after(1, 2, Duration::from_secs(30)).await;
    let started = std::time::Instant::now();
    let (_proxy, log, resp) = get_with_timeout(&url, Duration::from_millis(300)).await;
    assert_eq!(resp.status(), 200);
    assert!(resp.bytes().await.is_err());
    assert!(started.elapsed() < Duration::from_secs(10));
    // the record is not a clean 200 of one byte: it says the body was cut, and where
    let mut records = log.snapshot();
    for _ in 0..40 {
        if !records.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        records = log.snapshot();
    }
    let r = records.first().expect("the request is recorded");
    assert_eq!((r.status, r.response_bytes.get()), (Some(200), Some(1)));
    let why = r
        .rare()
        .transport_error
        .as_deref()
        .expect("a cut body is an error");
    assert!(
        why.starts_with("the response body was cut after 1 byte: ")
            && why.contains("stopped moving for 0.3 s"),
        "{why}"
    );
}

#[tokio::test]
async fn an_upload_slower_than_the_timeout_but_still_moving_goes_through() {
    use std::time::Duration;
    let (url, up) = upstream().await;
    let mut cfg = ClientConfig::new("target", &url, "eu-west-1").unwrap();
    cfg.timeout = Duration::from_millis(400);
    let target = S3Client::new(
        cfg,
        Arc::new(StaticProvider(Some(Credentials::new(
            REAL_KEY,
            REAL_SECRET,
            None,
        )))),
        RequestLog::default(),
    )
    .unwrap();
    let proxy = Proxy::start(target, RequestLog::default(), ProxyConfig::default())
        .await
        .unwrap();
    let pieces = futures::stream::unfold(0, |i| async move {
        if i == 8 {
            return None;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        Some((Ok::<_, std::io::Error>(Bytes::from_static(b"x")), i + 1))
    });
    let (date, auth) = signed(&proxy, "PUT", "/data/slow", &[], &[], "UNSIGNED-PAYLOAD");
    let resp = web()
        .put(format!("{}/data/slow", proxy.url()))
        .header("x-amz-date", date)
        .header("x-amz-content-sha256", "UNSIGNED-PAYLOAD")
        .header("authorization", auth)
        .header("content-length", "8")
        .body(reqwest::Body::wrap_stream(pieces))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200, "{}", resp.text().await.unwrap());
    assert_eq!(up.objects.lock()["/data/slow"].0, b"xxxxxxxx");
}

/// A request written by hand: reqwest would tidy the path.
async fn raw(proxy: &Proxy, method: &str, path: &str) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let canonical = path.split('?').next().unwrap();
    let query = sonde_proxy::parse_query(path.split_once('?').map(|(_, q)| q));
    let (date, auth) = signed(proxy, method, canonical, &query, &[], "UNSIGNED-PAYLOAD");
    let mut s = tokio::net::TcpStream::connect(proxy.addr()).await.unwrap();
    let req = format!(
        "{method} {path} HTTP/1.1\r\nhost: {}\r\nx-amz-date: {date}\r\nx-amz-content-sha256: UNSIGNED-PAYLOAD\r\nauthorization: {auth}\r\nconnection: close\r\n\r\n",
        proxy.addr()
    );
    s.write_all(req.as_bytes()).await.unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).await.unwrap();
    out
}

#[tokio::test]
async fn a_path_with_an_empty_first_segment_is_refused_under_every_policy() {
    for policy in [Policy::Allow, Policy::NoDelete, Policy::ReadOnly] {
        let (proxy, _app, log, up) = setup(policy).await;
        for method in ["DELETE", "GET"] {
            let answer = raw(&proxy, method, "//data/k").await;
            assert!(answer.starts_with("HTTP/1.1 400"), "{policy:?}: {answer}");
        }
        assert!(up.calls.lock().is_empty(), "{policy:?}");
        assert_eq!(log.list(&reqlog::Filter::default(), 1)[0].status, Some(400));
    }
}

#[tokio::test]
async fn no_delete_refuses_a_delete_it_cannot_name() {
    let (proxy, _app, _log, up) = setup(Policy::NoDelete).await;
    // no bucket in the path: named Unknown, still a DELETE
    for (method, path) in [
        ("DELETE", "/"),
        ("POST", "/?delete"),
        ("PUT", "/?lifecycle"),
        ("POST", "/data?unheard-of"),
    ] {
        let answer = raw(&proxy, method, path).await;
        assert!(
            answer.starts_with("HTTP/1.1 403"),
            "{method} {path}: {answer}"
        );
        assert!(answer.contains("no-delete"), "{answer}");
    }
    assert!(up.calls.lock().is_empty());
}

#[tokio::test]
async fn a_request_in_flight_when_the_proxy_stops_is_still_recorded() {
    use std::time::Duration;
    // the body takes 600 ms; the proxy is told to stop as soon as it starts
    let url = dripping(6, Duration::from_millis(100)).await;
    let (mut proxy, log, resp) = get_with_timeout(&url, Duration::from_secs(30)).await;
    assert!(log.list(&reqlog::Filter::default(), 10).is_empty());
    let reading = tokio::spawn(async move { resp.bytes().await.map(|b| b.len()) });
    assert!(proxy.shutdown(Duration::from_secs(10)).await);
    let records = log.list(&reqlog::Filter::default(), 10);
    assert_eq!(records.len(), 1, "logged before shutdown returns");
    assert_eq!(records[0].response_bytes, Some(6));
    assert_eq!(reading.await.unwrap().unwrap(), 6);
    // and nothing new is taken
    assert!(web().get(proxy.url()).send().await.is_err());
}

async fn setup_faults(scenario: &str) -> (Proxy, S3Client, RequestLog, Arc<Upstream>) {
    setup_scenario(&sonde_proxy::fault::scenario(scenario).unwrap()).await
}

async fn setup_scenario(
    scenario: &sonde_proxy::fault::Scenario,
) -> (Proxy, S3Client, RequestLog, Arc<Upstream>) {
    let (url, up) = upstream().await;
    let log = RequestLog::default();
    let target = client(&url, REAL_KEY, REAL_SECRET, RequestLog::default());
    let faults = sonde_proxy::fault::Faults::new(scenario);
    let proxy = Proxy::start(
        target,
        log.clone(),
        ProxyConfig {
            faults: Some(Arc::new(faults)),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let cfg = ClientConfig::new("app", &proxy.url(), "us-east-1").unwrap();
    let (key, secret) = proxy.client_keys();
    let app = S3Client::new(
        cfg,
        Arc::new(StaticProvider(Some(Credentials::new(key, secret, None)))),
        RequestLog::default(),
    )
    .unwrap();
    (proxy, app, log, up)
}

fn put(key: &str) -> S3Request {
    S3Request::new("PutObject", http::Method::PUT)
        .bucket("data")
        .key(key)
        .body(Body::from("payload"))
        .no_retry()
}

#[tokio::test]
async fn a_request_held_past_the_programs_patience_is_kept_as_given_up() {
    let stall = sonde_proxy::fault::project_scenario(
        "stall",
        "delay 3s",
        &["GetObject".to_string()],
        "",
        Some(1),
    )
    .unwrap();
    let (proxy, _app, log, up) = setup_scenario(&stall).await;
    let mut cfg = ClientConfig::new("app", &proxy.url(), "us-east-1").unwrap();
    cfg.timeout = std::time::Duration::from_millis(300);
    let (key, secret) = proxy.client_keys();
    let impatient = S3Client::new(
        cfg,
        Arc::new(StaticProvider(Some(Credentials::new(key, secret, None)))),
        RequestLog::default(),
    )
    .unwrap();
    let get = || {
        S3Request::new("GetObject", http::Method::GET)
            .bucket("data")
            .key("k")
            .no_retry()
    };
    let started = std::time::Instant::now();
    assert!(impatient.send_raw(get()).await.is_err(), "it timed out");
    // its retry is let through at once
    let r = impatient.send_raw(get()).await.unwrap();
    assert!(r.status < 500, "{}", r.status);
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
    // the attempt it gave up on is kept, as given up, and never reached the
    // store
    let mut held = None;
    for _ in 0..50 {
        let recs = log.list(&reqlog::Filter::default(), 10);
        held = recs.into_iter().find(|r| r.rare().injected.is_some());
        if held.is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let held = held.expect("the given-up attempt is recorded");
    assert!(held.rare().transport_error.is_some(), "{held:?}");
    assert!(faulted(&held));
    assert!(
        held.response_headers()
            .iter()
            .any(|h| h.name == sonde_proxy::fault::GIVEN_UP_HEADER),
        "{held:?}"
    );
    assert_eq!(up.calls.lock().len(), 1, "only the retry reached the store");
}

#[tokio::test]
async fn a_fault_is_answered_without_the_store_and_the_retry_goes_through() {
    let (_proxy, app, log, up) = setup_faults("slowdown").await;
    let r = app.send_raw(put("k")).await.unwrap();
    assert_eq!(r.status, 503);
    assert!(r.text().contains("<Code>SlowDown</Code>"), "{}", r.text());
    // the wait a throttled store may ask for, said and recorded
    assert_eq!(r.header("x-amz-retry-after"), Some("500"));
    assert!(up.calls.lock().is_empty(), "the store never saw it");
    let r = app.send_raw(put("k")).await.unwrap();
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(up.calls.lock().len(), 1);
    let recs = log.list(&reqlog::Filter::default(), 10);
    let injected: Vec<_> = recs
        .iter()
        .filter(|r| r.rare().injected.is_some())
        .collect();
    assert_eq!(injected.len(), 1);
    assert_eq!(injected[0].status, Some(503));
    assert_eq!(injected[0].rare().injected.as_deref(), Some("slowdown"));
    assert_eq!(answer_header(injected[0], "x-amz-retry-after"), Some("500"));
}

#[tokio::test]
async fn a_lost_answer_is_a_write_the_store_made_and_the_program_was_not_told() {
    let (_proxy, app, log, up) = setup_faults("lost-answer").await;
    let r = app.send_raw(put("k")).await.unwrap();
    assert_eq!(r.status, 500);
    assert_eq!(up.calls.lock().len(), 1, "the store took the write");
    let rec = &log.list(&reqlog::Filter::default(), 1)[0];
    assert_eq!(rec.rare().injected.as_deref(), Some("lost-answer"));
    assert!(
        rec.response_headers()
            .iter()
            .any(|h| h.name == "x-sonde-store-status" && h.value == "200")
    );
    // reads are not writes: untouched
    let get = S3Request::new("GetObject", http::Method::GET)
        .bucket("data")
        .key("k")
        .no_retry();
    assert_eq!(app.send_raw(get).await.unwrap().status, 200);
}

/// S3 keeps `a/../g1` as a key of its own: the proxy sends it as written
/// (byte for byte, an encoded dot as it was encoded), never as `g1`, which
/// the HTTP client's URL library would make of it.
#[tokio::test]
async fn a_key_with_a_dot_segment_is_forwarded_as_sent_and_never_reaches_another_key() {
    let (proxy, _app, log, up) = setup(Policy::Allow).await;
    for (path, sent) in [
        ("/data/a/../g1", "/data/a/../g1"),
        ("/data/a/./g1", "/data/a/./g1"),
        ("/data/a/%2e%2e/g1", "/data/a/%2e%2e/g1"),
        ("/data/..", "/data/.."),
    ] {
        for method in ["PUT", "GET", "DELETE"] {
            let answer = raw(&proxy, method, path).await;
            assert!(
                !answer.starts_with("HTTP/1.1 4"),
                "{method} {path}: {answer}"
            );
            let calls = up.calls.lock().clone();
            assert_eq!(
                calls.last().unwrap(),
                &format!("{method} {sent}"),
                "{calls:?}"
            );
        }
    }
    // nothing reached another key
    let calls = up.calls.lock().clone();
    assert!(
        !calls
            .iter()
            .any(|c| c.ends_with(" /data/g1") || c.ends_with(" /data")),
        "{calls:?}"
    );
    let rec = &log.list(&reqlog::Filter::default(), 1)[0];
    assert_eq!(rec.key.as_deref(), Some(".."));
    assert!(
        !rec.response_headers()
            .iter()
            .any(|h| h.name == "x-sonde-proxy"),
        "not refused"
    );
    // a dot in a name is a name, and goes the usual way
    let answer = raw(&proxy, "GET", "/data/a/..b/.c").await;
    assert!(!answer.starts_with("HTTP/1.1 400"), "{answer}");
}

#[tokio::test]
async fn two_batches_of_deletes_each_meet_the_fault_and_each_has_its_retry() {
    let (_proxy, app, log, up) = setup_faults("slowdown").await;
    let batch = |keys: &[&str]| {
        let objects: String = keys
            .iter()
            .map(|k| format!("<Object><Key>{k}</Key></Object>"))
            .collect();
        S3Request::new("DeleteObjects", http::Method::POST)
            .bucket("data")
            .query("delete", "")
            .body(Body::from(format!("<Delete>{objects}</Delete>")))
            .no_retry()
    };
    let send = |keys: &'static [&'static str]| {
        let (app, req) = (app.clone(), batch(keys));
        async move { app.send_raw(req).await.unwrap().status }
    };
    assert_eq!(send(&["a", "b"]).await, 503);
    assert_eq!(
        send(&["c", "d"]).await,
        503,
        "the second batch is a request of its own, not the first one's retry"
    );
    assert!(up.calls.lock().is_empty());
    assert_eq!(send(&["c", "d"]).await, 204);
    assert_eq!(send(&["a", "b"]).await, 204);
    assert_eq!(up.calls.lock().len(), 2);
    // and the records are told apart as the faults told the requests apart
    let recs = log.list(&reqlog::Filter::default(), 10);
    let mut names: Vec<String> = recs.iter().map(sonde_proxy::fault::identity_of).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 2, "{names:?}");
    assert!(
        recs.iter().all(|r| r.rare().request_body.is_some()),
        "kept on a failed one too"
    );
    // both failed, both sent again
    assert_eq!(recs.iter().filter(|r| faulted(r)).count(), 2);
    assert_eq!(recs.iter().filter(|r| r.status == Some(204)).count(), 2);
}

#[tokio::test]
async fn a_lost_answer_on_a_large_read_is_not_held_to_be_thrown_away() {
    // 64 MiB dripped out: the proxy answers its 500 once the store answered,
    // having read 8 MiB of it at most
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let written = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let count = written.clone();
    tokio::spawn(async move {
        loop {
            let (mut s, _) = listener.accept().await.unwrap();
            let count = count.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 8192];
                if s.read(&mut buf).await.unwrap_or(0) == 0 {
                    return;
                }
                let total: u64 = 64 << 20;
                let head = format!("HTTP/1.1 200 OK\r\ncontent-length: {total}\r\n\r\n");
                if s.write_all(head.as_bytes()).await.is_err() {
                    return;
                }
                let piece = vec![7u8; 1 << 20];
                for _ in 0..64 {
                    if s.write_all(&piece).await.is_err() {
                        return;
                    }
                    count.fetch_add(1 << 20, std::sync::atomic::Ordering::SeqCst);
                }
            });
        }
    });
    let log = RequestLog::default();
    let target = client(
        &format!("http://{addr}"),
        REAL_KEY,
        REAL_SECRET,
        RequestLog::default(),
    );
    let all = sonde_proxy::fault::Scenario {
        name: "lose-all".into(),
        about: String::new(),
        rules: vec![sonde_proxy::fault::Rule {
            on: Vec::new(),
            prefix: String::new(),
            effect: sonde_proxy::fault::Effect::LostAnswer,
            times: 1,
            conditional: false,
            most: 0,
        }],
    };
    let proxy = Proxy::start(
        target,
        log.clone(),
        ProxyConfig {
            faults: Some(Arc::new(sonde_proxy::fault::Faults::new(&all))),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let cfg = ClientConfig::new("app", &proxy.url(), "us-east-1").unwrap();
    let (key, secret) = proxy.client_keys();
    let app = S3Client::new(
        cfg,
        Arc::new(StaticProvider(Some(Credentials::new(key, secret, None)))),
        RequestLog::default(),
    )
    .unwrap();
    let get = S3Request::new("GetObject", http::Method::GET)
        .bucket("data")
        .key("big")
        .no_retry();
    let r = app.send_raw(get).await.unwrap();
    assert_eq!(r.status, 500);
    let sent = written.load(std::sync::atomic::Ordering::SeqCst);
    assert!(
        sent < 40 << 20,
        "the store had sent {sent} bytes: the whole body was read"
    );
    let rec = &log.list(&reqlog::Filter::default(), 1)[0];
    assert_eq!(rec.rare().injected.as_deref(), Some("lose-all"));
}

#[tokio::test]
async fn a_dot_segment_in_the_buckets_place_is_refused_too() {
    let (proxy, _app, log, up) = setup(Policy::Allow).await;
    // the store would fold these: `/%2e%2e/data` is a listing of `data`
    for path in [
        "/%2e%2e/data",
        "/../data",
        "/./data/k",
        "/%2E/data/k",
        "/..",
    ] {
        let answer = raw(&proxy, "GET", path).await;
        assert!(answer.starts_with("HTTP/1.1 400"), "{path}: {answer}");
        assert!(answer.contains("its bucket is . or .."), "{answer}");
    }
    assert!(up.calls.lock().is_empty(), "{:?}", up.calls.lock());
    for rec in log.list(&reqlog::Filter::default(), 10) {
        assert_eq!(rec.status, Some(400));
        assert!(
            rec.response_headers()
                .iter()
                .any(|h| h.name == "x-sonde-proxy" && h.value == "refused")
        );
    }
    // a bucket named with a dot in it is a bucket
    let answer = raw(&proxy, "GET", "/.data/k").await;
    assert!(!answer.starts_with("HTTP/1.1 400"), "{answer}");
}

#[tokio::test]
async fn a_body_hash_the_program_sends_is_not_the_requests_name() {
    let (_proxy, app, log, up) = setup_faults("slowdown").await;
    let batch = |key: &str| {
        S3Request::new("DeleteObjects", http::Method::POST)
            .bucket("data")
            .query("delete", "")
            // every batch claims the same body
            .header(sonde_proxy::fault::BODY_HASH_HEADER, "same")
            .body(Body::from(format!(
                "<Delete><Object><Key>{key}</Key></Object></Delete>"
            )))
            .no_retry()
    };
    assert_eq!(app.send_raw(batch("a")).await.unwrap().status, 503);
    assert_eq!(
        app.send_raw(batch("b")).await.unwrap().status,
        503,
        "another batch, whatever it says of itself"
    );
    let recs = log.list(&reqlog::Filter::default(), 10);
    let names: std::collections::HashSet<String> =
        recs.iter().map(sonde_proxy::fault::identity_of).collect();
    assert_eq!(names.len(), 2, "{names:?}");
    for r in &recs {
        let kept: Vec<&str> = r
            .request_headers()
            .iter()
            .filter(|h| {
                h.name
                    .eq_ignore_ascii_case(sonde_proxy::fault::BODY_HASH_HEADER)
            })
            .map(|h| h.value.as_str())
            .collect();
        assert_eq!(kept.len(), 1, "sonde's own, and only it: {kept:?}");
        assert_ne!(kept[0], "same");
    }
    assert!(up.calls.lock().is_empty());
}

#[tokio::test]
async fn a_body_is_cut_half_way_once_and_the_record_says_where() {
    let (proxy, app, log, _up) = setup_faults("cut-body").await;
    // (writes are not this scenario's)
    let big = S3Request::new("PutObject", http::Method::PUT)
        .bucket("data")
        .key("big")
        .body(Body::from("x".repeat(1000)))
        .no_retry();
    assert_eq!(app.send_raw(big).await.unwrap().status, 200);
    let small = S3Request::new("PutObject", http::Method::PUT)
        .bucket("data")
        .key("small")
        .body(Body::from("tiny"))
        .no_retry();
    assert_eq!(app.send_raw(small).await.unwrap().status, 200);

    // the status and the whole length go out; the body stops at its half
    let answer = raw(&proxy, "GET", "/data/big").await;
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    assert!(
        head.to_ascii_lowercase().contains("content-length: 1000"),
        "{head}"
    );
    assert!(head.contains("x-sonde-fault: cut-body"), "{head}");
    assert_eq!(body.len(), 500);
    let rec = log
        .list(&reqlog::Filter::default(), 10)
        .into_iter()
        .find(|r| r.rare().injected.is_some())
        .expect("recorded as injected");
    assert_eq!(rec.status, Some(200));
    assert_eq!(rec.response_bytes, Some(500));
    assert_eq!(rec.rare().injected.as_deref(), Some("cut-body"));
    let header = |n: &str| {
        rec.response_headers()
            .iter()
            .find(|h| h.name == n)
            .map(|h| h.value.as_str())
    };
    assert_eq!(header("x-sonde-fault"), Some("cut-body"));
    assert_eq!(header(sonde_proxy::CUT_HEADER), Some("500"));
    assert_eq!(header("x-sonde-store-status"), Some("200"));
    assert_eq!(
        rec.rare().transport_error.as_deref(),
        Some("sonde cut the response body after 500 of 1000 bytes on purpose (scenario cut-body)")
    );
    assert!(faulted(&rec));

    // the next read of it is whole: the cut is met once
    let get = |key: &str| {
        S3Request::new("GetObject", http::Method::GET)
            .bucket("data")
            .key(key)
            .no_retry()
    };
    let again = app.send_raw(get("big")).await.unwrap();
    assert_eq!((again.status, again.body.len()), (200, 1000));
    // a body too small to cut goes through, and was no fault
    let r = app.send_raw(get("small")).await.unwrap();
    assert_eq!((r.status, r.text().as_str()), (200, "tiny"));
    // nor is an error: the 404 is the store's, and the key's first read is
    // still to come
    assert_eq!(app.send_raw(get("absent")).await.unwrap().status, 404);
    let injected = log
        .list(&reqlog::Filter::default(), 20)
        .iter()
        .filter(|r| r.rare().injected.is_some())
        .count();
    assert_eq!(injected, 1);
}

#[tokio::test]
async fn a_lost_race_is_a_412_to_a_write_the_store_never_saw() {
    let (_proxy, app, log, up) = setup_faults("lost-race").await;
    let log_key = |n: u32| format!("t/_delta_log/{n:020}.json");
    let create = |key: &str| put(key).header("if-none-match", "*");
    // no condition, no race
    assert_eq!(
        app.send_raw(put("t/part-1.parquet")).await.unwrap().status,
        200
    );
    // If-None-Match: * — the program is told it lost, and its write is in
    // no store: a retry that reads the log finds no commit of its own
    let r = app.send_raw(create(&log_key(1))).await.unwrap();
    assert_eq!(r.status, 412);
    assert!(
        r.text().contains("<Code>PreconditionFailed</Code>"),
        "{}",
        r.text()
    );
    assert_eq!(up.calls.lock().len(), 1, "the store never saw it");
    assert!(
        !up.objects
            .lock()
            .contains_key(&format!("/data/{}", log_key(1)))
    );
    // the same number is that commit's retry: not failed again, and the
    // log then goes on
    assert_eq!(app.send_raw(create(&log_key(1))).await.unwrap().status, 200);
    assert_eq!(app.send_raw(create(&log_key(2))).await.unwrap().status, 200);
    // If-Match: answered without the store
    let before = up.calls.lock().len();
    let swap = || put("pointer").header("if-match", "\"e\"");
    assert_eq!(app.send_raw(swap()).await.unwrap().status, 412);
    assert_eq!(up.calls.lock().len(), before, "the store never saw it");
    assert_eq!(app.send_raw(swap()).await.unwrap().status, 200);

    let recs = log.list(&reqlog::Filter::default(), 20);
    let lost: Vec<&reqlog::Record> = recs
        .iter()
        .filter(|r| r.rare().injected.is_some())
        .collect();
    assert_eq!(lost.len(), 2);
    for r in &lost {
        assert_eq!(r.status, Some(412));
        assert!(faulted(r));
    }
    for unsent in &lost {
        assert_eq!(answer_header(unsent, "x-sonde-store-status"), None);
    }
}

#[tokio::test]
async fn tls_and_plain_http_are_served_on_one_port() {
    let (url, up) = upstream().await;
    let dir = tempfile::tempdir().unwrap();
    let tls = sonde_proxy::tls::Tls::load_or_make(&dir.path().join("tls")).unwrap();
    let ca = std::fs::read(&tls.ca).unwrap();
    let log = RequestLog::default();
    let target = client(&url, REAL_KEY, REAL_SECRET, RequestLog::default());
    let proxy = Proxy::start(
        target,
        log.clone(),
        ProxyConfig {
            tls: Some(Arc::new(tls)),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert!(proxy.url().starts_with("https://127.0.0.1:"));
    assert!(proxy.plain_url().starts_with("http://127.0.0.1:"));
    let (set, _) = proxy.env();
    let var = |k: &str| set.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
    assert_eq!(var("AWS_ENDPOINT_URL"), Some(proxy.url()));
    assert!(var("AWS_CA_BUNDLE").is_some() && var("NODE_EXTRA_CA_CERTS").is_some());

    let trusting = s3raw::http_client()
        .tls_certs_merge([reqwest::Certificate::from_pem(&ca).unwrap()])
        .build()
        .unwrap();
    let plain = web();
    for (http, base) in [(&trusting, proxy.url()), (&plain, proxy.plain_url())] {
        let (date, auth) = signed(&proxy, "GET", "/data/k", &[], &[], "UNSIGNED-PAYLOAD");
        let resp = http
            .get(format!("{base}/data/k"))
            .header("x-amz-date", date)
            .header("x-amz-content-sha256", "UNSIGNED-PAYLOAD")
            .header("authorization", auth)
            .send()
            .await
            .unwrap();
        // forwarded and re-signed: the upstream has no such object
        assert_eq!(resp.status(), 404, "{base}");
    }
    assert_eq!(up.calls.lock().len(), 2);
    assert_eq!(log.list(&reqlog::Filter::default(), 10).len(), 2);
    // a client that does not trust the certificate is not answered
    assert!(
        web()
            .get(format!("{}/data/k", proxy.url()))
            .send()
            .await
            .is_err()
    );
    // --ca-file: sonde's own client trusts what it is given, beside the system's roots
    let key = var("AWS_ACCESS_KEY_ID").unwrap();
    let secret = var("AWS_SECRET_ACCESS_KEY").unwrap();
    let through = |ca_pem: Option<Vec<u8>>| {
        let mut cfg = ClientConfig::new("tls", &proxy.url(), "eu-west-1").unwrap();
        cfg.ca_pem = ca_pem;
        let creds = Credentials::new(&key, &secret, None);
        S3Client::new(
            cfg,
            Arc::new(StaticProvider(Some(creds))),
            RequestLog::default(),
        )
        .unwrap()
    };
    // (answered by the stand-in store, through the TLS endpoint)
    through(Some(ca.clone()))
        .head_object("data", "k", None)
        .await
        .unwrap();
    let e = through(None)
        .head_object("data", "k", None)
        .await
        .unwrap_err();
    assert_eq!(e.kind, s3raw::ErrorKind::Transport, "{e}");
}

#[tokio::test]
async fn s3_express_is_refused_with_its_reason() {
    let (proxy, _app, log, up) = setup(Policy::Allow).await;
    let bucket = "/logs--usw2-az1--x-s3";
    let q = vec![("session".to_string(), String::new())];
    let (date, auth) = signed(&proxy, "GET", bucket, &q, &[], "UNSIGNED-PAYLOAD");
    let resp = web()
        .get(format!("{}{bucket}?session", proxy.url()))
        .header("x-amz-date", date)
        .header("x-amz-content-sha256", "UNSIGNED-PAYLOAD")
        .header("authorization", auth)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 501);
    assert!(resp.text().await.unwrap().contains("S3 Express One Zone"));
    let r = &log.list(&reqlog::Filter::default(), 1)[0];
    assert_eq!(r.kind, "CreateSession");
    assert!(up.calls.lock().is_empty());
    assert!(sonde_proxy::is_directory_bucket("logs--usw2-az1--x-s3"));
    assert!(!sonde_proxy::is_directory_bucket("logs--x-s3"));
    assert!(!sonde_proxy::is_directory_bucket("plain-bucket"));
}

/// A client as sonde's are made (ring, the system's verifier).
fn web() -> reqwest::Client {
    s3raw::http_client().build().expect("an HTTP client")
}

/// 34.7.0's review: a store's own `x-sonde-*` (another sonde in front of
/// it) went into the record and to the program as this sonde's words.
#[tokio::test]
async fn a_stores_own_sonde_headers_are_not_taken_for_this_sondes() {
    use std::time::Duration;
    let url = answering_raw(
        b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nx-sonde-fault: slowdown\r\nX-Sonde-Conn: new\r\nx-amz-request-id: R1\r\n\r\nok"
            .to_vec(),
    )
    .await;
    let (proxy, log) = proxy_with_timeout(&url, Duration::from_secs(5)).await;
    let resp = get_k(&proxy).send().await.unwrap();
    assert_eq!(resp.status(), 200);
    assert!(resp.headers().get("x-sonde-fault").is_none());
    assert!(resp.headers().get("x-amz-request-id").is_some());
    assert_eq!(resp.text().await.unwrap(), "ok");
    let r = &records(&log, 1).await[0];
    let sondes: Vec<(String, String)> = r
        .response_headers()
        .iter()
        .filter(|h| h.name.to_ascii_lowercase().starts_with("x-sonde-"))
        .map(|h| (h.name.to_ascii_lowercase(), h.value.to_string()))
        .collect();
    // its own mark of the connection's first request, once, and no fault
    assert_eq!(
        sondes,
        [(reqlog::CONN_HEADER.into(), reqlog::CONN_NEW.into())]
    );
}
