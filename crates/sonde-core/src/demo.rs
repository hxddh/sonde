//! A small S3 server inside the process, for demos, UI tests and the
//! performance runs: two buckets — `demo` (folders, versions, delete
//! markers, incomplete uploads) and `demo-large` (100 000 synthetic keys,
//! generated on the fly). Requests are not authenticated; it listens on
//! 127.0.0.1 only.
//!
//! It answers as S3 does for all that the compatibility probes check
//! (conditional reads, writes, copies and deletes; checksums and
//! Content-MD5; SSE-C; versions and Object Lock; multipart's rules; errors,
//! listings, request times), held to it by the probes' own test
//! (`crates/probes/tests/demo.rs`); docs/probes.md says where it differs.
//! Signatures are not checked. An answer leaves in one write on a socket
//! without Nagle's delay: head and body sent apart on a kept connection
//! waited 40 ms for the client's delayed ACK, every time.
//!
//! The tour's job (its user agent, [`crate::tour::USER_AGENT`]) is answered
//! as a nearby region would: 20 ms for a HEAD or a LIST, 40 ms for an
//! object's GET or PUT. Its run then reads the same each time it is played,
//! not the machine's load at the time.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use parking_lot::Mutex;
use s3raw::checksum::Algorithm;
use s3raw::sigv4;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

pub const LARGE_KEYS: usize = 100_000;

#[derive(Clone)]
struct Version {
    id: String,
    data: Option<Vec<u8>>, // None: delete marker
    time: DateTime<Utc>,
    class: &'static str,
    /// What S3 answers as its ETag: the MD5 of the bytes, or of a multipart
    /// upload's parts' MD5s with `-N`.
    etag: String,
    meta: Meta,
}

impl Version {
    fn object(id: &str, data: Vec<u8>, time: DateTime<Utc>, class: &'static str) -> Version {
        Version {
            id: id.into(),
            etag: etag(&data),
            data: Some(data),
            time,
            class,
            meta: Meta::default(),
        }
    }
    fn marker(id: &str, time: DateTime<Utc>) -> Version {
        Version {
            id: id.into(),
            data: None,
            time,
            class: "STANDARD",
            etag: String::new(),
            meta: Meta::default(),
        }
    }
}

/// What a write said of its object, given back as S3 gives it.
#[derive(Clone, Default)]
struct Meta {
    content_type: Option<String>,
    /// `x-amz-meta-*`, and how it is to be served ([`SERVED`]), as sent.
    user: Vec<(String, String)>,
    /// Its tags (`x-amz-tagging`, `PUT ?tagging`), in the order sent.
    tags: Vec<(String, String)>,
    /// The checksum stored: its algorithm, its value (`-N` for a
    /// composite) and its type.
    checksum: Option<(Algorithm, String, &'static str)>,
    /// SSE-C: the MD5 of the customer's key, which every read must bring.
    sse_c: Option<String>,
    /// Object Lock retention: its mode and until when.
    retention: Option<(String, DateTime<Utc>)>,
}

#[derive(Clone)]
struct Upload {
    key: String,
    id: String,
    initiated: DateTime<Utc>,
    parts: Vec<(u32, u64)>,
    /// The checksum its parts carry, and the type the object will have.
    checksum: Option<(Algorithm, &'static str)>,
    meta: Meta,
}

/// A part uploaded to this server.
#[derive(Clone)]
struct Part {
    data: Vec<u8>,
    etag: String,
    checksum: Option<String>,
}

#[derive(Clone, Default)]
struct Bucket {
    /// `Enabled`, `Suspended`, or never set.
    versioning: Option<&'static str>,
    /// Made with Object Lock: versions under retention are kept.
    lock: bool,
    objects: BTreeMap<String, Vec<Version>>, // newest last
    uploads: Vec<Upload>,
    /// The parts uploaded to this server: (upload id, part number).
    staged: BTreeMap<(String, u32), Part>,
    /// Uploads completed here: (upload id, key) → the answer given. A retried
    /// CompleteMultipartUpload gets it again, as S3 and moto answer.
    completed: BTreeMap<(String, String), String>,
    lifecycle: Option<String>,
    /// Its default storage class (`?default-storage-class`), once set.
    default_class: Option<String>,
    synthetic: usize,
    created: Option<DateTime<Utc>>,
}

#[derive(Clone, Default)]
struct State {
    buckets: BTreeMap<String, Bucket>,
    seq: u64,
}

/// What a bucket's listing (ListObjects, V2) is asked with.
const LISTING: &[&str] = &[
    "list-type",
    "prefix",
    "delimiter",
    "max-keys",
    "marker",
    "continuation-token",
    "start-after",
    "encoding-type",
    "fetch-owner",
    "x-id",
];

fn synthetic_key(i: usize) -> String {
    format!(
        "logs/2026/{:02}/{:02}/events-{i:06}.json.gz",
        // keys sort as their index does: continuation tokens are positions
        1 + i / 10_000,
        1 + (i % 10_000) / 400
    )
}

/// An XML text's entities resolved: what an ETag in a document says.
fn unescape(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn esc(s: &str) -> String {
    s3raw::xml::escape(s)
}

fn enc(s: &str, url: bool) -> String {
    if url {
        s3raw::sigv4::uri_encode(s, true)
    } else {
        esc(s)
    }
}

/// A time as S3 says it: to the second, whatever its form says (a program
/// that goes on from the newest it saw meets here what it would there).
fn ts(t: DateTime<Utc>) -> String {
    t.format("%Y-%m-%dT%H:%M:%S.000Z").to_string()
}

/// S3's ETag of a single write: the MD5 of its bytes.
fn etag(data: &[u8]) -> String {
    format!("\"{}\"", hex::encode(Algorithm::Md5.raw(data)))
}

impl State {
    fn seeded() -> State {
        let now = sonde_fmt::clock::now();
        let mut s = State::default();
        let mut demo = Bucket {
            versioning: Some("Enabled"),
            created: Some(now - Duration::days(400)),
            ..Default::default()
        };
        let put = |b: &mut Bucket,
                   key: &str,
                   size: usize,
                   days_ago: i64,
                   class: &'static str,
                   id: &str| {
            b.objects
                .entry(key.into())
                .or_default()
                .push(Version::object(
                    id,
                    vec![b'x'; size],
                    now - Duration::days(days_ago),
                    class,
                ));
        };
        for (i, k) in [
            "reports/2026-q1.csv",
            "reports/2026-q2.csv",
            "reports/2026-q3.csv",
        ]
        .iter()
        .enumerate()
        {
            put(
                &mut demo,
                k,
                2048 * (i + 1),
                30 - i as i64 * 10,
                "STANDARD",
                &format!("v{i}a"),
            );
        }
        put(
            &mut demo,
            "images/logo.png",
            48_000,
            200,
            "STANDARD_IA",
            "img1",
        );
        put(
            &mut demo,
            "images/banner.jpg",
            512_000,
            100,
            "STANDARD",
            "img2",
        );
        put(
            &mut demo,
            "backups/db-2026-10-01.tar.zst",
            3 * 1024 * 1024,
            36,
            "GLACIER",
            "bk1",
        );
        put(&mut demo, "README.md", 900, 300, "STANDARD", "rd1");
        // a key with history: three versions, then deleted
        for (i, d) in [90, 60, 20].iter().enumerate() {
            put(
                &mut demo,
                "config/app.yaml",
                300 + i * 40,
                *d,
                "STANDARD",
                &format!("cfg{i}"),
            );
        }
        demo.objects
            .get_mut("config/app.yaml")
            .unwrap()
            .push(Version::marker("cfg-dm", now - Duration::days(5)));
        demo.uploads.push(Upload {
            key: "backups/db-2026-08-12.tar.zst".into(),
            id: "upload-old-1".into(),
            initiated: now - Duration::days(86),
            parts: vec![
                (1, 64 * 1024 * 1024),
                (2, 64 * 1024 * 1024),
                (3, 12 * 1024 * 1024),
            ],
            checksum: None,
            meta: Meta::default(),
        });
        demo.uploads.push(Upload {
            key: "videos/raw-0042.mov".into(),
            id: "upload-old-2".into(),
            initiated: now - Duration::days(21),
            parts: vec![(1, 16 * 1024 * 1024)],
            checksum: None,
            meta: Meta::default(),
        });
        demo.uploads.push(Upload {
            key: "videos/raw-0043.mov".into(),
            id: "upload-new".into(),
            initiated: now - Duration::hours(3),
            parts: vec![(1, 8 * 1024 * 1024), (2, 8 * 1024 * 1024)],
            checksum: None,
            meta: Meta::default(),
        });
        s.buckets.insert("demo".into(), demo);
        s.buckets.insert(
            "demo-large".into(),
            Bucket {
                synthetic: LARGE_KEYS,
                created: Some(now - Duration::days(10)),
                ..Default::default()
            },
        );
        s
    }

    fn next(&mut self) -> String {
        self.seq += 1;
        format!("{:032x}", self.seq.wrapping_mul(0x9E37_79B9_7F4A_7C15))
    }
}

/// A running demo server.
pub struct DemoServer {
    pub addr: SocketAddr,
    state: Arc<Mutex<State>>,
    _task: tokio::task::JoinHandle<()>,
}

/// All a store of this kind holds, to be put back ([`DemoServer::restore`]).
#[derive(Clone)]
pub struct Snapshot(State);

impl Snapshot {
    /// As the store was before `since`, as far as it still knows: `keys`
    /// (bucket, key) without the versions written from then on, and no
    /// upload begun since.
    pub fn before<'a>(
        mut self,
        since: DateTime<Utc>,
        keys: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Snapshot {
        for (bucket, key) in keys {
            let Some(b) = self.0.buckets.get_mut(bucket) else {
                continue;
            };
            if let Some(versions) = b.objects.get_mut(key) {
                versions.retain(|v| v.time < since);
                if versions.is_empty() {
                    b.objects.remove(key);
                }
            }
        }
        for b in self.0.buckets.values_mut() {
            b.uploads.retain(|u| u.initiated < since);
        }
        self
    }
}

impl DemoServer {
    pub fn snapshot(&self) -> Snapshot {
        Snapshot(self.state.lock().clone())
    }

    pub fn restore(&self, s: &Snapshot) {
        *self.state.lock() = s.0.clone();
    }

    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }
}

impl Drop for DemoServer {
    fn drop(&mut self) {
        self._task.abort();
    }
}

/// Starts the server on an ephemeral port of 127.0.0.1.
pub async fn start() -> std::io::Result<DemoServer> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let state = Arc::new(Mutex::new(State::seeded()));
    let kept = state.clone();
    let task = tokio::spawn(async move {
        const MAX_HEAD: usize = 64 << 10;
        const MAX_BODY: usize = 64 << 20;
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                continue;
            };
            let state = state.clone();
            // an answer goes when it is written, not when the last one is ACKed
            let _ = sock.set_nodelay(true);
            tokio::spawn(async move {
                let mut buf = Vec::with_capacity(8192);
                loop {
                    // read one request (headers, then Content-Length bytes)
                    let head_end = loop {
                        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            break Some(i);
                        }
                        if buf.len() > MAX_HEAD {
                            break None;
                        }
                        let mut chunk = [0u8; 8192];
                        match sock.read(&mut chunk).await {
                            Ok(0) | Err(_) => break None,
                            Ok(n) => buf.extend_from_slice(&chunk[..n]),
                        }
                    };
                    let Some(head_end) = head_end else { return };
                    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
                    let mut lines = head.split("\r\n");
                    let request_line = lines.next().unwrap_or_default().to_string();
                    let mut headers: Vec<(String, String)> = lines
                        .filter_map(|l| {
                            l.split_once(':')
                                .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
                        })
                        .collect();
                    let len: usize = headers
                        .iter()
                        .find(|(k, _)| k == "content-length")
                        .and_then(|(_, v)| v.parse().ok())
                        .unwrap_or(0);
                    if len > MAX_BODY {
                        // as S3 answers a body past its limit: said, then
                        // the connection closed
                        too_large(&mut sock, &buf[head_end + 4..], len).await;
                        return;
                    }
                    let Some(total) = head_end.checked_add(4).and_then(|n| n.checked_add(len))
                    else {
                        return;
                    };
                    while buf.len() < total {
                        let mut chunk = [0u8; 65536];
                        match sock.read(&mut chunk).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => buf.extend_from_slice(&chunk[..n]),
                        }
                    }
                    let mut body = buf[head_end + 4..total].to_vec();
                    let refused = authentic(&request_line, &headers, &body);
                    if headers
                        .iter()
                        .any(|(k, v)| k == "x-amz-content-sha256" && v.starts_with("STREAMING-"))
                    {
                        let (payload, trailer) = unchunk(&body);
                        body = payload;
                        headers.extend(trailer);
                    }
                    buf.drain(..total);
                    let read = tokio::time::Instant::now();
                    let (status, extra, payload) =
                        refused.unwrap_or_else(|| handle(&state, &request_line, &headers, body));
                    if let Some(t) = tour_time(&request_line, &headers) {
                        until(read + t).await;
                    }
                    let rid = format!("DEMO{:012X}", rand_id());
                    let mut resp = format!(
                        "HTTP/1.1 {status} {}\r\nx-amz-request-id: {rid}\r\nx-amz-id-2: demo/{rid}\r\nserver: sonde-demo\r\ncontent-length: {}\r\n",
                        reason(status),
                        payload.len()
                    );
                    for (k, v) in extra {
                        resp.push_str(&format!("{k}: {v}\r\n"));
                    }
                    resp.push_str("\r\n");
                    // head and body in one write: one segment for a small answer
                    let mut out = resp.into_bytes();
                    if !request_line.starts_with("HEAD ") {
                        out.extend_from_slice(&payload);
                    }
                    if sock.write_all(&out).await.is_err() {
                        return;
                    }
                }
            });
        }
    });
    Ok(DemoServer {
        addr,
        state: kept,
        _task: task,
    })
}

/// A request whose body is past the limit: S3's `EntityTooLarge` (400), and the
/// connection closed once what was sent of the body is read (a second at
/// most between reads): closed with it unread, the answer may be lost.
async fn too_large(sock: &mut tokio::net::TcpStream, read: &[u8], len: usize) {
    let (_, _, payload) = err(
        400,
        "EntityTooLarge",
        "Your proposed upload exceeds the maximum allowed size",
    );
    let rid = format!("DEMO{:012X}", rand_id());
    let head = format!(
        "HTTP/1.1 400 {}\r\nx-amz-request-id: {rid}\r\nx-amz-id-2: demo/{rid}\r\nserver: sonde-demo\r\ncontent-type: application/xml\r\nconnection: close\r\ncontent-length: {}\r\n\r\n",
        reason(400),
        payload.len()
    );
    let mut out = head.into_bytes();
    out.extend_from_slice(&payload);
    if sock.write_all(&out).await.is_err() {
        return;
    }
    let _ = sock.shutdown().await;
    let mut left = len.saturating_sub(read.len());
    let mut chunk = vec![0u8; 65536];
    while left > 0 {
        match tokio::time::timeout(std::time::Duration::from_secs(1), sock.read(&mut chunk)).await {
            Ok(Ok(n)) if n > 0 => left = left.saturating_sub(n),
            _ => break,
        }
    }
}

/// The tour's job's wait for a HEAD or a LIST, and for an object's GET or PUT.
pub(crate) const BRIEF: std::time::Duration = std::time::Duration::from_millis(20);
pub(crate) const LONG: std::time::Duration = std::time::Duration::from_millis(40);

/// How long the tour's job waits for this answer (None: any other caller).
fn tour_time(line: &str, headers: &[(String, String)]) -> Option<std::time::Duration> {
    let tour = headers
        .iter()
        .any(|(k, v)| k == "user-agent" && v == crate::tour::USER_AGENT);
    if !tour {
        return None;
    }
    let mut parts = line.split(' ');
    let method = parts.next().unwrap_or_default();
    let path = parts.next().unwrap_or_default();
    let path = path.split('?').next().unwrap_or_default();
    // "/bucket/key": an object's GET or PUT carries its bytes
    let object = path
        .trim_start_matches('/')
        .split_once('/')
        .is_some_and(|(_, k)| !k.is_empty());
    Some(if object && matches!(method, "GET" | "PUT") {
        LONG
    } else {
        BRIEF
    })
}

/// Waits until `at`, to the millisecond on every system: a timer to near it
/// (Windows' ticks 15.6 ms apart by default), then yielding until it is past.
pub(crate) async fn until(at: tokio::time::Instant) {
    const TICK: std::time::Duration = std::time::Duration::from_millis(16);
    if let Some(near) = at.checked_sub(TICK) {
        tokio::time::sleep_until(near).await;
    }
    while tokio::time::Instant::now() < at {
        tokio::task::yield_now().await;
    }
}

fn rand_id() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(1);
    N.fetch_add(1, Ordering::Relaxed)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

fn reason(s: u16) -> &'static str {
    match s {
        200 => "OK",
        204 => "No Content",
        206 => "Partial Content",
        304 => "Not Modified",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        412 => "Precondition Failed",
        416 => "Range Not Satisfiable",
        501 => "Not Implemented",
        _ => "",
    }
}

type Resp = (u16, Vec<(String, String)>, Vec<u8>);

fn xml(body: String) -> Resp {
    (
        200,
        vec![("content-type".into(), "application/xml".into())],
        format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n{body}").into_bytes(),
    )
}

fn err(status: u16, code: &str, msg: &str) -> Resp {
    (status, vec![("content-type".into(), "application/xml".into())], format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Error><Code>{code}</Code><Message>{msg}</Message></Error>").into_bytes())
}

/// NoSuchBucket's message on the demo store: which buckets it has (an
/// agent guessing a name is told them, 39.0).
fn no_bucket(st: &State) -> String {
    let names: Vec<String> = st.buckets.keys().map(|n| esc(n)).collect();
    format!(
        "The specified bucket does not exist. The demo store's buckets: {}",
        names.join(", ")
    )
}

fn invalid(msg: &str) -> Resp {
    err(400, "InvalidRequest", msg)
}

fn no_such_key() -> Resp {
    err(404, "NoSuchKey", "The specified key does not exist.")
}

fn decode(s: &str) -> String {
    percent_encoding::percent_decode_str(s)
        .decode_utf8_lossy()
        .to_string()
}

fn b64(s: &str) -> Option<Vec<u8>> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.decode(s).ok()
}

/// An `aws-chunked` body's payload, as S3 stores it: the chunks' data
/// without their sizes and signatures; and its trailer's headers (the proxy
/// sends a signed one with a checksum on framed again, unsigned).
fn unchunk(body: &[u8]) -> (Vec<u8>, Vec<(String, String)>) {
    let mut payload = Vec::with_capacity(body.len());
    let mut rest = body;
    while let Some(eol) = rest.windows(2).position(|w| w == b"\r\n") {
        let size = String::from_utf8_lossy(&rest[..eol]);
        let size = size.split(';').next().unwrap_or("").trim();
        let Ok(n) = usize::from_str_radix(size, 16) else {
            break;
        };
        let data = &rest[eol + 2..];
        if n == 0 {
            rest = data;
            break;
        }
        if data.len() < n {
            break;
        }
        payload.extend_from_slice(&data[..n]);
        rest = data[n..].strip_prefix(b"\r\n").unwrap_or(&data[n..]);
    }
    let trailer = String::from_utf8_lossy(rest)
        .split("\r\n")
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .filter(|(k, _)| k.starts_with("x-amz-checksum-"))
        .collect();
    (payload, trailer)
}

/// Refuses what S3 refuses of a signed request, before anything is read of
/// it: a key the store does not know, a signature that is not the
/// request's, a body that is not the one its hash names, a chunk under
/// another's signature. A request with no signature is let in: the demo's
/// buckets are public.
fn authentic(line: &str, headers: &[(String, String)], body: &[u8]) -> Option<Resp> {
    let header = |n: &str| {
        let found = headers.iter().find(|(k, _)| k == n);
        found.map_or("", |(_, v)| v.as_str())
    };
    let mut parts = line.split(' ');
    let (method, target) = (parts.next()?, parts.next()?);
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut query: Vec<(String, String)> = query
        .split('&')
        .filter(|s| !s.is_empty())
        .map(|p| p.split_once('=').unwrap_or((p, "")))
        .map(|(k, v)| (decode(k), decode(v)))
        .collect();
    let auth = header("authorization").to_string();
    let field = |name: &str| {
        let mut parts = auth.split([',', ' ']);
        let found = parts.find_map(|p| p.trim().strip_prefix(name));
        found.unwrap_or("").to_string()
    };
    let asked = |name: &str| {
        let found = query.iter().find(|(k, _)| k == name);
        found.map(|(_, v)| v.clone())
    };
    let presigned = asked("X-Amz-Signature");
    let (credential, signed, signature, date, hash) = match &presigned {
        Some(sig) => (
            asked("X-Amz-Credential").unwrap_or_default(),
            asked("X-Amz-SignedHeaders").unwrap_or_default(),
            sig.clone(),
            asked("X-Amz-Date").unwrap_or_default(),
            sigv4::UNSIGNED_PAYLOAD,
        ),
        None if auth.starts_with(sigv4::ALGORITHM) => (
            field("Credential="),
            field("SignedHeaders="),
            field("Signature="),
            header("x-amz-date").to_string(),
            match header("x-amz-content-sha256") {
                "" => sigv4::UNSIGNED_PAYLOAD,
                v => v,
            },
        ),
        None => return None,
    };
    query.retain(|(k, _)| k != "X-Amz-Signature");
    let scope: Vec<&str> = credential.split('/').collect();
    let (key, region) = (scope[0], scope.get(2).copied().unwrap_or(""));
    let service = scope.get(3).copied().unwrap_or("s3");
    if key != KEY_ID {
        return Some(err(
            403,
            "InvalidAccessKeyId",
            "The AWS Access Key Id you provided does not exist in our records.",
        ));
    }
    let time = chrono::NaiveDateTime::parse_from_str(&date, "%Y%m%dT%H%M%SZ").ok();
    let Some(time) = time.map(|t| t.and_utc()) else {
        return Some(err(
            403,
            "AccessDenied",
            "AWS authentication requires a valid Date or x-amz-date header",
        ));
    };
    let headers: Vec<(String, String)> = signed
        .split(';')
        .map(|n| {
            let all = headers.iter().filter(|(k, _)| k == n);
            let all: Vec<&str> = all.map(|(_, v)| v.as_str()).collect();
            (n.to_string(), all.join(","))
        })
        .collect();
    let creds = s3raw::Credentials::new(KEY_ID, SECRET, None);
    let own = sigv4::sign(
        &sigv4::SignInput {
            method,
            canonical_uri: path,
            query: &query,
            headers: &headers,
            payload_hash: hash,
            region,
            service,
            time,
        },
        &creds,
    );
    let unlike = || {
        err(
            403,
            "SignatureDoesNotMatch",
            "The request signature we calculated does not match the signature you provided. Check your key and signing method.",
        )
    };
    if own.signature != signature {
        return Some(unlike());
    }
    if hash.starts_with("STREAMING-AWS4-HMAC-SHA256") {
        let signer = sigv4::ChunkSigner::new(&own, region, service, time, &creds);
        return (!chunks_signed(body, signer)).then(unlike);
    }
    let named = hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit());
    (named && !hash.eq_ignore_ascii_case(&sigv4::sha256_hex(body))).then(|| {
        err(
            400,
            "XAmzContentSHA256Mismatch",
            "The provided 'x-amz-content-sha256' header does not match what was computed.",
        )
    })
}

/// Whether each chunk of an `aws-chunked` body (and its trailer) is under
/// its own signature, each reckoned from the one before.
fn chunks_signed(body: &[u8], mut signer: sigv4::ChunkSigner) -> bool {
    let mut rest = body;
    while let Some(eol) = rest.windows(2).position(|w| w == b"\r\n") {
        let head = String::from_utf8_lossy(&rest[..eol]).to_string();
        let (size, sig) = head.split_once(";chunk-signature=").unwrap_or((&head, ""));
        let data = &rest[eol + 2..];
        let Some(piece) = usize::from_str_radix(size.trim(), 16)
            .ok()
            .and_then(|n| data.get(..n))
        else {
            return false;
        };
        if signer.chunk(piece) != sig.trim() {
            return false;
        }
        rest = &data[piece.len()..];
        if !piece.is_empty() {
            rest = rest.strip_prefix(b"\r\n").unwrap_or(rest);
            continue;
        }
        let text = String::from_utf8_lossy(rest).to_string();
        let mut lines = text.split("\r\n").filter_map(|l| l.split_once(':'));
        let Some((name, value)) = lines.next() else {
            return true;
        };
        let own = signer.trailer(&name.trim().to_ascii_lowercase(), value.trim());
        return lines.any(|(k, v)| {
            k.trim().eq_ignore_ascii_case("x-amz-trailer-signature") && v.trim() == own
        });
    }
    false
}

/// How far a signed request's time may be from the store's: S3's 15 minutes.
const SKEW: i64 = 15 * 60;
/// The longest a presigned URL may live: a week.
const WEEK: i64 = 604_800;

/// Refuses a request S3 would not let in on its time: one signed too far
/// from now, a presigned URL expired or meant to live over a week.
fn timely(headers: &[(String, String)], q: &BTreeMap<String, String>) -> Option<Resp> {
    let now = Utc::now();
    let parse = |t: &str| {
        chrono::NaiveDateTime::parse_from_str(t, "%Y%m%dT%H%M%SZ")
            .ok()
            .map(|t| t.and_utc())
    };
    if let (Some(date), Some(expires)) = (q.get("X-Amz-Date"), q.get("X-Amz-Expires")) {
        let expires: i64 = expires.parse().unwrap_or(0);
        if expires > WEEK {
            return Some(err(
                400,
                "AuthorizationQueryParametersError",
                "X-Amz-Expires must be less than a week (in seconds) that is; 604800 seconds",
            ));
        }
        if parse(date).is_some_and(|t| t + Duration::seconds(expires) < now) {
            return Some(err(403, "AccessDenied", "Request has expired"));
        }
        return None;
    }
    let date = headers.iter().find(|(k, _)| k == "x-amz-date")?;
    let t = parse(&date.1)?;
    ((now - t).num_seconds().abs() > SKEW).then(|| {
        err(
            403,
            "RequestTimeTooSkewed",
            "The difference between the request time and the current time is too large.",
        )
    })
}

/// The checksum a body carries (`x-amz-checksum-*`, a trailer's too), once
/// it and its `Content-MD5` are found to be the body's: S3 refuses a body
/// whose digest it was told wrong.
fn integrity(
    headers: &[(String, String)],
    body: &[u8],
) -> Result<Option<(Algorithm, String)>, Resp> {
    if let Some((_, md5)) = headers.iter().find(|(k, _)| k == "content-md5") {
        match b64(md5) {
            Some(d) if d.len() == 16 => {
                if d != Algorithm::Md5.raw(body) {
                    return Err(err(
                        400,
                        "BadDigest",
                        "The Content-MD5 you specified did not match what we received.",
                    ));
                }
            }
            _ => {
                return Err(err(
                    400,
                    "InvalidDigest",
                    "The Content-MD5 you specified was invalid.",
                ));
            }
        }
    }
    let mut found: Option<(Algorithm, String)> = None;
    for (k, v) in headers {
        let Some(a) = Algorithm::from_header(k) else {
            continue;
        };
        if found.is_some() {
            return Err(invalid(
                "Expecting a single x-amz-checksum- header. Multiple checksum Types are not allowed.",
            ));
        }
        if v.len() != a.header_len() || b64(v).is_none() {
            return Err(invalid(&format!("Value for {k} header is invalid.")));
        }
        if a.compute(body) != *v {
            return Err(err(
                400,
                "BadDigest",
                &format!(
                    "The {} you specified did not match the calculated checksum.",
                    a.name()
                ),
            ));
        }
        found = Some((a, v.clone()));
    }
    Ok(found)
}

/// SSE-C's headers (`prefix` names the object's own or a copy's source's):
/// the MD5 of the customer's key, once found to be the key's.
fn customer_key(headers: &[(String, String)], prefix: &str) -> Result<Option<String>, Resp> {
    let get = |n: &str| {
        let n = format!("{prefix}{n}");
        headers
            .iter()
            .find(|(k, _)| *k == n)
            .map(|(_, v)| v.clone())
    };
    let (alg, key, md5) = (get("algorithm"), get("key"), get("key-md5"));
    if alg.is_none() && key.is_none() && md5.is_none() {
        return Ok(None);
    }
    if alg.as_deref() != Some("AES256") {
        return Err(err(
            400,
            "InvalidEncryptionAlgorithmError",
            "The encryption request you specified is not valid. The valid value is AES256.",
        ));
    }
    let Some(key) = key.as_deref().and_then(b64).filter(|k| k.len() == 32) else {
        return Err(err(
            400,
            "InvalidArgument",
            "The secret key was invalid for the specified algorithm.",
        ));
    };
    let want = Algorithm::Md5.compute(&key);
    if md5.as_deref() != Some(want.as_str()) {
        return Err(err(
            400,
            "InvalidArgument",
            "The calculated MD5 hash of the key did not match the hash that was provided.",
        ));
    }
    Ok(Some(want))
}

const SSE_C: &str = "x-amz-server-side-encryption-customer-";
const SSE_C_SOURCE: &str = "x-amz-copy-source-server-side-encryption-customer-";

/// Whether a read brings the key an SSE-C object was written with: 400
/// without it, 403 with another, as S3 answers.
fn key_brought(v: &Version, brought: Option<&str>) -> Option<Resp> {
    match (&v.meta.sse_c, brought) {
        (None, None) => None,
        (Some(want), Some(got)) if want == got => None,
        (Some(_), None) => Some(invalid(
            "The object was stored using a form of Server Side Encryption. The correct parameters must be provided to retrieve the object.",
        )),
        (Some(_), Some(_)) => Some(err(403, "AccessDenied", "Access Denied")),
        (None, Some(_)) => Some(invalid(
            "The encryption parameters are not applicable to this object.",
        )),
    }
}

/// What an object is served with, as it was written: given back on a read.
const SERVED: [&str; 5] = [
    "cache-control",
    "content-disposition",
    "content-encoding",
    "content-language",
    "expires",
];

/// S3's limit on user metadata: 2 KB of names and values.
const META_LIMIT: usize = 2048;

/// What a write says of its object (its content type, metadata, SSE-C key
/// and retention), or why S3 would refuse it.
fn meta_of(b: &Bucket, headers: &[(String, String)], digest: bool) -> Result<Meta, Resp> {
    let header = |n: &str| headers.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone());
    let mut user: Vec<(String, String)> = headers
        .iter()
        .filter(|(k, _)| k.starts_with("x-amz-meta-"))
        .cloned()
        .collect();
    let size: usize = user.iter().map(|(k, v)| k.len() - 11 + v.len()).sum();
    if size > META_LIMIT {
        return Err(err(
            400,
            "MetadataTooLarge",
            "Your metadata headers exceed the maximum allowed metadata size",
        ));
    }
    for name in SERVED {
        let Some(value) = header(name) else { continue };
        // (how the body was sent is not what the object is)
        let own = |v: &&str| *v != "aws-chunked";
        let value: Vec<&str> = value.split(',').map(str::trim).filter(own).collect();
        if !value.is_empty() {
            user.push((name.into(), value.join(", ")));
        }
    }
    let retention = match (
        header("x-amz-object-lock-mode"),
        header("x-amz-object-lock-retain-until-date"),
    ) {
        (None, None) => None,
        (Some(mode), Some(until)) => {
            if !b.lock {
                return Err(invalid("Bucket is missing Object Lock Configuration"));
            }
            if !digest {
                return Err(invalid(
                    "Content-MD5 OR x-amz-checksum- HTTP header is required for Put Object requests with Object Lock parameters",
                ));
            }
            let Ok(until) = DateTime::parse_from_rfc3339(&until) else {
                return Err(err(
                    400,
                    "InvalidArgument",
                    "The retain until date must be provided in ISO 8601 format",
                ));
            };
            if !matches!(mode.as_str(), "GOVERNANCE" | "COMPLIANCE") {
                return Err(err(400, "InvalidArgument", "Unknown wormMode directive."));
            }
            Some((mode, until.with_timezone(&Utc)))
        }
        _ => {
            return Err(invalid(
                "x-amz-object-lock-retain-until-date and x-amz-object-lock-mode must both be supplied",
            ));
        }
    };
    Ok(Meta {
        content_type: header("content-type"),
        user,
        tags: match header("x-amz-tagging") {
            Some(t) => tag_set(
                url::form_urlencoded::parse(t.as_bytes())
                    .into_owned()
                    .collect(),
            )?,
            None => vec![],
        },
        checksum: None,
        sse_c: customer_key(headers, SSE_C)?,
        retention,
    })
}

fn handle(state: &Mutex<State>, line: &str, headers: &[(String, String)], body: Vec<u8>) -> Resp {
    let mut parts = line.split(' ');
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("/");
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let q: BTreeMap<String, String> = query
        .split('&')
        .filter(|s| !s.is_empty())
        .map(|p| match p.split_once('=') {
            Some((k, v)) => (decode(k), decode(v)),
            None => (decode(p), String::new()),
        })
        .collect();
    let segs: Vec<&str> = path.trim_start_matches('/').splitn(2, '/').collect();
    let bucket = decode(segs.first().copied().unwrap_or(""));
    let key = segs.get(1).map(|k| decode(k)).unwrap_or_default();
    let header = |n: &str| headers.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone());
    if let Some(refused) = timely(headers, &q) {
        return refused;
    }
    let mut st = state.lock();
    if bucket.is_empty() {
        let mut out = String::from(
            "<ListAllMyBucketsResult><Owner><ID>demo</ID><DisplayName>sonde demo</DisplayName></Owner><Buckets>",
        );
        for (name, b) in &st.buckets {
            out.push_str(&format!(
                "<Bucket><Name>{name}</Name><CreationDate>{}</CreationDate></Bucket>",
                ts(b.created.unwrap_or_else(sonde_fmt::clock::now))
            ));
        }
        out.push_str("</Buckets></ListAllMyBucketsResult>");
        return xml(out);
    }
    // CreateBucket: a program that makes its own bucket runs on the demo
    // too (one there already answers 200, as us-east-1 does for its owner)
    if method == "PUT" && key.is_empty() && q.is_empty() {
        // Object Lock is made with the bucket, and turns its versions on
        let lock = header("x-amz-bucket-object-lock-enabled").is_some_and(|v| v == "true");
        st.buckets.entry(bucket.clone()).or_insert_with(|| Bucket {
            created: Some(sonde_fmt::clock::now()),
            lock,
            versioning: lock.then_some("Enabled"),
            ..Default::default()
        });
        return (200, vec![("location".into(), format!("/{bucket}"))], vec![]);
    }
    let Some(b) = st.buckets.get(&bucket) else {
        return err(404, "NoSuchBucket", &no_bucket(&st));
    };
    if method == "DELETE" && key.is_empty() && q.is_empty() {
        if !b.objects.is_empty() || !b.uploads.is_empty() || b.synthetic > 0 {
            return err(
                409,
                "BucketNotEmpty",
                "The bucket you tried to delete is not empty",
            );
        }
        st.buckets.remove(&bucket);
        return (204, vec![], vec![]);
    }
    // a copy's source, read before its destination is written
    let source = header("x-amz-copy-source").map(|src| copy_source(&st, &src, headers));
    let seq_id = st.next();
    let b = st.buckets.get_mut(&bucket).unwrap();
    let now = sonde_fmt::clock::now();
    if key.is_empty() {
        return bucket_op(&bucket, b, method, &q, headers, &body, &seq_id, now);
    }
    if b.synthetic > 0 && !matches!(method, "GET" | "HEAD") {
        return err(501, "NotImplemented", "demo-large is read-only");
    }
    // object operations
    if method == "POST" && q.contains_key("uploads") {
        let checksum = match upload_checksum(headers) {
            Ok(c) => c,
            Err(e) => return e,
        };
        let meta = match meta_of(b, headers, true) {
            Ok(m) => m,
            Err(e) => return e,
        };
        b.uploads.push(Upload {
            key: key.clone(),
            id: seq_id.clone(),
            initiated: now,
            parts: vec![],
            checksum,
            meta,
        });
        let mut r = xml(format!(
            "<InitiateMultipartUploadResult><Bucket>{bucket}</Bucket><Key>{}</Key><UploadId>{seq_id}</UploadId></InitiateMultipartUploadResult>",
            esc(&key)
        ));
        if let Some((a, kind)) = checksum {
            r.1.push(("x-amz-checksum-algorithm".into(), a.name().into()));
            r.1.push(("x-amz-checksum-type".into(), kind.into()));
        }
        return r;
    }
    if let Some(up) = q.get("uploadId") {
        return upload_op(
            &bucket, b, &key, up, method, &q, headers, body, source, seq_id, now,
        );
    }
    if q.contains_key("tagging") {
        return tagging(b, &key, q.get("versionId"), method, &body);
    }
    // what is asked of an object's settings is never answered with the
    // object, nor written over it
    if let Some(sub) = SETTINGS.iter().find(|s| q.contains_key(**s))
        && !(*sub == "retention" && method == "GET")
    {
        return err(501, "NotImplemented", "not in the demo server");
    }
    match method {
        "GET" if q.contains_key("retention") => retention(b, &key, q.get("versionId")),
        "GET" | "HEAD" => read(b, &key, &q, headers),
        // a rename is S3 Express One Zone's, not a general bucket's: refused,
        // never the empty PutObject it would otherwise be
        "PUT" if q.contains_key("renameObject") => err(
            501,
            "NotImplemented",
            "A header you provided implies functionality that is not implemented",
        ),
        "PUT" => {
            if header("x-amz-write-offset-bytes").is_some() {
                // appends are S3 Express One Zone's, not a general bucket's
                return err(
                    501,
                    "NotImplemented",
                    "A header you provided implies functionality that is not implemented",
                );
            }
            let (data, mut meta, checksum) = match source {
                Some(src) => {
                    let (data, v) = match src {
                        Ok(x) => x,
                        Err(e) => return e,
                    };
                    let replace =
                        header("x-amz-metadata-directive").is_some_and(|d| d == "REPLACE");
                    let same = header("x-amz-copy-source")
                        .map(|s| decode(s.trim_start_matches('/').split('?').next().unwrap_or("")))
                        == Some(format!("{bucket}/{key}"));
                    if same
                        && !replace
                        && header("x-amz-storage-class").is_none()
                        && customer_key(headers, SSE_C).ok().flatten().is_none()
                    {
                        return invalid(
                            "This copy request is illegal because it is trying to copy an object to itself without changing the object's metadata, storage class, website redirect location or encryption attributes.",
                        );
                    }
                    let mut meta = match meta_of(b, headers, true) {
                        Ok(m) => m,
                        Err(e) => return e,
                    };
                    if !replace {
                        meta.content_type = v.meta.content_type.clone();
                        meta.user = v.meta.user.clone();
                    }
                    if header("x-amz-tagging-directive").is_none_or(|d| d != "REPLACE") {
                        meta.tags = v.meta.tags.clone();
                    }
                    // the source's checksum goes with it, or the one asked for
                    let checksum = match header("x-amz-checksum-algorithm")
                        .and_then(|a| Algorithm::from_name(&a))
                    {
                        Some(a) => Some((a, a.compute(&data))),
                        None => v
                            .meta
                            .checksum
                            .as_ref()
                            .filter(|(_, _, kind)| *kind == "FULL_OBJECT")
                            .map(|(a, c, _)| (*a, c.clone())),
                    };
                    (data, meta, checksum)
                }
                None => {
                    let checksum = match integrity(headers, &body) {
                        Ok(c) => c,
                        Err(e) => return e,
                    };
                    let digest = checksum.is_some() || header("content-md5").is_some();
                    let meta = match meta_of(b, headers, digest) {
                        Ok(m) => m,
                        Err(e) => return e,
                    };
                    (body, meta, checksum)
                }
            };
            if let Some(refused) = precondition(b, &key, &header) {
                return refused;
            }
            meta.checksum = checksum.map(|(a, c)| (a, c, "FULL_OBJECT"));
            let copied = header("x-amz-copy-source").is_some();
            let mut v = Version::object(&new_id(b, &seq_id), data, now, "STANDARD");
            v.meta = meta;
            let mut h = written(b, &v);
            let e = v.etag.clone();
            store(b, &key, v);
            if copied {
                let mut r = xml(format!(
                    "<CopyObjectResult><LastModified>{}</LastModified><ETag>{}</ETag></CopyObjectResult>",
                    ts(now),
                    esc(&e)
                ));
                h.retain(|(k, _)| k != "etag");
                r.1.extend(h);
                return r;
            }
            (200, h, vec![])
        }
        "DELETE" => {
            if let Some(vid) = q.get("versionId") {
                let bypass =
                    header("x-amz-bypass-governance-retention").is_some_and(|v| v == "true");
                return match delete_version(b, &key, vid, bypass) {
                    Ok(marker) => {
                        let mut h = vec![("x-amz-version-id".into(), vid.clone())];
                        if marker {
                            h.push(("x-amz-delete-marker".into(), "true".into()));
                        }
                        (204, h, vec![])
                    }
                    Err(e) => e,
                };
            }
            if let Some(want) = header("if-match") {
                match current_etag(b, &key) {
                    None => return no_such_key(),
                    Some(have) if !etag_matches(&want, &have) => return refused("If-Match"),
                    _ => {}
                }
            }
            match delete_current(b, &key, &seq_id, now) {
                Some(id) => (
                    204,
                    vec![
                        ("x-amz-delete-marker".into(), "true".into()),
                        ("x-amz-version-id".into(), id),
                    ],
                    vec![],
                ),
                None => (204, vec![], vec![]),
            }
        }
        _ => err(501, "NotImplemented", "not in the demo server"),
    }
}

/// The id a new version takes: its own where the bucket keeps versions,
/// `null` otherwise (replacing the `null` one).
fn new_id(b: &Bucket, seq_id: &str) -> String {
    if b.versioning == Some("Enabled") {
        seq_id.into()
    } else {
        "null".into()
    }
}

/// Keeps `v` as the key's latest version.
fn store(b: &mut Bucket, key: &str, v: Version) {
    let vs = b.objects.entry(key.into()).or_default();
    if v.id == "null" {
        vs.retain(|x| x.id != "null");
    }
    vs.push(v);
}

/// The headers a write answers with: its ETag, its version (where the
/// bucket has versioning set), its checksum and its SSE-C key's MD5.
fn written(b: &Bucket, v: &Version) -> Vec<(String, String)> {
    let mut h = vec![("etag".to_string(), v.etag.clone())];
    if b.versioning.is_some() {
        h.push(("x-amz-version-id".into(), v.id.clone()));
    }
    if let Some((a, c, kind)) = &v.meta.checksum {
        h.push((a.header(), c.clone()));
        h.push(("x-amz-checksum-type".into(), (*kind).into()));
    }
    if let Some(md5) = &v.meta.sse_c {
        h.push((format!("{SSE_C}algorithm"), "AES256".into()));
        h.push((format!("{SSE_C}key-md5"), md5.clone()));
    }
    h
}

/// Deletes the key's current version as S3 does: a delete marker where the
/// bucket keeps versions (its id said), the `null` version replaced by a
/// `null` marker where they are suspended, the object itself otherwise.
fn delete_current(b: &mut Bucket, key: &str, seq_id: &str, now: DateTime<Utc>) -> Option<String> {
    match b.versioning {
        Some("Enabled") => {
            b.objects
                .entry(key.into())
                .or_default()
                .push(Version::marker(seq_id, now));
            Some(seq_id.into())
        }
        Some(_) => {
            store(b, key, Version::marker("null", now));
            Some("null".into())
        }
        None => {
            b.objects.remove(key);
            None
        }
    }
}

/// Deletes one version (whether it was a delete marker), unless Object Lock
/// keeps it: a COMPLIANCE retention always, a GOVERNANCE one without the
/// bypass.
fn delete_version(b: &mut Bucket, key: &str, vid: &str, bypass: bool) -> Result<bool, Resp> {
    let Some(vs) = b.objects.get_mut(key) else {
        return Ok(false);
    };
    let Some(i) = vs.iter().position(|v| v.id == vid) else {
        return Ok(false);
    };
    if let Some((mode, until)) = &vs[i].meta.retention
        && *until > Utc::now()
        && (mode == "COMPLIANCE" || !bypass)
    {
        return Err(err(
            403,
            "AccessDenied",
            "Access Denied because object protected by object lock.",
        ));
    }
    let v = vs.remove(i);
    if vs.is_empty() {
        b.objects.remove(key);
    }
    Ok(v.data.is_none())
}

/// The checksum a CreateMultipartUpload asks its parts to carry, and the
/// type the object's will be: S3's default type is COMPOSITE (FULL_OBJECT
/// for CRC64NVME, which has no other), and only CRCs can be FULL_OBJECT.
fn upload_checksum(
    headers: &[(String, String)],
) -> Result<Option<(Algorithm, &'static str)>, Resp> {
    let header = |n: &str| headers.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone());
    let Some(name) = header("x-amz-checksum-algorithm") else {
        return Ok(None);
    };
    let Some(a) = Algorithm::from_name(&name) else {
        return Err(invalid("Checksum algorithm provided is unsupported."));
    };
    let kind = match header("x-amz-checksum-type").as_deref() {
        Some("FULL_OBJECT") => "FULL_OBJECT",
        Some("COMPOSITE") => "COMPOSITE",
        None if a == Algorithm::Crc64nvme => "FULL_OBJECT",
        None => "COMPOSITE",
        Some(_) => return Err(invalid("Value for x-amz-checksum-type header is invalid.")),
    };
    if kind == "FULL_OBJECT" && !a.supports_full_object() {
        return Err(invalid(&format!(
            "The FULL_OBJECT checksum type cannot be used with the {} checksum algorithm.",
            a.name().to_ascii_lowercase()
        )));
    }
    if kind == "COMPOSITE" && a == Algorithm::Crc64nvme {
        return Err(invalid(
            "The COMPOSITE checksum type cannot be used with the crc64nvme checksum algorithm.",
        ));
    }
    Ok(Some((a, kind)))
}

/// The smallest a part may be, but the last: 5 MiB.
const MIN_PART: usize = 5 * 1024 * 1024;

/// A range's answer (`r` without its `bytes=`) of `data`: 206 with its
/// bytes and `Content-Range`, or 416.
fn ranged(r: &str, mut h: Vec<(String, String)>, data: &[u8]) -> Resp {
    let len = data.len() as u64;
    let (s, e) = match r.split_once('-') {
        Some(("", n)) => (
            len.saturating_sub(n.parse().unwrap_or(0)),
            len.saturating_sub(1),
        ),
        Some((a, "")) => (a.parse().unwrap_or(0), len.saturating_sub(1)),
        Some((a, z)) => (
            a.parse().unwrap_or(0),
            z.parse::<u64>().unwrap_or(0).min(len.saturating_sub(1)),
        ),
        None => (0, len.saturating_sub(1)),
    };
    // a reversed range (`bytes=7-3`) is not satisfiable either
    if s >= len || e < s {
        return err(
            416,
            "InvalidRange",
            "The requested range is not satisfiable",
        );
    }
    h.push(("content-range".into(), format!("bytes {s}-{e}/{len}")));
    (206, h, data[s as usize..=e as usize].to_vec())
}

/// GetPart: a part of an upload in progress, whole or a range of it. (S3
/// also answers a completed upload's parts; the demo keeps none once an
/// upload completes.)
fn get_part(
    b: &Bucket,
    up: &str,
    q: &BTreeMap<String, String>,
    headers: &[(String, String)],
) -> Resp {
    let Some(n) = q
        .get("partNumber")
        .and_then(|n| n.parse::<u32>().ok())
        .filter(|n| (1..=10_000).contains(n))
    else {
        return err(
            400,
            "InvalidArgument",
            "Part number must be an integer between 1 and 10000, inclusive",
        );
    };
    let Some(part) = b.staged.get(&(up.to_string(), n)) else {
        return err(404, "NoSuchPart", "The specified part does not exist.");
    };
    let mut h = vec![
        ("etag".to_string(), part.etag.clone()),
        ("x-amz-multipart-upload-status".into(), "IN_PROGRESS".into()),
        ("x-amz-storage-class".into(), "STANDARD".into()),
        ("accept-ranges".into(), "bytes".into()),
    ];
    let range = headers
        .iter()
        .find(|(k, _)| k == "range")
        .and_then(|(_, r)| r.strip_prefix("bytes="))
        .filter(|r| !r.contains(','));
    if let Some(r) = range {
        return ranged(r, h, &part.data);
    }
    if let Some(c) = &part.checksum
        && headers
            .iter()
            .any(|(k, v)| k == "x-amz-checksum-mode" && v == "ENABLED")
        && let Some(u) = b.uploads.iter().find(|u| u.id == up)
        && let Some((a, _)) = u.checksum
    {
        h.push((a.header(), c.clone()));
    }
    (200, h, part.data.clone())
}

#[allow(clippy::too_many_arguments)]
fn upload_op(
    bucket: &str,
    b: &mut Bucket,
    key: &str,
    up: &str,
    method: &str,
    q: &BTreeMap<String, String>,
    headers: &[(String, String)],
    body: Vec<u8>,
    source: Option<Result<(Vec<u8>, Version), Resp>>,
    seq_id: String,
    now: DateTime<Utc>,
) -> Resp {
    let header = |n: &str| headers.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone());
    let Some(pos) = b.uploads.iter().position(|u| u.id == up && u.key == key) else {
        if method == "POST"
            && let Some(done) = b.completed.get(&(up.to_string(), key.to_string()))
        {
            return xml(done.clone());
        }
        return err(
            404,
            "NoSuchUpload",
            "The specified upload does not exist. The upload ID may be invalid, or the upload may have been aborted or completed.",
        );
    };
    match method {
        "GET" if q.contains_key("part") => get_part(b, up, q, headers),
        "GET" => {
            let u = &b.uploads[pos];
            let mut out = format!(
                "<ListPartsResult><Bucket>{bucket}</Bucket><Key>{}</Key><UploadId>{up}</UploadId><IsTruncated>false</IsTruncated>",
                esc(key)
            );
            for (n, size) in &u.parts {
                let tag = b
                    .staged
                    .get(&(up.to_string(), *n))
                    .map_or_else(|| format!("\"{n:032x}\""), |p| p.etag.clone());
                out.push_str(&format!("<Part><PartNumber>{n}</PartNumber><LastModified>{}</LastModified><ETag>{}</ETag><Size>{size}</Size></Part>", ts(u.initiated), esc(&tag)));
            }
            out.push_str("</ListPartsResult>");
            xml(out)
        }
        "DELETE" => {
            b.uploads.remove(pos);
            b.staged.retain(|(id, _), _| id != up);
            (204, vec![], vec![])
        }
        "PUT" => {
            let Some(n) = q
                .get("partNumber")
                .and_then(|n| n.parse::<u32>().ok())
                .filter(|n| (1..=10_000).contains(n))
            else {
                return err(
                    400,
                    "InvalidArgument",
                    "Part number must be an integer between 1 and 10000, inclusive",
                );
            };
            let u = &b.uploads[pos];
            let brought = match customer_key(headers, SSE_C) {
                Ok(k) => k,
                Err(e) => return e,
            };
            if brought != u.meta.sse_c {
                return invalid(
                    "The provided encryption parameters did not match the ones used originally.",
                );
            }
            let copied = source.is_some();
            let (data, sent) = match source {
                // UploadPartCopy: the source, or the range of it asked for
                Some(src) => {
                    let (data, _) = match src {
                        Ok(x) => x,
                        Err(e) => return e,
                    };
                    match header("x-amz-copy-source-range") {
                        None => (data, None),
                        Some(r) => {
                            let len = data.len() as u64;
                            let range = r
                                .strip_prefix("bytes=")
                                .and_then(|r| r.split_once('-'))
                                .and_then(|(a, z)| {
                                    Some((a.parse::<u64>().ok()?, z.parse::<u64>().ok()?))
                                });
                            match range {
                                Some((s, e)) if s <= e && e < len => {
                                    (data[s as usize..=e as usize].to_vec(), None)
                                }
                                _ => {
                                    return err(
                                        400,
                                        "InvalidArgument",
                                        "The x-amz-copy-source-range value must be of the form bytes=first-last where first and last are the zero-based offsets of the first and last bytes to copy",
                                    );
                                }
                            }
                        }
                    }
                }
                None => match integrity(headers, &body) {
                    Ok(c) => (body, c),
                    Err(e) => return e,
                },
            };
            let checksum = match (u.checksum, &sent) {
                (Some((a, _)), Some((b2, _))) if a != *b2 => {
                    return invalid(&format!(
                        "Checksum Type mismatch occurred, expected checksum Type: {}, actual checksum Type: {}",
                        a.name().to_ascii_lowercase(),
                        b2.name().to_ascii_lowercase()
                    ));
                }
                (Some((a, _)), _) => Some(a.compute(&data)),
                (None, Some((_, c))) => Some(c.clone()),
                (None, None) => None,
            };
            let e = etag(&data);
            let mut h = vec![];
            if let (Some(c), Some((a, _))) = (
                &checksum,
                u.checksum.or(sent.as_ref().map(|(a, _)| (*a, ""))),
            ) {
                h.push((a.header(), c.clone()));
            }
            let u = &mut b.uploads[pos];
            u.parts.retain(|(m, _)| *m != n);
            u.parts.push((n, data.len() as u64));
            u.parts.sort_unstable();
            b.staged.insert(
                (up.to_string(), n),
                Part {
                    data,
                    etag: e.clone(),
                    checksum,
                },
            );
            if copied {
                let mut r = xml(format!(
                    "<CopyPartResult><LastModified>{}</LastModified><ETag>{}</ETag></CopyPartResult>",
                    ts(now),
                    esc(&e)
                ));
                r.1.extend(h);
                return r;
            }
            h.push(("etag".into(), e));
            (200, h, vec![])
        }
        "POST" => complete(bucket, b, key, up, pos, headers, &body, seq_id, now),
        _ => err(501, "NotImplemented", "not in the demo server"),
    }
}

/// CompleteMultipartUpload, held to S3's rules: the parts listed in
/// ascending order, each one uploaded with the ETag named, each but the last
/// 5 MiB or more; the object made of those parts alone, its ETag and its
/// checksum S3's.
#[allow(clippy::too_many_arguments)]
fn complete(
    bucket: &str,
    b: &mut Bucket,
    key: &str,
    up: &str,
    pos: usize,
    headers: &[(String, String)],
    body: &[u8],
    seq_id: String,
    now: DateTime<Utc>,
) -> Resp {
    let header = |n: &str| headers.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone());
    let doc = String::from_utf8_lossy(body);
    let listed: Vec<(Option<u32>, String, &str)> = tags(&doc, "Part")
        .into_iter()
        .map(|p| {
            let n = tags(p, "PartNumber")
                .first()
                .and_then(|n| n.trim().parse().ok());
            let tag = tags(p, "ETag")
                .first()
                .map(|t| unescape(t.trim()))
                .unwrap_or_default();
            (n, tag, p)
        })
        .collect();
    if listed.is_empty() || listed.iter().any(|(n, _, _)| n.is_none()) {
        return err(
            400,
            "MalformedXML",
            "The XML you provided was not well-formed or did not validate against our published schema",
        );
    }
    let numbers: Vec<u32> = listed.iter().filter_map(|(n, _, _)| *n).collect();
    if numbers.windows(2).any(|w| w[0] >= w[1]) {
        return err(
            400,
            "InvalidPartOrder",
            "The list of parts was not in ascending order. Parts must be ordered by part number.",
        );
    }
    let upload = &b.uploads[pos];
    let mut parts: Vec<&Part> = vec![];
    for (n, tag, p) in &listed {
        let part = b.staged.get(&(up.to_string(), n.unwrap_or(0)));
        let found = part.filter(|part| {
            tag.trim_matches('"') == part.etag.trim_matches('"')
                && upload.checksum.is_none_or(|(a, _)| {
                    tags(p, &a.element())
                        .first()
                        .is_none_or(|c| Some(c.trim()) == part.checksum.as_deref())
                })
        });
        let Some(part) = found else {
            return err(
                400,
                "InvalidPart",
                "One or more of the specified parts could not be found.  The part may not have been uploaded, or the specified entity tag may not have matched the part's entity tag.",
            );
        };
        parts.push(part);
    }
    if parts[..parts.len() - 1]
        .iter()
        .any(|p| p.data.len() < MIN_PART)
    {
        return err(
            400,
            "EntityTooSmall",
            "Your proposed upload is smaller than the minimum allowed object size.",
        );
    }
    let data: Vec<u8> = parts.iter().flat_map(|p| p.data.iter().copied()).collect();
    let checksum = match upload.checksum {
        None => None,
        Some((a, "FULL_OBJECT")) => {
            let full = a.compute(&data);
            if header(&a.header()).is_some_and(|sent| sent != full) {
                return err(
                    400,
                    "BadDigest",
                    &format!(
                        "The {} you specified did not match the calculated checksum.",
                        a.name()
                    ),
                );
            }
            Some((a, full, "FULL_OBJECT"))
        }
        Some((a, _)) => {
            let raw: Vec<u8> = parts
                .iter()
                .flat_map(|p| p.checksum.as_deref().and_then(b64).unwrap_or_default())
                .collect();
            Some((
                a,
                format!("{}-{}", a.compute(&raw), parts.len()),
                "COMPOSITE",
            ))
        }
    };
    let md5s: Vec<u8> = parts
        .iter()
        .flat_map(|p| hex::decode(p.etag.trim_matches('"')).unwrap_or_default())
        .collect();
    let e = format!(
        "\"{}-{}\"",
        hex::encode(Algorithm::Md5.raw(&md5s)),
        parts.len()
    );
    if let Some(refused) = precondition(b, key, &header) {
        return refused;
    }
    let u = b.uploads.remove(pos);
    b.staged.retain(|(id, _), _| id != up);
    let mut meta = u.meta;
    meta.checksum = checksum;
    let v = Version {
        id: new_id(b, &seq_id),
        data: Some(data),
        time: now,
        class: "STANDARD",
        etag: e.clone(),
        meta,
    };
    let mut h = written(b, &v);
    h.retain(|(k, _)| k != "etag");
    let sums = v
        .meta
        .checksum
        .as_ref()
        .map(|(a, c, kind)| {
            format!(
                "<{el}>{c}</{el}><ChecksumType>{kind}</ChecksumType>",
                el = a.element()
            )
        })
        .unwrap_or_default();
    store(b, key, v);
    let done = format!(
        "<CompleteMultipartUploadResult><Bucket>{bucket}</Bucket><Key>{}</Key><ETag>{}</ETag>{sums}</CompleteMultipartUploadResult>",
        esc(key),
        esc(&e)
    );
    b.completed
        .insert((up.to_string(), key.to_string()), done.clone());
    let mut r = xml(done);
    r.1.extend(h);
    r
}

/// The source of a copy (`bucket/key[?versionId=…]`), once its conditions
/// (`x-amz-copy-source-if-*`) and its SSE-C key hold.
fn copy_source(
    st: &State,
    src: &str,
    headers: &[(String, String)],
) -> Result<(Vec<u8>, Version), Resp> {
    let header = |n: &str| headers.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone());
    let (path, query) = src.split_once('?').unwrap_or((src, ""));
    let path = decode(path.trim_start_matches('/'));
    let version = query
        .split('&')
        .find_map(|p| p.strip_prefix("versionId="))
        .map(decode);
    let Some((bucket, key)) = path.split_once('/') else {
        return Err(invalid("The copy source must specify a bucket and a key"));
    };
    let Some(b) = st.buckets.get(bucket) else {
        return Err(err(404, "NoSuchBucket", &no_bucket(st)));
    };
    let (data, v) = find(b, key, version.as_ref())?;
    let refuse = || refused("x-amz-copy-source-If-Match");
    if let Some(want) = header("x-amz-copy-source-if-match")
        && !etag_matches(&want, &v.etag)
    {
        return Err(refuse());
    }
    if let Some(want) = header("x-amz-copy-source-if-none-match")
        && etag_matches(&want, &v.etag)
    {
        return Err(refused("x-amz-copy-source-If-None-Match"));
    }
    if let Some(e) = key_brought(&v, customer_key(headers, SSE_C_SOURCE)?.as_deref()) {
        return Err(e);
    }
    Ok((data, v))
}

/// An object's settings S3 has at a query of its own, and the demo has not.
const SETTINGS: &[&str] = &[
    "acl",
    "attributes",
    "encryption",
    "legal-hold",
    "restore",
    "retention",
    "select",
    "torrent",
];

/// Tags as S3 takes them: ten at most, a key at most once.
fn tag_set(tags: Vec<(String, String)>) -> Result<Vec<(String, String)>, Resp> {
    if tags.len() > 10 {
        return Err(err(
            400,
            "BadRequest",
            "Object tags cannot be greater than 10",
        ));
    }
    let mut keys: Vec<&str> = tags.iter().map(|(k, _)| k.as_str()).collect();
    keys.sort_unstable();
    if keys.windows(2).any(|w| w[0] == w[1]) {
        return Err(err(
            400,
            "InvalidTag",
            "Cannot provide multiple Tags with the same key",
        ));
    }
    Ok(tags)
}

/// `?tagging` of an object: its tags read, set whole, or taken away. The
/// object stays what it is: its ETag and its time too.
fn tagging(b: &mut Bucket, key: &str, version: Option<&String>, method: &str, body: &[u8]) -> Resp {
    let v = match find(b, key, version) {
        Ok((_, v)) => v,
        Err(e) => return e,
    };
    let mut h = vec![];
    if b.versioning.is_some() {
        h.push(("x-amz-version-id".to_string(), v.id.clone()));
    }
    let (status, set) = match method {
        "GET" => {
            let set: String = (v.meta.tags.iter())
                .map(|(k, v)| format!("<Tag><Key>{}</Key><Value>{}</Value></Tag>", esc(k), esc(v)))
                .collect();
            let mut r = xml(format!("<Tagging><TagSet>{set}</TagSet></Tagging>"));
            r.1.extend(h);
            return r;
        }
        "PUT" => {
            let doc = String::from_utf8_lossy(body);
            let one =
                |t: &str, n: &str| tags(t, n).first().map(|x| unescape(x)).unwrap_or_default();
            let set = tags(&doc, "Tag")
                .into_iter()
                .map(|t| (one(t, "Key"), one(t, "Value")))
                .collect();
            match tag_set(set) {
                Ok(set) => (200, set),
                Err(e) => return e,
            }
        }
        "DELETE" => (204, vec![]),
        _ => return err(501, "NotImplemented", "not in the demo server"),
    };
    let mut all = b.objects.get_mut(key).into_iter().flatten();
    if let Some(x) = all.find(|x| x.id == v.id) {
        x.meta.tags = set;
    }
    (status, h, vec![])
}

/// GetObjectRetention: the version's Object Lock retention.
fn retention(b: &Bucket, key: &str, version: Option<&String>) -> Resp {
    if !b.lock {
        return invalid("Bucket is missing Object Lock Configuration");
    }
    let (_, v) = match find(b, key, version) {
        Ok(x) => x,
        Err(e) => return e,
    };
    match &v.meta.retention {
        Some((mode, until)) => xml(format!(
            "<Retention><Mode>{mode}</Mode><RetainUntilDate>{}</RetainUntilDate></Retention>",
            until.format("%Y-%m-%dT%H:%M:%S%.3fZ")
        )),
        None => err(
            404,
            "NoSuchObjectLockConfiguration",
            "The specified object does not have a ObjectLock configuration",
        ),
    }
}

/// GetObject and HeadObject: the version asked for, if its SSE-C key is
/// brought and its conditions hold; a range of it (a list of ranges is
/// answered with the whole object, as S3 does).
fn read(b: &Bucket, key: &str, q: &BTreeMap<String, String>, headers: &[(String, String)]) -> Resp {
    let header = |n: &str| headers.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone());
    let (data, v) = match find(b, key, q.get("versionId")) {
        Ok(x) => x,
        Err(e) => return e,
    };
    let brought = match customer_key(headers, SSE_C) {
        Ok(k) => k,
        Err(e) => return e,
    };
    if let Some(e) = key_brought(&v, brought.as_deref()) {
        return e;
    }
    let modified = http_date(v.time);
    let since = |n: &str| {
        header(n)
            .and_then(|t| DateTime::parse_from_rfc2822(&t).ok())
            .map(|t| t.with_timezone(&Utc))
    };
    let mut h = vec![
        ("etag".to_string(), v.etag.clone()),
        ("last-modified".into(), modified),
    ];
    // If-Match, else If-Unmodified-Since; If-None-Match, else If-Modified-Since
    let unmet = match header("if-match") {
        Some(want) => !etag_matches(&want, &v.etag),
        None => since("if-unmodified-since").is_some_and(|t| v.time.timestamp() > t.timestamp()),
    };
    if unmet {
        return refused("If-Match");
    }
    let unchanged = match header("if-none-match") {
        Some(want) => etag_matches(&want, &v.etag),
        None => since("if-modified-since").is_some_and(|t| v.time.timestamp() <= t.timestamp()),
    };
    if unchanged {
        return (304, h, vec![]);
    }
    h.push(("x-amz-storage-class".into(), v.class.into()));
    h.push(("accept-ranges".into(), "bytes".into()));
    h.push((
        "content-type".into(),
        v.meta
            .content_type
            .clone()
            .unwrap_or_else(|| "application/octet-stream".into()),
    ));
    h.extend(v.meta.user.iter().cloned());
    if v.id != "null" || b.versioning.is_some() {
        h.push(("x-amz-version-id".into(), v.id.clone()));
    }
    if let Some(md5) = &v.meta.sse_c {
        h.push((format!("{SSE_C}algorithm"), "AES256".into()));
        h.push((format!("{SSE_C}key-md5"), md5.clone()));
    }
    if !v.meta.tags.is_empty() {
        h.push(("x-amz-tagging-count".into(), v.meta.tags.len().to_string()));
    }
    if let Some((mode, until)) = &v.meta.retention {
        h.push(("x-amz-object-lock-mode".into(), mode.clone()));
        h.push((
            "x-amz-object-lock-retain-until-date".into(),
            until.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string(),
        ));
    }
    let range = header("range")
        .and_then(|r| r.strip_prefix("bytes=").map(String::from))
        .filter(|r| !r.contains(','));
    if let Some(r) = range {
        return ranged(&r, h, &data);
    }
    if header("x-amz-checksum-mode").is_some_and(|m| m == "ENABLED")
        && let Some((a, c, kind)) = &v.meta.checksum
    {
        h.push((a.header(), c.clone()));
        h.push(("x-amz-checksum-type".into(), (*kind).into()));
    }
    (200, h, data)
}

#[allow(clippy::too_many_arguments)]
fn bucket_op(
    bucket: &str,
    b: &mut Bucket,
    method: &str,
    q: &BTreeMap<String, String>,
    headers: &[(String, String)],
    body: &[u8],
    seq_id: &str,
    now: DateTime<Utc>,
) -> Resp {
    let url = q.get("encoding-type").is_some_and(|e| e == "url");
    match method {
        "GET" if q.contains_key("versioning") => xml(format!(
            "<VersioningConfiguration>{}</VersioningConfiguration>",
            b.versioning
                .map(|v| format!("<Status>{v}</Status><MfaDelete>Disabled</MfaDelete>"))
                .unwrap_or_default()
        )),
        "PUT" if q.contains_key("versioning") => {
            let doc = String::from_utf8_lossy(body);
            let status = match tags(&doc, "Status").first().map(|s| s.trim()) {
                Some("Enabled") => "Enabled",
                Some("Suspended") => "Suspended",
                _ => {
                    return err(
                        400,
                        "MalformedXML",
                        "The XML you provided was not well-formed or did not validate against our published schema",
                    );
                }
            };
            if b.lock && status == "Suspended" {
                return err(
                    409,
                    "InvalidBucketState",
                    "An Object Lock configuration is present on this bucket, so the versioning state cannot be changed.",
                );
            }
            b.versioning = Some(status);
            (200, vec![], vec![])
        }
        "GET" if q.contains_key("location") => {
            xml("<LocationConstraint></LocationConstraint>".into())
        }
        "GET" if q.contains_key("object-lock") && b.lock => xml(
            "<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled></ObjectLockConfiguration>"
                .into(),
        ),
        "GET" if q.contains_key("object-lock") => err(
            404,
            "ObjectLockConfigurationNotFoundError",
            "Object Lock configuration does not exist for this bucket",
        ),
        "GET" if q.contains_key("lifecycle") => match &b.lifecycle {
            Some(l) => xml(l.clone()),
            None => err(
                404,
                "NoSuchLifecycleConfiguration",
                "The lifecycle configuration does not exist",
            ),
        },
        "PUT" if q.contains_key("lifecycle") => {
            b.lifecycle = Some(String::from_utf8_lossy(body).to_string());
            (200, vec![], vec![])
        }
        "GET" if q.contains_key("uploads") => {
            let prefix = q.get("prefix").cloned().unwrap_or_default();
            let mut out = format!(
                "<ListMultipartUploadsResult><Bucket>{bucket}</Bucket><Prefix>{}</Prefix><IsTruncated>false</IsTruncated>",
                enc(&prefix, url)
            );
            if url {
                out.push_str("<EncodingType>url</EncodingType>");
            }
            let mut ups: Vec<&Upload> = b.uploads.iter().filter(|u| u.key.starts_with(&prefix)).collect();
            // by key, then by when each began, as S3 lists them
            ups.sort_by(|x, y| (&x.key, x.initiated).cmp(&(&y.key, y.initiated)));
            for u in ups {
                out.push_str(&format!("<Upload><Key>{}</Key><UploadId>{}</UploadId><Initiated>{}</Initiated><StorageClass>STANDARD</StorageClass></Upload>", enc(&u.key, url), u.id, ts(u.initiated)));
            }
            out.push_str("</ListMultipartUploadsResult>");
            xml(out)
        }
        "GET" if q.contains_key("versions") => {
            if b.synthetic > 0 {
                return err(
                    501,
                    "NotImplemented",
                    "demo-large lists current versions only",
                );
            }
            let prefix = q.get("prefix").cloned().unwrap_or_default();
            let mut out = format!(
                "<ListVersionsResult><Name>{bucket}</Name><Prefix>{}</Prefix><IsTruncated>false</IsTruncated>",
                enc(&prefix, url)
            );
            if url {
                out.push_str("<EncodingType>url</EncodingType>");
            }
            for (k, vs) in b
                .objects
                .range(prefix.clone()..)
                .take_while(|(k, _)| k.starts_with(&prefix))
            {
                for (i, v) in vs.iter().enumerate().rev() {
                    let latest = i == vs.len() - 1;
                    match &v.data {
                        Some(d) => out.push_str(&format!("<Version><Key>{}</Key><VersionId>{}</VersionId><IsLatest>{latest}</IsLatest><LastModified>{}</LastModified><ETag>{}</ETag><Size>{}</Size><StorageClass>{}</StorageClass></Version>", enc(k, url), v.id, ts(v.time), esc(&v.etag), d.len(), v.class)),
                        None => out.push_str(&format!("<DeleteMarker><Key>{}</Key><VersionId>{}</VersionId><IsLatest>{latest}</IsLatest><LastModified>{}</LastModified></DeleteMarker>", enc(k, url), v.id, ts(v.time))),
                    }
                }
            }
            out.push_str("</ListVersionsResult>");
            xml(out)
        }
        "POST" if q.contains_key("delete") => {
            // S3 wants the document's digest
            let digested = headers
                .iter()
                .any(|(k, _)| k == "content-md5" || Algorithm::from_header(k).is_some());
            if !digested {
                return invalid("Missing required header for this request: Content-MD5");
            }
            if let Err(e) = integrity(headers, body) {
                return e;
            }
            delete_objects(b, &String::from_utf8_lossy(body), seq_id, now)
        }
        "GET" if q.contains_key("default-storage-class") => xml(format!(
            "<DefaultStorageClassConfiguration><StorageClass>{}</StorageClass></DefaultStorageClassConfiguration>",
            esc(b.default_class.as_deref().unwrap_or("STANDARD"))
        )),
        "PUT" if q.contains_key("default-storage-class") => {
            let doc = String::from_utf8_lossy(body);
            match tags(&doc, "StorageClass").first().map(|c| c.trim()) {
                Some(c) if !c.is_empty() => {
                    b.default_class = Some(c.to_string());
                    (200, vec![], vec![])
                }
                _ => err(
                    400,
                    "MalformedXML",
                    "The XML you provided was not well-formed or did not validate against our published schema",
                ),
            }
        }
        // a listing's own parameters only: a bucket's other settings asked
        // for are not answered with a listing (39.0: ?default-storage-class was)
        "GET" if q.keys().all(|k| LISTING.contains(&k.as_str())) => list(bucket, b, q),
        "HEAD" => (200, vec![], vec![]),
        _ => err(501, "NotImplemented", "not in the demo server"),
    }
}

/// The ETag of what a key holds now: none when it is absent or deleted.
fn current_etag(b: &Bucket, key: &str) -> Option<String> {
    if b.synthetic > 0 {
        return find(b, key, None).ok().map(|(d, _)| etag(&d));
    }
    let v = b.objects.get(key)?.last()?;
    v.data.as_ref().map(|_| v.etag.clone())
}

/// Whether an `If-Match`-style list (`"a", "b"` or `*`) names `have`.
fn etag_matches(want: &str, have: &str) -> bool {
    want.split(',')
        .any(|w| w.trim() == "*" || w.trim().trim_matches('"') == have.trim_matches('"'))
}

/// 412 PreconditionFailed, naming the condition.
fn refused(condition: &str) -> Resp {
    let mut r = err(
        412,
        "PreconditionFailed",
        "At least one of the pre-conditions you specified did not hold",
    );
    r.2 = String::from_utf8_lossy(&r.2)
        .replace(
            "</Message>",
            &format!("</Message><Condition>{condition}</Condition>"),
        )
        .into_bytes();
    r
}

/// Why a conditional write is refused, if it is: `If-None-Match` with
/// something there (412), `If-Match` with something else there (412) or
/// nothing there (404, as S3 answers).
fn precondition(b: &Bucket, key: &str, header: &dyn Fn(&str) -> Option<String>) -> Option<Resp> {
    let now = current_etag(b, key);
    if let Some(want) = header("if-none-match")
        && let Some(have) = &now
        && etag_matches(&want, have)
    {
        return Some(refused("If-None-Match"));
    }
    if let Some(want) = header("if-match") {
        match &now {
            None => return Some(no_such_key()),
            Some(have) if !etag_matches(&want, have) => return Some(refused("If-Match")),
            _ => {}
        }
    }
    None
}

/// Every `<name>…</name>` of a document, in order.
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

/// `POST /bucket?delete`: each object of the document deleted as
/// `DELETE` would (a delete marker where the bucket keeps versions, the
/// version itself when one is named, not when its `ETag` is not the
/// object's or Object Lock keeps it), and each answered for.
fn delete_objects(b: &mut Bucket, doc: &str, seq_id: &str, now: DateTime<Utc>) -> Resp {
    let objects = reqlog::deleted_objects(doc);
    if objects.is_empty() || objects.len() > 1000 {
        return err(
            400,
            "MalformedXML",
            "The XML you provided was not well-formed or did not validate against our published schema",
        );
    }
    let conditions: Vec<Option<String>> = tags(doc, "Object")
        .into_iter()
        .map(|o| tags(o, "ETag").first().map(|t| unescape(t)))
        .collect();
    let quiet = tags(doc, "Quiet")
        .first()
        .is_some_and(|q| q.trim() == "true");
    let mut out = String::from("<DeleteResult>");
    for (n, (key, version)) in objects.into_iter().enumerate() {
        let mut said = format!("<Key>{}</Key>", esc(&key));
        let failed = |code: &str, msg: &str| {
            format!(
                "<Error><Key>{}</Key><Code>{code}</Code><Message>{msg}</Message></Error>",
                esc(&key)
            )
        };
        if let Some(Some(want)) = conditions.get(n)
            && !current_etag(b, &key).is_some_and(|have| etag_matches(want, &have))
        {
            out.push_str(&failed(
                "PreconditionFailed",
                "At least one of the pre-conditions you specified did not hold",
            ));
            continue;
        }
        match version {
            Some(vid) => match delete_version(b, &key, &vid, false) {
                Ok(marker) => {
                    said.push_str(&format!("<VersionId>{}</VersionId>", esc(&vid)));
                    if marker {
                        said.push_str(&format!(
                                "<DeleteMarker>true</DeleteMarker><DeleteMarkerVersionId>{}</DeleteMarkerVersionId>",
                                esc(&vid)
                            ));
                    }
                }
                Err(_) => {
                    out.push_str(&failed(
                        "AccessDenied",
                        "Access Denied because object protected by object lock.",
                    ));
                    continue;
                }
            },
            None => {
                // a marker of its own for each key of the batch
                if let Some(id) = delete_current(b, &key, &format!("{seq_id}{n:03x}"), now) {
                    said.push_str(&format!(
                        "<DeleteMarker>true</DeleteMarker><DeleteMarkerVersionId>{id}</DeleteMarkerVersionId>"
                    ));
                }
            }
        }
        if !quiet {
            out.push_str(&format!("<Deleted>{said}</Deleted>"));
        }
    }
    out.push_str("</DeleteResult>");
    xml(out)
}

/// The version of `key` asked for (its latest by default) and its bytes; a
/// delete marker is answered as S3 answers it: 404 for the latest, 405 when
/// named, either saying `x-amz-delete-marker`.
fn find(b: &Bucket, key: &str, version: Option<&String>) -> Result<(Vec<u8>, Version), Resp> {
    if b.synthetic > 0 {
        if let Some(i) = key
            .rsplit_once("events-")
            .and_then(|(_, n)| n.strip_suffix(".json.gz"))
            .and_then(|n| n.parse::<usize>().ok())
            && i < b.synthetic
            && synthetic_key(i) == key
        {
            let size = 1000 + (i * 7919) % 250_000;
            let mut v = Version::object(
                "null",
                vec![0u8; size],
                sonde_fmt::clock::now() - Duration::minutes((b.synthetic - i) as i64),
                "STANDARD",
            );
            let data = v.data.take().unwrap_or_default();
            return Ok((data, v));
        }
        return Err(no_such_key());
    }
    let vs = b.objects.get(key).ok_or_else(no_such_key)?;
    let v = match version {
        Some(id) => vs.iter().find(|v| &v.id == id).ok_or_else(|| {
            err(
                404,
                "NoSuchVersion",
                "The specified version does not exist.",
            )
        })?,
        None => vs.last().ok_or_else(no_such_key)?,
    };
    match &v.data {
        Some(d) => Ok((d.clone(), v.clone())),
        None => {
            let mut e = if version.is_some() {
                err(
                    405,
                    "MethodNotAllowed",
                    "The specified method is not allowed against this resource.",
                )
            } else {
                no_such_key()
            };
            e.1.push(("x-amz-delete-marker".into(), "true".into()));
            e.1.push(("x-amz-version-id".into(), v.id.clone()));
            Err(e)
        }
    }
}

/// ListObjectsV2 (`list-type=2`: continuation tokens, `start-after`) and
/// ListObjects (markers).
fn list(bucket: &str, b: &Bucket, q: &BTreeMap<String, String>) -> Resp {
    let v2 = q.get("list-type").is_some_and(|t| t == "2");
    let prefix = q.get("prefix").cloned().unwrap_or_default();
    let delim = q.get("delimiter").cloned().filter(|d| !d.is_empty());
    let max: usize = match q.get("max-keys").map(|m| m.parse::<i32>()) {
        None => 1000,
        Some(Ok(n)) if n >= 0 => (n as usize).min(1000),
        Some(_) => {
            return err(
                400,
                "InvalidArgument",
                "Provided max-keys not an integer or within integer range",
            );
        }
    };
    let start = if v2 {
        q.get("continuation-token")
            .cloned()
            .or_else(|| q.get("start-after").cloned())
    } else {
        q.get("marker").cloned()
    }
    .unwrap_or_default();
    let url = q.get("encoding-type").is_some_and(|e| e == "url");
    let now = sonde_fmt::clock::now();
    let mut contents = vec![];
    let mut prefixes: Vec<String> = vec![];
    let mut last_key = String::new();
    let mut truncated = false;
    let push = |k: &str,
                size: usize,
                t: DateTime<Utc>,
                class: &str,
                et: String,
                contents: &mut Vec<String>,
                prefixes: &mut Vec<String>|
     -> bool {
        if contents.len() + prefixes.len() >= max {
            return false;
        }
        if let Some(d) = &delim
            && let Some(i) = k[prefix.len()..].find(d.as_str())
        {
            let p = k[..prefix.len() + i + d.len()].to_string();
            if prefixes.last() != Some(&p) {
                prefixes.push(p);
            }
            return true;
        }
        contents.push(format!("<Contents><Key>{}</Key><LastModified>{}</LastModified><ETag>{}</ETag><Size>{size}</Size><StorageClass>{class}</StorageClass></Contents>", enc(k, url), ts(t), esc(&et)));
        true
    };
    if b.synthetic > 0 {
        // synthetic keys are generated in order of index; their names sort by index too
        let mut i = if start.is_empty() {
            0
        } else {
            start
                .rsplit_once("events-")
                .and_then(|(_, n)| n.split('.').next())
                .and_then(|n| n.parse::<usize>().ok())
                .map(|n| n + 1)
                .unwrap_or(0)
        };
        while i < b.synthetic {
            let k = synthetic_key(i);
            if k.starts_with(&prefix) && k > start {
                let size = 1000 + (i * 7919) % 250_000;
                let fake = format!("\"{:032x}\"", i);
                if !push(
                    &k,
                    size,
                    now - Duration::minutes((b.synthetic - i) as i64),
                    "STANDARD",
                    fake,
                    &mut contents,
                    &mut prefixes,
                ) {
                    truncated = true;
                    break;
                }
                last_key = k;
            }
            i += 1;
        }
    } else {
        for (k, vs) in b.objects.range(prefix.clone()..) {
            if !k.starts_with(&prefix) {
                break;
            }
            if k.as_str() <= start.as_str() {
                continue;
            }
            let Some(v) = vs.last() else { continue };
            let Some(d) = &v.data else { continue };
            if let Some(dl) = &delim
                && let Some(p) = prefixes.last()
                && k.starts_with(p.as_str())
                && k[prefix.len()..].contains(dl.as_str())
            {
                last_key = k.clone();
                continue;
            }
            if !push(
                k,
                d.len(),
                v.time,
                v.class,
                v.etag.clone(),
                &mut contents,
                &mut prefixes,
            ) {
                truncated = true;
                break;
            }
            last_key = k.clone();
        }
    }
    let mut out = format!(
        "<ListBucketResult><Name>{bucket}</Name><Prefix>{}</Prefix>",
        enc(&prefix, url),
    );
    if v2 {
        out.push_str(&format!(
            "<KeyCount>{}</KeyCount>",
            contents.len() + prefixes.len()
        ));
    } else {
        out.push_str(&format!("<Marker>{}</Marker>", enc(&start, url)));
    }
    out.push_str(&format!(
        "<MaxKeys>{max}</MaxKeys><IsTruncated>{truncated}</IsTruncated>"
    ));
    if let Some(d) = &delim {
        out.push_str(&format!("<Delimiter>{}</Delimiter>", enc(d, url)));
    }
    if url {
        out.push_str("<EncodingType>url</EncodingType>");
    }
    if truncated {
        if v2 {
            out.push_str(&format!(
                "<NextContinuationToken>{}</NextContinuationToken>",
                esc(&last_key)
            ));
        } else {
            out.push_str(&format!("<NextMarker>{}</NextMarker>", enc(&last_key, url)));
        }
    }
    for c in contents {
        out.push_str(&c);
    }
    for p in prefixes {
        out.push_str(&format!(
            "<CommonPrefixes><Prefix>{}</Prefix></CommonPrefixes>",
            enc(&p, url)
        ));
    }
    out.push_str("</ListBucketResult>");
    xml(out)
}

/// The id the built-in store goes by: `-e demo` wherever an endpoint is
/// taken (an endpoint configured under that id is that one instead).
pub const ID: &str = "demo";

/// Adds the demo endpoint ([`ID`]) to `sonde`, starting the server.
pub async fn install(s: &crate::Sonde) -> Result<crate::EndpointView, String> {
    builtin(s)
}

/// The one key the store knows, and its secret.
const KEY_ID: &str = "AKIADEMODEMODEMO0000";
const SECRET: &str = "demo";

/// The built-in store's name, as endpoints list it.
const NAME: &str = "Demo (built-in)";

/// Whether `e` is the built-in store (not an endpoint configured as `demo`).
pub fn is_builtin(e: &crate::EndpointConfig) -> bool {
    e.id == ID && e.name == NAME
}

/// [`install`], from code that does not wait: the server starts on a
/// thread of its own, so nothing here is awaited.
pub fn builtin(s: &crate::Sonde) -> Result<crate::EndpointView, String> {
    let server = builtin_server()?;
    let mut e =
        crate::EndpointConfig::new(ID, NAME, &server.url(), "us-east-1", crate::Vendor::Other);
    e.path_style = true;
    e.credentials = crate::CredentialSource::Static {
        access_key_id: KEY_ID.into(),
        secret_access_key: SECRET.into(),
    };
    s.add_transient_endpoint(e)
}

/// The built-in store's server, started by the first who asks.
pub fn builtin_server() -> Result<&'static DemoServer, String> {
    // The server lives on a thread (and a runtime) of its own: it outlasts
    // whichever runtime asked for it first.
    static SERVER: std::sync::OnceLock<Result<DemoServer, String>> = std::sync::OnceLock::new();
    SERVER
        .get_or_init(|| {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::Builder::new()
                .name("sonde-demo".into())
                .spawn(move || {
                    let rt = match tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                    {
                        Ok(rt) => rt,
                        Err(e) => {
                            let _ = tx.send(Err(e.to_string()));
                            return;
                        }
                    };
                    rt.block_on(async move {
                        match start().await {
                            Ok(server) => {
                                let _ = tx.send(Ok(server));
                                std::future::pending::<()>().await
                            }
                            Err(e) => {
                                let _ = tx.send(Err(e.to_string()));
                            }
                        }
                    })
                })
                .map_err(|e| e.to_string())?;
            rx.recv().map_err(|e| e.to_string())?
        })
        .as_ref()
        .map_err(|e| e.clone())
}

/// A time as HTTP writes it (RFC 9110's IMF-fixdate): its day in two digits,
/// as S3 sends it. chrono's RFC 2822 has one before the tenth, and the AWS SDK
/// for Rust refuses the answer for it: Daft and Icechunk failed on the built-in
/// store on nine days of each month (56.0).
fn http_date(t: DateTime<Utc>) -> String {
    t.format("%a, %d %b %Y %H:%M:%S GMT").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_of_the_first_days_of_a_month_has_two_digits() {
        let t = "2027-01-01T09:05:07Z".parse().unwrap();
        assert_eq!(super::http_date(t), "Fri, 01 Jan 2027 09:05:07 GMT");
    }

    /// 38.0 answered `GET ?default-storage-class` with a listing, and a
    /// bucket not there with no word of those that are (39.0).
    #[test]
    fn a_buckets_settings_are_not_a_listing_and_a_missing_bucket_names_those_there() {
        let st = Mutex::new(State::seeded());
        let get = |line: &str| {
            let (status, _, body) = handle(&st, line, &[], Vec::new());
            (status, String::from_utf8(body).unwrap())
        };
        let (status, body) = get("GET /demo?default-storage-class HTTP/1.1");
        assert_eq!(status, 200);
        assert!(
            body.contains(
                "<DefaultStorageClassConfiguration><StorageClass>STANDARD</StorageClass>"
            ),
            "{body}"
        );
        let put = "<DefaultStorageClassConfiguration><StorageClass>INTELLIGENT_TIERING</StorageClass></DefaultStorageClassConfiguration>";
        let (status, _, _) = handle(
            &st,
            "PUT /demo?default-storage-class HTTP/1.1",
            &[],
            put.as_bytes().to_vec(),
        );
        assert_eq!(status, 200);
        assert!(
            get("GET /demo?default-storage-class HTTP/1.1")
                .1
                .contains("INTELLIGENT_TIERING")
        );
        // a setting the demo does not keep is no listing either
        let (status, body) = get("GET /demo?cors HTTP/1.1");
        assert_eq!(status, 501, "{body}");
        // a listing still lists
        assert!(
            get("GET /demo?list-type=2&prefix=reports/ HTTP/1.1")
                .1
                .contains("ListBucketResult")
        );
        let (status, body) = get("GET /nope?list-type=2 HTTP/1.1");
        assert_eq!(status, 404);
        assert!(
            body.contains("NoSuchBucket") && body.contains("demo, demo-large"),
            "{body}"
        );
    }

    #[tokio::test]
    async fn serves_the_demo_buckets() {
        let dir = tempfile::tempdir().unwrap();
        let s = crate::Sonde::open(crate::Paths::rooted(dir.path())).unwrap();
        install(&s).await.unwrap();
        let buckets = crate::services::browse::list_buckets(&s, "demo")
            .await
            .unwrap();
        assert_eq!(buckets.len(), 2);
        let root =
            crate::services::browse::list_page(&s, "demo", "demo", "", Some("/"), None, None)
                .await
                .unwrap();
        let names: Vec<&str> = root.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["backups/", "images/", "reports/", "README.md"],
            "config/ is deleted (its latest is a marker)"
        );
        let large =
            crate::services::browse::list_page(&s, "demo", "demo-large", "", None, None, None)
                .await
                .unwrap();
        assert_eq!(large.entries.len(), 1000);
        assert!(large.is_truncated);
        let next = crate::services::browse::list_page(
            &s,
            "demo",
            "demo-large",
            "",
            None,
            large.next_token.clone(),
            None,
        )
        .await
        .unwrap();
        assert_eq!(next.entries[0].key, synthetic_key(1000));
        let t = crate::services::versions::timeline(&s, "demo", "demo", "config/app.yaml")
            .await
            .unwrap();
        assert!(t.deleted);
        assert_eq!(t.versions.len(), 4);
        let d = crate::services::browse::object_detail(&s, "demo", "demo", "images/logo.png", None)
            .await
            .unwrap();
        assert_eq!(d.storage_class, "STANDARD_IA");
    }
}

#[cfg(test)]
mod too_large {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// 35.0.1 dropped the connection of a PUT past 64 MiB: no answer.
    #[tokio::test]
    async fn a_body_past_the_limit_is_s3s_entity_too_large() {
        let server = super::start().await.unwrap();
        let mut sock = tokio::net::TcpStream::connect(server.addr).await.unwrap();
        let len = (64usize << 20) + 1;
        let head = format!(
            "PUT /demo/big HTTP/1.1\r\nhost: {}\r\ncontent-length: {len}\r\n\r\n",
            server.addr
        );
        sock.write_all(head.as_bytes()).await.unwrap();
        // some of the body, as a client sends it before it reads
        sock.write_all(&vec![b'x'; 1 << 20]).await.unwrap();
        let mut answer = Vec::new();
        sock.read_to_end(&mut answer).await.unwrap();
        let answer = String::from_utf8_lossy(&answer);
        assert!(
            answer.starts_with("HTTP/1.1 400 Bad Request\r\n"),
            "{answer}"
        );
        assert!(answer.contains("<Code>EntityTooLarge</Code>"), "{answer}");
        assert!(answer.contains("connection: close"), "{answer}");
    }
}

#[cfg(test)]
mod ranges {
    #[tokio::test]
    async fn a_reversed_range_is_refused_not_a_panic() {
        let dir = tempfile::tempdir().unwrap();
        let s = crate::Sonde::open(crate::Paths::rooted(dir.path())).unwrap();
        super::install(&s).await.unwrap();
        let c = s.client("demo").unwrap();
        let get = |range: &'static str| {
            let req = s3raw::S3Request::new("GetObject", http::Method::GET)
                .bucket("demo")
                .key("README.md")
                .header("range", range)
                .no_retry();
            let c = c.clone();
            async move { c.send_raw(req).await.unwrap() }
        };
        assert_eq!(get("bytes=7-3").await.status, 416);
        // and the server still answers
        assert_eq!(get("bytes=3-7").await.status, 206);
    }
}

#[cfg(test)]
mod paging {
    #[tokio::test]
    async fn lists_every_synthetic_key() {
        let dir = tempfile::tempdir().unwrap();
        let s = crate::Sonde::open(crate::Paths::rooted(dir.path())).unwrap();
        super::install(&s).await.unwrap();
        let all = s
            .client("demo")
            .unwrap()
            .list_all("demo-large", "", 1_000_000)
            .await
            .unwrap();
        assert_eq!(all.len(), super::LARGE_KEYS);
    }
}

#[cfg(test)]
mod commits {
    use s3raw::{Body, S3Request};

    /// A store of its own: the installed one is every test's.
    async fn demo() -> (super::DemoServer, s3raw::S3Client) {
        let server = super::start().await.unwrap();
        let mut cfg = s3raw::ClientConfig::new("demo", &server.url(), "us-east-1").unwrap();
        cfg.addressing = s3raw::Addressing::Path;
        let c = s3raw::S3Client::new(
            cfg,
            std::sync::Arc::new(s3raw::StaticProvider(Some(s3raw::Credentials::new(
                "AKIADEMODEMODEMO0000",
                "demo",
                None,
            )))),
            reqlog::RequestLog::default(),
        )
        .unwrap();
        (server, c)
    }

    fn put(key: &str, body: &str) -> S3Request {
        S3Request::new("PutObject", http::Method::PUT)
            .bucket("demo")
            .key(key)
            .body(Body::from(body.to_string()))
            .no_retry()
    }

    #[tokio::test]
    async fn a_program_that_makes_its_own_bucket_can_then_write_to_it() {
        let (_dir, c) = demo().await;
        let make = || {
            S3Request::new("CreateBucket", http::Method::PUT)
                .bucket("mine")
                .no_retry()
        };
        assert_eq!(c.send_raw(make()).await.unwrap().status, 200);
        // made again: its owner's, as us-east-1 answers
        assert_eq!(c.send_raw(make()).await.unwrap().status, 200);
        let put = S3Request::new("PutObject", http::Method::PUT)
            .bucket("mine")
            .key("k")
            .body(Body::from("v".to_string()))
            .no_retry();
        assert_eq!(c.send_raw(put).await.unwrap().status, 200);
    }

    #[tokio::test]
    async fn a_conditional_write_is_refused_when_its_condition_does_not_hold() {
        let (_dir, c) = demo().await;
        let key = "cond/create-once";
        let create = || put(key, "one").header("if-none-match", "*");
        let first = c.send_raw(create()).await.unwrap();
        assert_eq!(first.status, 200);
        let etag = first.header("etag").unwrap().to_string();
        // it is there now
        let second = c.send_raw(create()).await.unwrap();
        assert_eq!(second.status, 412);
        assert!(second.text().contains("<Code>PreconditionFailed</Code>"));
        assert!(
            second
                .text()
                .contains("<Condition>If-None-Match</Condition>")
        );
        // If-Match: the ETag read, then a stale one
        let swap = |tag: &str, body: &str| put(key, body).header("if-match", tag);
        let ok = c.send_raw(swap(&etag, "two")).await.unwrap();
        assert_eq!(ok.status, 200);
        assert_eq!(c.send_raw(swap(&etag, "three")).await.unwrap().status, 412);
        // nothing there: If-Match cannot hold (404, as S3 answers),
        // If-None-Match does
        assert_eq!(
            c.send_raw(put("cond/absent", "x").header("if-match", &etag))
                .await
                .unwrap()
                .status,
            404
        );
        // a deleted key (its latest is a marker) can be created again
        assert_eq!(
            c.send_raw(put("config/app.yaml", "x").header("if-none-match", "*"))
                .await
                .unwrap()
                .status,
            200
        );
        let got = c.get_object("demo", key, None).await.unwrap();
        assert_eq!(got.body.as_ref(), b"two");
    }

    #[tokio::test]
    async fn an_objects_tags_are_its_own_and_never_the_object() {
        let (_s, c) = demo().await;
        let ask = |m: http::Method, body: &str| {
            S3Request::new("ObjectTagging", m)
                .bucket("demo")
                .key("tagged.txt")
                .query("tagging", "")
                .body(body.as_bytes().to_vec())
        };
        c.send(put("tagged.txt", "words").header("x-amz-tagging", "tenant=t1&kind=a%20b"))
            .await
            .unwrap();
        let said = c.send(ask(http::Method::GET, "")).await.unwrap().text();
        assert!(said.contains("<Key>kind</Key><Value>a b</Value>"), "{said}");
        let set = "<Tagging><TagSet><Tag><Key>scan</Key><Value>clean &amp; dry</Value></Tag></TagSet></Tagging>";
        c.send(ask(http::Method::PUT, set)).await.unwrap();
        let said = c.send(ask(http::Method::GET, "")).await.unwrap().text();
        assert!(
            said.contains("clean &amp; dry") && !said.contains("tenant"),
            "{said}"
        );
        // the object is what it was
        let get = |sub: Option<&'static str>| {
            let r = S3Request::new("GetObject", http::Method::GET)
                .bucket("demo")
                .key("tagged.txt");
            sub.into_iter().fold(r, |r, s| r.query(s, ""))
        };
        assert_eq!(c.send(get(None)).await.unwrap().text(), "words");
        // a setting it does not have is refused, not answered with the object
        assert!(c.send(get(Some("acl"))).await.is_err());
        c.send(ask(http::Method::DELETE, "")).await.unwrap();
        let said = c.send(ask(http::Method::GET, "")).await.unwrap().text();
        assert!(said.contains("<TagSet></TagSet>"), "{said}");
    }

    #[tokio::test]
    async fn a_batch_of_deletes_is_made_and_answered_key_by_key() {
        let (_dir, c) = demo().await;
        for k in ["batch/a", "batch/b", "batch/c"] {
            assert_eq!(c.send_raw(put(k, "x")).await.unwrap().status, 200);
        }
        let keys = vec![
            ("batch/a".to_string(), None),
            ("batch/b".to_string(), None),
            ("batch/never-there".to_string(), None),
        ];
        let done = c.delete_objects("demo", &keys, false).await.unwrap();
        assert_eq!(done.deleted.len(), 3);
        assert!(done.error.is_empty());
        let left = c.list_all("demo", "batch/", 100).await.unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].key, "batch/c");
        // the bucket keeps versions: each delete left a marker, and the
        // versions go by their ids
        let page = c
            .list_object_versions("demo", Some("batch/a"), None, None, None)
            .await
            .unwrap();
        assert_eq!((page.version.len(), page.delete_marker.len()), (1, 1));
        let all: Vec<(String, Option<String>)> = page
            .version
            .iter()
            .map(|v| (v.key.clone(), v.version_id.clone()))
            .chain(
                page.delete_marker
                    .iter()
                    .map(|m| (m.key.clone(), m.version_id.clone())),
            )
            .collect();
        let quiet = c.delete_objects("demo", &all, true).await.unwrap();
        assert!(quiet.deleted.is_empty() && quiet.error.is_empty());
        let page = c
            .list_object_versions("demo", Some("batch/a"), None, None, None)
            .await
            .unwrap();
        assert!(page.version.is_empty() && page.delete_marker.is_empty());
    }

    /// As S3 and moto 5.2.5: a retried Complete of an upload just completed
    /// answers 200 with the same result; Abort and ListParts of it do not.
    #[tokio::test]
    async fn a_retried_complete_answers_as_the_first() {
        let (_dir, c) = demo().await;
        let key = "mpu/retried";
        let init = c
            .send_raw(
                S3Request::new("CreateMultipartUpload", http::Method::POST)
                    .bucket("demo")
                    .key(key)
                    .query("uploads", "")
                    .no_retry(),
            )
            .await
            .unwrap();
        let text = init.text();
        let id = text
            .split("<UploadId>")
            .nth(1)
            .and_then(|r| r.split("</UploadId>").next())
            .unwrap()
            .to_string();
        let part = S3Request::new("UploadPart", http::Method::PUT)
            .bucket("demo")
            .key(key)
            .query("partNumber", "1")
            .query("uploadId", &id)
            .body(Body::from("part one".to_string()))
            .no_retry();
        let part = c.send_raw(part).await.unwrap();
        assert_eq!(part.status, 200);
        let tag = part.header("etag").unwrap().to_string();
        let complete = |k: &str| {
            S3Request::new("CompleteMultipartUpload", http::Method::POST)
                .bucket("demo")
                .key(k)
                .query("uploadId", &id)
                .body(Body::from(format!(
                    "<CompleteMultipartUpload><Part><PartNumber>1</PartNumber><ETag>{tag}</ETag></Part></CompleteMultipartUpload>"
                )))
                .no_retry()
        };
        let first = c.send_raw(complete(key)).await.unwrap();
        assert_eq!(first.status, 200);
        let again = c.send_raw(complete(key)).await.unwrap();
        assert_eq!(again.status, 200, "{}", again.text());
        assert_eq!(again.text(), first.text());
        // another key with that id is no upload
        assert_eq!(c.send_raw(complete("mpu/other")).await.unwrap().status, 404);
        let abort = S3Request::new("AbortMultipartUpload", http::Method::DELETE)
            .bucket("demo")
            .key(key)
            .query("uploadId", &id)
            .no_retry();
        assert_eq!(c.send_raw(abort).await.unwrap().status, 404);
        let got = c.get_object("demo", key, None).await.unwrap();
        assert_eq!(got.body.as_ref(), b"part one");
    }

    #[tokio::test]
    async fn an_answer_with_a_body_on_a_kept_connection_comes_at_once() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let server = super::start().await.unwrap();
        let mut s = tokio::net::TcpStream::connect(server.addr).await.unwrap();
        let mut took = Vec::new();
        let mut buf = vec![0u8; 16384];
        for _ in 0..12 {
            let began = std::time::Instant::now();
            s.write_all(b"GET /demo/README.md HTTP/1.1\r\nhost: demo\r\n\r\n")
                .await
                .unwrap();
            // head and the 900 bytes of the body
            let mut got = 0;
            while got < 900 {
                got += s.read(&mut buf).await.unwrap();
            }
            took.push(began.elapsed().as_secs_f64() * 1000.0);
        }
        took.sort_by(f64::total_cmp);
        // head and body sent apart waited 40 ms for a delayed ACK each time
        assert!(
            took[took.len() / 2] < 20.0,
            "the median answer took {:.1} ms: {took:?}",
            took[took.len() / 2]
        );
    }

    #[tokio::test]
    async fn an_aws_chunked_upload_stores_its_payload_not_its_framing() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        // as the proxy sends a signed one with a checksum (the Java SDK's,
        // boto3's, JS's): unsigned chunks of 64 KiB and a trailer
        let payload: Vec<u8> = (0..256u32 << 10).map(|i| (i % 251) as u8).collect();
        let mut body = Vec::new();
        for c in payload.chunks(64 << 10) {
            body.extend(format!("{:x}\r\n", c.len()).as_bytes());
            body.extend(c);
            body.extend(b"\r\n");
        }
        let crc = s3raw::checksum::Algorithm::Crc32.compute(&payload);
        body.extend(format!("0\r\nx-amz-checksum-crc32:{crc}\r\n\r\n").as_bytes());
        let (server, c) = demo().await;
        let mut s = tokio::net::TcpStream::connect(server.addr).await.unwrap();
        let head = format!(
            "PUT /demo/chunked HTTP/1.1\r\nhost: demo\r\ncontent-encoding: aws-chunked\r\n\
             x-amz-content-sha256: STREAMING-UNSIGNED-PAYLOAD-TRAILER\r\n\
             x-amz-decoded-content-length: {}\r\nx-amz-trailer: x-amz-checksum-crc32\r\n\
             content-length: {}\r\n\r\n",
            payload.len(),
            body.len()
        );
        s.write_all(head.as_bytes()).await.unwrap();
        s.write_all(&body).await.unwrap();
        let mut answer = [0u8; 12];
        s.read_exact(&mut answer).await.unwrap();
        assert_eq!(&answer, b"HTTP/1.1 200");
        let got = c.get_object("demo", "chunked", None).await.unwrap();
        assert_eq!(got.body.len(), payload.len());
        assert!(
            got.body.as_ref() == payload.as_slice(),
            "the payload, whole"
        );
    }
}
